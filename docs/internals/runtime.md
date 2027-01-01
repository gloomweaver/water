# The runtime, part by part

The runtime is the C code that is linked into every program. Water code calls it for everything that needs the operating system, and for memory. This page follows one program through it and says where
each part is.

* [The example](#the-example), and [how Water code calls C](#how-water-code-calls-c)
* [From start to end](#from-start-to-end)
* [Memory](#memory): [texts and lists](#texts-and-lists), [the heap](#the-heap), [arenas](#arenas)
* [Tasks](#tasks): [the scheduler](#the-scheduler), [waiting](#waiting), [scopes](#scopes), [channels](#channels), [locks and `Arc`](#locks-and-arc)
* [Files and network](#files-and-network)
* [Crashes](#crashes)
* [The lockdown](#the-lockdown)
* [Where to start reading](#where-to-start-reading)

Nearly all of it is in `runtime/rt.c`. This prints its table of contents:

```sh
grep -n '^// ----' runtime/rt.c
```

[Details](../details.md#which-thread-runs-a-task) explains the exact rules of the scheduler, the heap, locks and `catch`. This page shows how the parts work together, so read it first.

## The example

```water
fn size(name: Str, out: Chan<Str>, fs: cap Fs):
  let text = fs.read(name) ?? ""
  let _ = out.send("{name} {text.len()}")

fn main(io: cap Stdio, fs: cap Fs.limit(read: "data/**")):
  let out = Chan.new<Str>(1)
  with scope = Scope.default()
  with fs:
    scope.spawn size("data/a", out)
    scope.spawn size("data/b", out)
  for _ in 0..2:
    io.print(out.recv() ?? "")
```

Two tasks read a file each and send its size. `main` prints what comes. With `hello` in `data/a` and `hello again` in `data/b`, it prints `data/a 6` and `data/b 12`, in any order.

`main` uses the runtime in this order. The names come from `water ir`:

| In the source | Calls |
| --- | --- |
| before `main` | `rt_lock` |
| `Chan.new` | `rt_chan_new` |
| `with scope` | `rt_scope_new`, `rt_scope_open` |
| `scope.spawn` | `rt_spawn` |
| `fs.read` | `rt_fs_enter`, `rt_fs_read`, `rt_fs_leave` |
| `"{name} ..."` | `rt_show_begin`, `rt_show_str`, `rt_show_int`, `rt_show_end` |
| `out.send`, `out.recv` | `rt_chan_send`, `rt_chan_recv` |
| `io.print` | `rt_io_print` |
| end of a variable | `rt_str_drop`, `rt_chan_drop` |
| end of the block with the scope | `rt_scope_end` |

## How Water code calls C

Everything that Water code can call in C begins with `rt_`. There are two ways to it:

* **The compiler writes the call**, as for `rt_str_drop`. [The compiler](compiler.md#who-frees-what) decides when.
* **The library calls it.** In `std/`, a name with two underscores in front is a C function: `__fs_read<Str>(path)` becomes `rt_fs_read`. The type in `<...>` is the result. `intrinsic` in `compiler/gen.water` does that. Other programs cannot use these names.

Here is the whole way of `fs.read(path)` without a limit, in `std/prelude.water`:

```water
fn native_Fs_read(path: Str) -> Str | FsError:
  let text = __fs_read<Str>(path)
  fs_error(path)?
  text
```

**How values are passed:** numbers as they are, everything larger by its address. A result that is larger goes to the address in the first parameter. So the C side is `void rt_fs_read(Str *o, Str *path)`.

**How errors come back:** C functions do not return them. They set `last_errno`, and maybe `last_msg` with a better text. `fs_error` in the prelude reads them and makes an `FsError`. `fail_with` sets both.

**What belongs to a thread or a task** is in one struct, `Here`, and `here()` gets it: the current arena, the last error, the innermost `catch`. When a task moves to another thread, the first part of it moves along.

## From start to end

```mermaid
flowchart TD
  m["main in C"] --> w["water_main,<br/>written by the compiler"]
  w --> l["rt_lock: from here on the<br/>system refuses the rest"]
  l --> wm["main in Water"]
  wm --> s["rt_spawn: the first one<br/>starts the scheduler"]
  s --> e["rt_scope_end: waits<br/>for all tasks"]
  e --> x["output is written,<br/>the program ends"]
```

`strace -f ./sizes` shows this from outside. Shortened:

```
landlock_add_rule(3, ..., {allowed_access=READ_FILE|READ_DIR, parent_fd=4})    the folder data
landlock_restrict_self(3, 0)
prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, ...)
clone3(...)                                       the first thread of the scheduler
openat(AT_FDCWD, "/tmp/ex/data", O_PATH|...) = 3  the folder of the limit
openat(3, "a", O_RDONLY|O_NOFOLLOW|...)           a file in it
read(5, ...)
write(1, "data/b 12\ndata/a 6\n", 19)
exit_group(0)
```

* **The main thread is not a task.** When `main` waits, the thread waits. All other tasks run in threads of the scheduler.
* **`io.print` collects.** Both lines go out with one `write`, because the output goes to a file or a pipe here. In a terminal, each line comes at once.

## Memory

### Texts and lists

Both are 24 bytes, wherever the variable is. The content is somewhere else:

| | 1 | 2 | 3 |
| --- | --- | --- | --- |
| `Str` | `p`: where it begins | `n`: how many bytes | `own`: the block to free, or 0 |
| `List` | `p` | `n`: how many items | `cap`: twice the capacity, plus 1 if the block has to be freed |

There is no count of references. `own` answers the only question at the end of a variable: is there something to free? It is 0 for a text in the source, such as `"data/a"`, and for a text that is a part of another one. So
`rt_str_drop` begins with this line:

```c
if (!s->own) return;
```

A part of a text, such as `line[2..]`, has its own `p` and `n` and points into the same bytes. Only the compiler knows how long that is valid.

**Growing:** `rt_str_append` adds to a text. If the block is too small, it takes one with room for half as much again. A list doubles (`grow`). So adding in a loop rarely copies.

Two other values are built in a similar way:

* **A function value** (`Fn`) is the address of its code, and of a block with the variables that it uses.
* **`Map`** is not in C. It is a struct in `std/prelude.water`, with a list of entries and a list that says where each key is. Only the hash comes from `rt_hash_str` and `rt_hash_int`.

### The heap

`rt_alloc` gives out memory. Who answers depends on where the code is:

```mermaid
flowchart TD
  a["rt_alloc(n)"] --> q1{"is an arena<br/>selected?"}
  q1 -->|yes| ar["the arena: the next<br/>bytes of its chunk"]
  q1 -->|no| q2{"inside of<br/>a catch?"}
  q2 -->|yes| c["caught_new: the<br/>heap of this catch"]
  q2 -->|no| q3{"more than<br/>1 KiB?"}
  q3 -->|yes| ma["malloc"]
  q3 -->|no| h["heap_new: a page with<br/>blocks of this size"]
```

`heap_new` is the usual case. It is short, because it only takes the first free block of a list:

1. `size_kind` turns the size into a number: blocks have 8 bytes, or a multiple of 16.
2. `h->home_` is the heap of this thread (`Home`). `now[kind]` is a page (`Slab`) that has blocks of this size.
3. `slab_take` takes a freed block from there, or the next one that was never used.

`heap_free` looks at the address to see whose block it is. If it is from this thread, it goes back into the list of its page. If it is from another one, it goes into the list `far` of that thread, which empties it later. So no lock is needed.

[How memory works](../details.md#how-memory-works) has the numbers: how large a page is, and when memory goes back to the system.

### Arenas

An `Arena` is memory that is freed as a whole. `rt_arena_set` selects one, and then `rt_alloc` cuts from its chunks. Values in there have `own` = 0, so nobody frees them one by one. When such a value has to live longer, a `leave` function, such as
`rt_str_leave`, copies it to the heap. Sending needs that: what goes into a channel must not be in somebody's arena.

## Tasks

A task is a function with a stack of its own. Many tasks share a few threads. A task gives up its thread only when it waits, or when it ends. Nobody interrupts it.

Three structs are enough to read this part:

| Struct | Is |
| --- | --- |
| `Task` | one task. It lies at the top of its own stack (1 MiB of addresses, of which only the used part takes memory) |
| `Runner` | one thread of the scheduler, with a queue of tasks that can go on |
| `Scope` | what `Scope.default()` gives: how many tasks are still running, and who waits for the end |

Changing from one task to another is `rt_switch`, a few lines of assembly: it writes the registers to the old stack, changes the stack pointer, and reads the registers from the new stack. The system is not asked, so this is quick.

### The scheduler

Each `Runner` runs the same loop, `runner_main`: get a task with `next_task`, run it with `run_task`, again. `next_task` looks in this order, leaving out some details:

1. **`soon`**: the task that the last one woke. What it needs is probably still in the cache of the processor.
2. **its own queue**, and tasks whose connections have news.
3. **`outside`**: a queue for all.
4. **the queues of others** (`look_around`). It takes half of what it finds.
5. Nothing at all: `rest`. The thread sleeps until somebody wakes it, or until a socket has news.

One more thread, `watch`, looks every millisecond. If a runner has been with the same task for too long, its other tasks go to `outside`, so that a long computation does not hold up others. It also wakes tasks whose time is up, and gives memory back to the system.

**C code that waits** would stop the whole thread. So such calls stand between `block_begin` and `block_end`. In between, another thread takes the place of this one.

[Which thread runs a task](../details.md#which-thread-runs-a-task) has the exact rules and times.

### Waiting

All waiting works in the same way, for channels, locks, scopes, sockets and the clock:

```mermaid
flowchart TD
  a["a task finds nothing"] --> b["puts a Wait into the Line<br/>of what it waits for"]
  b --> c["park: leaves the thread,<br/>which takes another task"]
  c --> d["somebody else changes<br/>something: line_wake"]
  d --> e["ready: the task is in<br/>a queue again"]
  e --> f["it goes on behind park,<br/>and looks again"]
```

* `Wait` stands on the stack of the task that waits. So waiting needs no memory.
* **It looks again**, always in a loop, because somebody else may have been faster.
* The main thread is no task, so `parkable` gives 0 for it. It waits with a condition variable of the system instead.

`sleep` and time limits are a `Timer`. It lies in one of 16 heaps, sorted by time, and `timers_run` wakes what is due.

### Scopes

`rt_spawn` starts a task. It copies everything that the function uses, so the task shares nothing with the one that started it, apart from things made for that: channels, locks and `Arc`. Then it counts the task in `running` of the scope.

`scope_end` is the other side: it waits until `running` is 0, then runs the functions from `scope.on_exit`, the last one first. This is why a task can never live longer than the block with its scope.

`task_main` is the first function on the stack of each task, and `task_gone` the last step: it counts down, and wakes whoever waits for the scope.

### Channels

A `Chan` is a ring: room for `cap` values, where the first one is (`head`), and how many there are (`n`). A variable of type `Chan<T>` is only an address. Because several tasks have it, this is one of the few things with a count (`handles`). The last one frees it.

In the example, the channel has room for one text. If both tasks are done reading before `main` takes anything, this happens:

1. The first `rt_chan_send` copies the 24 bytes of its text into the ring and wakes `main`.
2. The second one finds `n == cap`. It waits in the line `not_full`.
3. `rt_chan_recv` in `main` takes the 24 bytes out and wakes the first one in `not_full`.
4. That one looks again, finds room, and sends.

Only the 24 bytes move. The text itself stays where it is and has a new owner. The sender's variable is set to zero, so nothing is freed twice.

Two other things are channels inside: an `AtomicInt`, which only uses the number `word`, and the result of a task, `Task<T>`, which has room for one value (`rt_task_give`, `rt_task_join`).

### Locks and `Arc`

* **`Mutex` and `RwLock`** are a channel with one value that stays inside. Who may use it is in the bits of `word`. `lock_try` takes the lock with one atomic operation, and `lock_wait` is for the case that it is not free.
  [How locks work](../details.md#how-locks-work) explains who comes first.
* **`Arc`** is a count and a value in one block. The value does not change while there is a second handle, so reading needs no lock. To change it, the compiler first asks whether this is the only handle. If not, it gets its own copy.

## Files and network

**Files:** `fs.read` opens, reads and closes in one call, `rt_fs_read`. If the size is known, it reads directly into the memory of the result.

With a limit, such as `Fs.limit(read: "data/**")`, there are two checks. Both have to agree:

1. **In Water:** `limit_enter` in `std/prelude.water` compares the path with the rules. If nothing fits, the result is `FsError.Denied`, and C is not called.
2. **In C:** `rt_fs_enter` notes the folder that the path must not leave. Then `beneath` goes from this folder to the file, one part of the path at a time, and looks at each link itself. This is the `O_NOFOLLOW` in the trace above.

**Open files and sockets** are numbers in Water, never addresses. `sock_get` finds the entry for a number. A number is never used twice, so an old one cannot reach a file that was opened later.

**Network:** a socket never stops a thread. `rt_net_read` tries to read. If there is nothing, `task_wait_fd` parks the task, and the thread goes on with others. The system tells about news through epoll on Linux and kqueue on macOS. `poll_look` asks it and makes the
tasks ready. Each socket has a `Desc`, with one line for reading and one for writing.

A connection of `http.serve` that waits for its next request does not even have a stack, see [Connections that wait](../details.md#connections-that-wait).

**HTTPS** is in `runtime/tls.c`. It loads the library of the system when the first connection needs it. It is linked only if the program can open such a connection.

**Other programs** (`Proc`) start with `posix_spawnp`, in `rt_process` and `rt_child_start`.

## Crashes

An index that is out of range, an overflow, `panic`: all of them end in `rt_fail`, with the place in the source and a message.

```
oob.water:5:11: panic: index 2 is out of range for length 2
```

The program ends with code 101. `breakpoint set --name rt_fail` in LLDB, or `break rt_fail` in GDB, stops before that, with the whole stack in place.

**Inside of a `catch`**, `rt_fail` does not end the program. It goes back to where the `catch` began, with `longjmp`. What the code had in memory is not freed piece by piece, because nobody knows what is half done. Instead, a `catch` has a heap of its
own, and that is dropped as a whole. Start at `run_caught`. [How `catch` works](../details.md#how-catch-works) has each step.

`scope.cancel()` and a signal such as Ctrl+C use the same way out.

## The lockdown

Before `main` of the source runs, the program tells the operating system what it will need. From then on, the system refuses everything else, also to C code in the same program.

The compiler writes what is needed into a text, from the capabilities of `main` (`lock_text` in `compiler/gen.water`). For the example:

```
data $d8937 = { b "rdata/**\000\000\000" }
```

Each entry ends with a zero. The first letter says what it is, and `r` is "may read these files". Without a limit, letters are large and have nothing behind them, such as `N` for all of the network. The comment above `rt_lock` lists them all.

| System | `rt_lock` uses |
| --- | --- |
| Linux | `lock_files`: Landlock, for files and ports. `lock_calls`: seccomp, a small filter that the system runs for each system call |
| macOS | a text with rules for the sandbox of the system |

If the system cannot do it, the program does not start, and says why (`lock_failed`).

Processes that have to do something else are started before it, because afterwards it is too late. `eval` (`runtime/eval.c`, `runtime/worker.c`) and `Ffi.Sandbox` (`runtime/box.c`) do that. Each of them has a lockdown of its own.

[Permissions](../permissions.md#the-lockdown-of-the-finished-program) says what this means for a program, and what happens when a program runs inside another sandbox on macOS.

## When you change the runtime

1. Run `water run compiler/embed.water` and build the compiler again. It has the runtime inside, as text.
2. The next program compiles the new `rt.c` and keeps the result in the cache. The name has a checksum of the text, so an old one is never used by mistake.
3. Run the parts `programs`, `memory` and `heap` of the tests. `memory` runs the programs with AddressSanitizer. Then blocks come from `malloc`, so that it can see each one, and `heap` tests our own heap alone.

A new function needs no list and no declaration: write `rt_name` in C, and call `__name<T>(...)` in the prelude. For another file of `std/`, add the name to the [list of those that may](std.md#how-a-module-gets-into-a-program). Nothing checks that both agree on the arguments, so compare them yourself.

If C code waits for something, it must not hold up the thread: park the task, or use `block_begin` and `block_end`.

## Where to start reading

| If you see ... | Part of `rt.c` | At |
| --- | --- | --- |
| a text or list with the wrong content | `strings`, `lists` | `rt_str_append`, `grow` |
| memory that grows, a block that is freed twice | `the heaps` | `heap_new`, `heap_free` |
| output that is wrong or in the wrong order | `formatting` | `put`, `rt_io_print`, `err_write` |
| a task that never goes on | `who runs where` | `ready`, `park`, `line_wake` |
| a task that goes on too late | `runners` | `next_task`, `watch` |
| a time limit that does not work | `time limits` | `timers_run`, `line_wait_until` |
| a connection that hangs | `sockets` | `task_wait_fd`, `desc_event`, `sock_wait` |
| a path that is refused, or should be | `files under limits` | `at_path`, `beneath` |
| a scope that does not end | `scopes` | `scope_end`, `task_gone` |
| something about `catch` or `cancel` | `catch`, `crashes` | `run_caught`, `raise_crash` |
| "Operation not permitted" or "Permission denied" from the system | `the lockdown` | `rt_lock`, `lock_text` in the compiler |
| a test with parameters, which makes up its inputs | `tests` | `run_once`, `shrink` |
