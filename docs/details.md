# Details

What the [README](../README.md) leaves out. The language itself is in [syntax.md](syntax.md).

## Building and options

`bootstrap.sh` downloads the compiler of the last release and compares it with the checksum at the top of the script. That one builds
the current compiler, which then builds itself, so the result does not depend on how the release makes code. Rust is only needed after a change to
`backend/`, the one part that is not written in Water: the release brings what is made from it.

On GitHub, the result builds the compiler once more. Both have to be the same file, byte for byte, and pass all tests. A release needs that too.

The first compiler was written in Rust, and is only in the history now (tag `rust-compiler`).

Building programs needs a C compiler, `clang` on the PATH for LLVM, and `qbe` for QBE.

### Releases

* Versions are `0.MINOR.PATCH`. A new minor version may break programs, and [CHANGELOG.md](../CHANGELOG.md) says how. `water migrate` then has a step for it: a module such as
  `compiler/from_0_4.water` and cases in `tests/migrate/`. The start of `compiler/migrate.water` says how to add one, and a test fails without it. A new patch version only fixes things.
* The version is in `compiler/main.water`. A tag with the same version, such as `v0.1.0`, starts `.github/workflows/release.yml`. It builds and tests on
  every platform, and publishes the archives and the VS Code extension with their checksums if all of that works. `editors/vscode/package.json` has the same version.
* After a release, its version and the checksums of its archives go to the top of `bootstrap.sh`. **Until then, `compiler/` can only use what is new in the language if
  `bootstrap.sed` can write it in the old way.** Its rules go after a release.

| Command | Does |
| --- | --- |
| `water init folder` | start a project with a `project.water`, a `main.water` and a `.gitignore`; `.` is the current folder. It never changes a file that is there |
| `water build file.water [-o out]` | compile to a native program; `--release` uses LLVM and rejects `dbg`. `--debug` is for a debugger, see below. `--test` makes a program that runs the file's tests |
| `water run file.water [args...]` | compile and run. Options such as `--release` go before the file, and everything behind it goes to the program |
| `water i [--allow CAPABILITY] [file.water] [args...]` | without a file, start [a session](#a-session). With one, run it without making a program |
| `water run --profile file.water [args...]` | run, and then say where the time went. `water build --profile` makes a program that takes notes itself, see below |
| `water check [--needs] file.water` | report errors only. `--needs` also prints what each function needs through the ones it calls, see [permissions.md](permissions.md#from-the-scope) |
| `water test file.water [name...]` | run the file's tests, or those with these names, shrinking failures of property tests. Without a file, those of every file of the project except its libraries. `--live` also runs tests that take capabilities |
| `water fmt [--check] file.water...` | format files, or name those that are not formatted |
| `water migrate 0.6 [--write] [file.water...]` | show what this version changes in code of an older one, or change it, see [below](#code-of-an-older-version) |
| `water migrate scope [--write] [file.water...]` | take capabilities out of functions that only pass them on, see [below](#capabilities-that-are-only-passed-on) |
| `water lint file.water...` | report every error instead of the first, and warnings: unused variables and imports, a `var` that never changes, code that never runs, a function that asks for [more capabilities than it uses](syntax.md#capability-bundles), a loop that [copies the same list each time](#copies), an `inout` that changes nothing |
| `--bin NAME` | with `build`, `run`, `check`, `test` and `ir`: take another program of the project, from `bins` in [`project.water`](permissions.md#projectwater) |
| `water lsp` | answer the questions of an editor, over standard input and output. With `--no-macros` it starts no other program, for projects that nobody trusts yet |
| `water fetch [address [version]]` | download the `c_libs` of `project.water`, or add a library to them, see [c.md](c.md#libraries-of-a-project) |
| `water profile file.samples` | say where a program from `water build --profile` spent its time |
| `water lldb` | print where the script is with which LLDB shows Water values |

When `build`, `check`, `lint` or `fmt` has worked, one line says so, such as `built ./app  82 KiB, release (LLVM), 0.7 s`. What can take long is named before it starts: a C library or the
runtime that is compiled for the first time, a large program with LLVM, and proofs. All of it goes to the error output, and only if that is a terminal. So scripts, editors and logs see nothing.

### Code of an older version

`water migrate 0.6` shows what this version changes in the code of a project that was written for 0.6, and changes nothing. With `--write` it writes the files.
It takes all files of the project around the current folder with those in `libs/`, or those that you name. For older code, name that version: `water migrate 0.5` changes nothing and lists the places that do something else now.

```
$ water migrate 0.4
src/main.water
   7 -   with fake: Fs:
     +   with fake = Fs:
  12 -   arena a:
  13 -     load(name, in: a).len()
     +   with a = Arena.new()
     +   load(name, in: a).len()

Look at these places yourself:
  src/main.water:21: `[next(io)]` runs before `ask(io)` now, and ran after it

1 file would change; `--write` changes them
```

| In 0.6 | Becomes |
| --- | --- |
| `grow(&name)`, `fill(x: &user.tags)` | `grow(name!)`, `fill(x: user.tags!)` |
| `clock.sleep(5000000)`, `timeout: 0` | `clock.sleep(5.ms)`, `timeout: 0.s` |
| `clock.sleep(n)` of an `Int` | `clock.sleep(n * 1.ns)` |
| a time where a number has to be, such as `let n: Int = 5.s` | `5.s / 1.ns` |
| `(end - start) / 1_000_000` | `(end - start) / 1.ms` |
| `"{clock.now()}"` | `"{clock.now() / 1.ns}"`, which prints the same as before |
| `fn sleep(ns: Int):` of a stand-in | `fn sleep(ns: Duration):` |
| `max_age: 3600` of a cookie | `max_age: 3600.s` |

Each change keeps the value. Often a `Duration` in the signature of your own function is nicer than `/ 1.ns` at each call. Times in a list print as `1.5s` now, and the command names such
places. It does not see what a macro of yours makes.

| In 0.4 | Becomes |
| --- | --- |
| `with fake: Fs:` with functions | `with fake = Fs:` |
| `arena a:` at the end of a block | `with a = Arena.new()`, and its lines move to the left |
| `arena a:` with something after it | the same inside of `if true:`, so that the arena ends where it did |
| `const X = comptime(f())` | `const X = f()` |
| `comptime(f())` in a function | a new `const F = f()` above the function. With type parameters, `f()` stays where it is and runs each time |
| `io.join`, `io.name`, `io.parent`, `io.extension` of `std.io` | `path.join`, `path.name`, `path.parent`, `path.ext`, with the import |
| the names `catch`, and `enum` of a macro | `catch_` and `enum_` |

* **What it only names:** code whose order changed, if both parts do something that the other one or somebody outside can see; `parent` and `join` with parts that can be empty;
  `http.serve`; a `cli.UsageErr` as text; tasks in a program with C code; and `comptime:` blocks whose value has no type in the source.
* **What it does not see:** a `cli.UsageErr` that becomes text without a type next to it, and code in texts, such as for `eval`.
* **Errors:** It checks the new code, and prints the errors that are left, such as a `match` that does not cover a new member of `NetError`. The exit code is then 1.
* Comments, blank lines and line breaks stay as they are. A second run changes nothing. The lines in the list are those of the files as they are after the command.
* For 0.4, and for `&name` of 0.6, it changes the text by its tree and not by its types. In the block of a macro with a syntax of its own, `with a: B:` changes, too. So look at the changes before `--write`.

### Capabilities that are only passed on

A function that only passes a capability on does not have to list it, see [permissions.md](permissions.md#from-the-scope). `water migrate scope` rewrites code that does:

```
$ water migrate scope
src/main.water
   4 - fn handle(n: Note, fs: cap Fs) -> () | FsError:
   5 -   save(n, fs)
     + fn handle(n: Note) -> () | FsError:
     +   save(n)

1 file would change; `--write` changes them
```

It also writes `with fs` into `main` where a call needs `fs` further down now, and so does every other `water migrate`.

Nobody has to do that. It leaves a parameter alone if its function uses it, has another source of the same capability or is used as a value, if a call names one that it would not get by itself, and if the
parameter has a limit. In a library, it also changes functions that programs call from outside, and a program that names the capability in such a call has to stop that. So look at those yourself.

### A session

`water i` waits for code and runs each input at once. The value of the last line is shown with its type:

```
$ water i
> let prices = [3, 14, 15]
> fn double(n: Int) -> Int:
.   n * 2
.
> prices.map(double)
[6, 28, 30]  # [Int]
```

* Definitions, imports and variables stay. A definition with the same name takes the place of the old one, also for functions that use it. If a type changes, the variables that have it are gone, and
  the session says so.
* A block ends with an empty line. The arrows bring back earlier lines, Ctrl+C stops what runs, and Ctrl+D ends the session. `:help` lists the rest.
* An error, a panic or a crash ends only its input. The variables are as they were before it. What it did outside, such as writing a file, stays.
* The code gets [only what you allow](permissions.md#water-i-only-what-you-allow), such as `water i --allow Fs`.
* From a file or a pipe (`water i < inputs.txt`), an unindented line ends a block too, and the exit code is 1 if an input failed.

What a session does not do:

* Functions do not see its variables. Give them as arguments.
* `with` and tasks end with the input. A line with `with` waits for more lines, up to an empty one.
* A capability, or a value that has one in it, is not kept in a variable.
* There is no `Ffi.Sandbox`, and no tests. `#import` and `eval` need a C compiler.

With a file, `water i main.water` compiles into memory and runs that. It saves the time for making a program: with small programs that is about half of what `water run` takes, and with large ones almost nothing. The machine
code is the same. A program that starts itself again through `env.program()` finds `water-cranelift` there.

### Copies

A value has one owner. Reading it, and passing it to a function, lends it and copies nothing. If something keeps the value, such as a field, a list or a
`sink` parameter, it moves there if nobody needs it any more, and is copied otherwise:

```water
struct Letter:
  text: Str

fn letters(name: Str) -> [Letter]:
  let text = "Dear " + name
  let first = Letter(text: text)
  let second = Letter(text: text)
  [first, second]
```

`first` gets a copy, because `text` is used again in the next line. `second` gets `text` itself, and the list gets both letters without a copy.

* **In an editor,** `copy` stands behind each value that is copied although nobody wrote `.copy()`. When you point at it, it says why: ``This is a copy of the `Str`, because
  `text` is used again on line 7.`` The setting `hints.copies` turns this off.
* **In a loop,** `water lint` and the editor warn (`W006`) if each round copies the same value with a list in it, because that takes longer and longer as the list grows:

```water
fn count(words: [Str]) -> Int:
  var log: [Str] = []
  var seen = 0
  for w in words:
    let old = log
    log.push!(w)
    seen += old.len()
  seen
```

```
count.water:5:15: warning[W006]: each round of this loop copies `log`, because `log` is used again on line 6; `.copy()` says that this is meant
```

  Here `let old = log.len()` is enough. If the copy is meant, `log.copy()` says so, and the warning and the hint are gone. It costs the same. For a large value that many keep and nobody
  changes, an [`Arc`](syntax.md#snapshots-arct) copies only a handle.
* **Without a copy:** `rest = rest[5..]` of a text only moves its start. `rows[i].count += 1` and `m[key].push!(x)` change the value where it is, while `var r = rows[i]`, a change and
  `rows[i] = r` copy the row each time.
* **Still a copy:** an item of a list, as in `Letter(text: names[0])`, because the list stays whole. A part of a parameter that is not `sink`, because it belongs to the caller.
  `xs = xs[1..]` of a list.
* **How much:** a [profile](#where-the-time-goes) has the bytes that each line copied.

### Where the time goes

`water run --profile` runs a program at almost full speed and then lists its functions and lines, the most expensive first:

```
$ water run --profile hot.water
303 ms of work in 305 ms

     own           all        function
  207 ms  68%   207 ms  68%  is_prime                         hot.water
   42 ms  14%    83 ms  28%  words                            hot.water

     own           all        line
  118 ms  39%   118 ms  39%  hot.water:3              while i * i <= n:
   62 ms  21%    62 ms  21%  hot.water:11             m.set!(key, (m.get(key) ?? 0) + 1)
   21 ms   7%    21 ms   7%  hot.water:10             let key = "word {i % 5000}"  # mostly the system
```

* `own` is the time in the function or line itself, and `all` includes what it calls. A line's own time includes the library and the runtime,
  because no line in your files is closer to them.
* The first number adds up all threads. Time in which a thread waits does not count.
* If the program copied 1 MB or more, a third list has the lines that [copied](#copies) the most, and how much. Small copies are counted by samples, so their numbers are close, not exact:

```
    copied        line
  381.4 MB  87%  hot.water:6              let old = log
   59.2 MB  13%  hot.water:15             out.push!(name)
```

* `switching tasks` is the time in which threads look for the next task. Much of it means that tasks wait for each other more than they work.
* The whole profile goes to `hot.pprof` in the current folder. `go tool pprof` and [speedscope.app](https://speedscope.app) open such files.
* The program looks at each running thread every millisecond, which makes it up to 5% slower. What takes less than a few milliseconds in total
  can be missing.
* The program gets all optimizations of `--release`, so the time of a line can land on a line next to it.
* The lockdown stays on. A program that you stop with Ctrl+C, or that panics, still gives a profile.

`water build --profile hot.water -o hot` makes a program that writes `hot.samples` in the folder where it starts, or the file that `WATER_PROFILE` names.
`water profile hot.samples` makes the lists from it, and needs the same program in the same place. `water profile --json` prints the lines for other tools.
In VS Code, "Profile" above `fn main` shows the times behind the lines. All of this needs `clang`, and on Linux `llvm-symbolizer`, which comes with LLVM.

### Debugging

`water build --debug` needs `clang`. It optimizes nothing and describes the program in DWARF, so that `lldb` knows lines, functions and variables. On
macOS that part goes into a folder `NAME.dSYM` next to the program. The [extension for VS Code](../editors/vscode/README.md#debugging) does all of this by itself. In a terminal:

```
water build --debug app.water -o app
lldb -o "command script import $(water lldb)" ./app
(lldb) breakpoint set -f app.water -l 12
(lldb) run
(lldb) frame variable
```

The script makes `names` read `["one", "two"]` in place of an address, a length and a capacity. A line `command script import` with the path that
`water lldb` prints loads it every time, if it is in `~/.lldbinit`. `breakpoint set --name rt_fail` stops at every panic. The lockdown stays on, and does not disturb a debugger. 

The script has two commands of its own. `water EXPRESSION` prints the value of an expression of Water where the program stands, with its variables and functions, and
`water-when N CONDITION` lets breakpoint `N` stop only when the condition is true:

```
(lldb) water-when 1 name == "bob" and items.len() > 3
(lldb) water items.filter(i => i.price > 10).len()
2
```

The compiler that built the program makes a small program of the expression, which takes about 40 ms the first time. It runs beside the one that is being debugged, without
any capability, and gets copies of the memory that it asks for. So an expression cannot change anything, and a panic or an endless loop in it ends only itself, the
latter after five seconds. What exists only inside of the program does not work: function values, channels and locks. `frame variable` shows a capability with its
limits and where it comes from, such as `Fs, read "config/**"` or `Log, handler at main.water:12`.

`--backend=cranelift`, `--backend=llvm` or `--backend=qbe`, before the file name, chooses what makes the machine code; `WATER_BACKEND` does the same for all
commands. Cranelift is the default except for `build --release`, because it is the quickest at building. It uses all instructions of the processor
that it runs on, so such a program may not run on an older one. With `--release` it runs on every processor of its kind. LLVM makes the fastest programs
and is the default for `build --release`. It optimizes the C runtime together with the program. A program of more than about 6,000 lines of LLVM's
IR is split into up to 16 parts, which are compiled at the same time and stay in `~/.cache/water` for a week. So after a small change only the parts with it are
compiled again. The parts are linked with ThinLTO of LLVM, which puts functions of other parts in place, so the program is as fast as one that was compiled whole.
Clang and the linker have to do that together. Apple's tools can. On Linux it takes `lld`, or GNU ld or gold with the plugin of LLVM, which comes with clang on Ubuntu.
The compiler finds out by itself what works, and tries again when one of the tools changes. Where it does not work, each part gets copies of the short functions
that it uses from others. The program does the same, but some large ones are slower, and a line on standard error says why and what helps:

```
info: this build does not use ThinLTO, which makes some large programs faster: neither `lld` nor GNU ld with the plugin of LLVM can link what this clang writes. `sudo apt install lld-21` installs a linker that can.
```

If there is no `clang`, `build --release` uses QBE, and if there is no `qbe` either, Cranelift. All three read the language in [ir.md](ir.md), and the
test suite, which needs all of them, runs every program with each.

`--macro-timeout=SECONDS`, before the file name, changes how long one macro call or one constant may take. The
default is 10 seconds. For the time of a test, see [tests.md](tests.md#time-limit).

Options for C libraries go before the file: `water run -lsqlite3 examples/sqlite.water` (also `-L` and `-I`; that example
needs the SQLite headers, `libsqlite3-dev` on Ubuntu).

## State

**Works:** functions, structs with methods, generics, unions with `match` and `?`, value semantics with `let` / `inout` /
`sink`, lists, strings, `SoA<T>`, `Array<T, N>`, function values, arenas with escape checks, capabilities with `with` handlers,
bundles and auto-threading, tasks with
`cap Scope` and `Chan<T>`, modules, tests with generated inputs, hygienic macros, constants that functions compute, `fields_of<T>()`, and `#import` of C headers.

**Partial**

- Tasks: only waits are places where a task can be ended from outside, by `scope.cancel()`, a crash in the same `catch` or a signal. Files, other programs and C code are not such waits.
  C code reached through `cap Ffi.Unsafe` must be safe to call from several threads.
- Macros that compute run as separate native processes with a time limit, in a sandbox of the operating system, and with only
  the capabilities that `project.water` gives them. Such a macro cannot use code that itself needs a macro
  of the same module that computes.
- C interop: `#import` reads a header. Functions, constants, enums, structs by value and callbacks work. Global variables,
  function-like macros, `long double`, and structs with arrays, bit fields, unions or packing do not.
- Every capability call goes through a table of function pointers.
- `+`, `-`, `*`, `/`, `-x` and conversions such as `U8(n)` stop the program if the result does not fit in the type of the integers, also with
  `--release`. With constants that is a compile error. `+%`, `-%`, `*%` and `U8.wrap(n)` keep the lowest bits. `a.add(b)`, `a.sub(b)` and
  `a.mul(b)` return an `OverflowError` if the result does not fit. `AtomicInt` and the lanes of a `Simd` wrap around.
- `<<` drops the bits that leave the type. The right side of `<<` and `>>` is from 0 to one less than the number of bits of the type. Anything
  else stops the program, or is a compile error for a constant. To clear the lowest one of `bits`, write
  `bits & bits -% 1`, because `bits - 1` does not fit if only the highest bit is set.
- The library is small. [library.md](library.md) lists what there is.
- The functions of `Fs`, `Net`, `Proc` and `Env` fail with `FsError`, `NetError`, `ProcError` and `EnvError`. Each is a group:
  `FsError.NotFound`, `FsError.Denied` and so on, all with `msg` and what it was about. `Stdio`, `io.Source` and `io.Sink` have `IoError`.
- A handler for a capability of the system can leave functions out: `with fs = Fs:` with only `fn read`. Calling one that is
  missing stops the program. A handler for any other capability needs all of its functions.
- `std.io`: `Reader` and `Writer` read lines and collect small writes, over anything with a handler for `io.Source` or
  `io.Sink`. A `Writer` loses what was not flushed. There are functions for paths, too.
- `std.mem`: `Pool<T>` keeps values and gives out keys, for data that refers to each other. There is no `Scratch` type: `Arena.new()`
  does its job, and a thread keeps one block of the last arena for the next one.
- `AtomicInt` is a number that tasks share. There are no other atomic types. For all other values there are `Mutex` and `RwLock`.
- `water fmt` also rewrites `&x.f()`, the old form of `x.f!()`. It rewrites files in place, and `water fmt --check` only names those that need it. It sets indentation, spaces and
  blank lines. It keeps your line breaks, so it neither splits long lines nor joins short ones. A project can [choose a few things](#how-water-fmt-formats).
- `std.json`: `json.parse(text)` gives a tree, and `write()` and `pretty()` turn it back into text. `json.Reader` walks through
  a text without building or copying anything, but the text must be in memory as a whole. `json.Stream` reads from a file or connection
  and holds only the current token.
- `cap Net`: TCP connections and listeners, and UDP sockets without broadcast and multicast. `std.http` is an HTTP/1.1 client and server on top of it, without TLS in the server, and without redirects.
  The server keeps connections open, and the client uses a new one for each request. Bodies are held in memory. `std.web` has routes and more for a backend, see [library.md](library.md#web-backends-stdweb).
- `eval(code, env: {name: value}, caps: [])` runs code from outside. [permissions.md](permissions.md) has its limits. Files that it needs, `libwater_jit.a` and `libwater_eval.a`,
  stand next to `water-cranelift`.
- `std.cli`: a `command` block makes a struct and its `parse` function, with `--help`. There are no subcommands. See the
  start of `std/cli.water`.

## Rules the syntax specification does not cover

- `?` returns the members of a union that are errors, and `None`, wherever they stand, and goes on with the others.
- `?` copies an error out of any arena it leaves. Everything else in an arena must stay there.
- `f(x, in: scratch)` works for every call. Whatever the call allocates goes into that arena, except for a text that grows with `+=`, which
  has memory of its own.
- A function value cannot use a capability from the scope around it, because its type would hide that. Only a function
  literal written directly in `scope.spawn(...)` can, under the rules of section 2.9.
- Memory outside an arena is freed when the variable or temporary that owns it goes away, or when its value is replaced.
  Nothing is scanned at run time, and only channels count their handles. A program stopped by a failed assertion or another panic frees nothing.
  A `catch` gives back what was taken in it, see [below](#the-heap-of-a-catch).
- Passing a local variable that owns memory to a `sink` parameter moves it. Using it afterwards is an error until it gets a
  new value. Parameters, captured variables, fields and elements are copied instead, and numbers are never used up.
- If a `with` handler changes a captured variable, reading that variable copies it, and `f(x!, log)` is an error.
- `Simd<T, N>` holds 128 bits of numbers: `Simd<U8, 16>`, `Simd<I16, 8>`, `Simd<F32, 4>`, `Simd<F64, 2>` and so on; no other N is
  allowed. `Simd.splat<U8, 16>(x)` repeats a value, and `Simd.load<U8, 16>(list, at: i)` reads from a list, or bytes from a `Str`.
  `v.store(list!, at: i)` writes. Both stop the program if the list ends too early. `+ - *` work on each lane and wrap around, `/` is for
  floats, `& | ^` and `not()` for integers. `v >> 4` shifts each integer by the same count; there is no `<<`. `eq ne lt le gt ge` give a `Mask<T, N>` with `any all first count bits`,
  `& | ^`, `not()` and `pick(a, b)`. `sum()` adds the lanes of integers up to an `Int`. `table.at(indexes)`,
  both `Simd<U8, 16>`, looks up 16 bytes at once: lane k is `table[indexes[k] & 15]`, so only the lowest 4 bits of an index count. `==` is one `Bool` for the whole vector. Every backend and CPU gives the same results. With QBE each
  operation is a call into the runtime, which is slow, so use it for correctness only.
- `Simd.Max<T>` is a vector that is as wide as the processor allows: 32 bytes on x86-64 with AVX2, and 16 bytes elsewhere. `v.len()` says how
  many values that are, and loops count with it. `Simd.Max.splat(b)` and `Simd.Max.load(text, at: i)` take the type from their argument; a
  written number needs it, as in `Simd.Max.splat<U8>(10)`. The methods are those of `Simd`, and comparisons give a `Mask.Max<T>`.
  `Simd.Max.repeat(table)` has a `Simd<U8, 16>` in each half, because `at` looks up each 16 bytes in the half of the table next to them.
  A release build has two versions of each function that uses `Simd.Max`, and the program takes the one for its processor. Other builds only have
  the one for 16 bytes. Such a vector can be a parameter, a result and a variable, but not in a field, in the operation of a capability or in a
  constant that a function computes, and a type alias cannot stand for it.
- Floats have `sqrt`, `floor`, `ceil`, `trunc` and `abs`, and so do vectors of floats, for each lane. The square root of a number below 0 is NaN.
- `Int` and `U64` have `count_ones`, `trailing_zeros` and `leading_zeros`. For 0 the last two give 64.
- `Array<T, N>` holds N values in place. `N` is a written number, and an array takes at most 65,536 bytes, because it lives on
  the stack. `Array<U8, 16>.new(0)` repeats a value, and `[1, 2]` works where an array is expected. `list()` copies it into a
  list. A function cannot be generic over `N`. In a call to C, `a!` passes the address of the first value.
- `Map<K, V>()` is a hash map with value semantics, like a list. `m.set!(key, value)`, `m.get(key)` (the value or `None`), `m.has(key)`,
  `m.remove!(key)`, `len`, `keys`, `values` and `clear` do what they say, and `Map<K, V>.from(entries)` builds one from a list.
  `m[key]` is the value of a key that must exist, so `m[key] += 1` and `m[key].push!(x)` work, and a missing key stops the program.
  `for e in m` gives entries with `e.key` and `e.value`, in the order they were added until the first `remove`, which moves the
  last entry into the gap. `==` ignores the order. A key can be anything that `==` compares, except floats, `SoA` and other maps.
- `xs.sort_by(before)` sorts with a function, `xs.swap!(i, j)` swaps two items, and `min` and `max` work for anything with `<`.
- A float becomes the integer toward zero. If it does not fit into 64 bits, it becomes the nearest number that does, and a NaN becomes 0.
  A smaller type of integers then has to hold that number, or the program stops.
- Storing a variable copies its value, unless the variable is never used again, or gets a new value first. The same goes for a field of a
  variable, for a name that a `match` arm or an `else` gives to a value nobody else has, for the value of a branch of an `if` or `match`, and
  for the items of a list that only the `for` uses. [Copies](#copies) has more.
- Every union has `x.has_value()`, `x.value_or(other)` and `x.expect("message")`, which stops the program if there is no value. As with `?`,
  errors and `None` are failures, wherever they stand. `other` is computed in any case.
- One expression cannot both change a variable and use it elsewhere: `f(x!, x)` is an error. `f(x!, x.len())` is allowed; [syntax.md](syntax.md) 2.5 has the rule.
- `cap Stdio` has `print`, `eprint` and `read_line`, and `write` and `read` for exact bytes. They take a `Str`; `"{a} {b}"` and `str(a, b)` make one from any values.
- An `Ast` has `kind()`, `text()`, `type()` (for `Typed` macros), `len()`, `at(i)`, `groups()` and `block()`. Where a
  block or a line has only one part, `kind()` and `text()` are those of the part. `Ast.ident(name)` (or `Ast.ident(name,
  ctx: call_site)`), `Ast.expand(tree)`, `Ast.resolve(name)` (for `Typed` macros), `Ast.error(tree, msg)` (with optional
  `at: n`), `Ast.block`, `Ast.group`, `Ast.parens`, `Ast.brackets` and `Ast.braces` build or transform trees and report
  errors. `$` also accepts an `Int`, `Bool` or `Str`. The groups of a `text` node are its parts: a `string` or `braces`
  each. The braces hold one group, or several for an `if` with an `else`. With `let body = Ast.block(hole.groups())`,
  the line `let value = $body` in a quote takes both. `examples/html.water` is a macro that checks HTML.
- Importing a module makes its macros available by their plain names.
- Code for macros and `eval` computes the constants that it uses itself, each time it uses them.
- A C function takes the `cap Ffi.Unsafe` token last, and like any capability it can be left out: `c.strlen("abc")`. No handler can stand in for `Ffi`.
- C pointers are `CPtr`. A pointer parameter also accepts `None`, a `Str`, `x!` for a number, and a list of numbers (with
  `!` if C may write to it). The copy of a `Str` that C receives is freed at the end of the block with the call. `ffi.text(p)` and `ffi.bytes(p, n)` copy C memory into Water values.
- A C struct is a Water struct with the same field names: `c.point(x: 1, y: 2)`. `p!` passes its address. If its tag is also
  the name of a function, it is called `struct_name`.
- A Water function can be passed where C wants a function pointer. Pointers arrive as `CPtr`, integers of up to 32 bits may be
  `Int`, and it may take `ffi: cap Ffi.Unsafe` last. A function that captures something can only be called until the C function that
  got it returns, on the same thread; a later call stops the program. A function literal written directly in the call may use
  capabilities from outside. A panic in a callback ends the program, also inside a `catch`.
- `ffi.load<T>(p)` and `ffi.store(p, value)` read and write C memory, and `p.add(bytes)` moves a pointer. `T` is a number,
  `Bool`, `CPtr` or a struct of these. Only null is checked.
- C integers of up to 32 bits come back as `Int`. An argument that does not fit its parameter stops the program.

## Which thread runs a task

`Scope.default()` has one thread for each core (`runtime/rt.c`, "who runs where").

* **Tasks that other tasks wake**, through a channel or a new scope, stay in the thread that woke them, unless another thread has nothing to do and takes some.
* **Tasks whose time is up** go to a queue for all threads. Every millisecond, or after 128 turns, each thread takes its share from there and runs that before its own tasks.
* **Waiting at a channel:** Tasks wait in the order in which they came. Whoever comes to a channel that has something takes it at once, also when others wait, because waking a task takes longer. A woken task that then finds nothing gets its old place in the line back.
* **Sockets:** Each thread asks the system only about its own connections, with an epoll or kqueue of its own, and runs the tasks that wait for them. A new connection goes to the thread that first waits for it, or to another one if that one has clearly fewer.
* **A task that computes for long** holds up nobody. After one to two milliseconds, the other tasks of its thread go to those that are free, with the news of its connections. After ten, another thread takes over the connections, and the other tasks go on even if none was free. The same happens when a task waits in C code. While one waits for a program, for the address of a host, or in a C function from a [`blocking` list](c.md#c-functions-that-wait), another thread takes over at once.

## Connections that wait

* **Without a stack:** When `http.serve` has answered a request and nothing more has arrived, the task of the connection returns from its function and gives its stack to the next task. What stays is a small record in the entry of the socket: the function with what it captured, its scope, and its time limit. When something arrives, a task begins again with the same function. `scope.cancel()`, the end of the program and a crash inside a `catch` find these records like any waiting task.
* **Time limits:** A connection has one timer, which stays set when a wait ends early. The next wait only notes its new end. A timer that fires before that end is set again, so a busy connection touches the timers once per time limit and not with each request.
* **Reading:** If the last read got less than it had room for, the connection is empty, and the next read waits for news before it asks the system.

## How memory works

A value that needs memory has one owner, which frees it. Blocks of up to 1 KiB come from a heap in `runtime/rt.c`, and larger ones from the `malloc` of the system. All pages of this heap lie in one range of
addresses, so one comparison tells where a block is from. Memory that a C library gives out never comes from here: it goes back the way the library says. And C must not free or resize memory of Water.

* **Pages:** A page has 16 KiB and blocks of one size: 8 bytes, or a multiple of 16. Nothing stands before a block. What the runtime knows about a page, such as the size of its blocks and how many are in use, is in a
  table outside of the pages.
* **Threads:** Each thread has pages of its own, so taking a block needs no lock. A task takes from those of the thread it runs in. Whoever frees a block of another thread puts it into a list there, with one atomic operation,
  and that thread looks into the list when it runs out of blocks. When a thread ends, also one that C started, the next new thread takes over its pages.
* **Sizes that change:** When no page of the right size has room, a block that is up to a quarter larger will do, before a new page is taken. Otherwise a program whose usual sizes change would keep many pages with
  a few blocks in each. Some of that stays: a page is free only when its last block is.
* **Lists:** `clear!()` keeps the block of a list for the next items if it has at most 4 KiB, and gives a larger one back. If the items own memory themselves, as texts do, it always gives the block back.
* **Back to the system:** Pages without blocks are kept for any size, up to 16 MiB in the whole program and 512 KiB in each thread. What is above goes back at once, and a part of the rest when nobody has needed it for a
  while: within a few seconds in a program with tasks, and in others as they go on freeing.
* **Tools:** Under AddressSanitizer, and in the processes of `eval`, all blocks come from `malloc`. Other tools that watch `malloc`, such as Valgrind, do not see the small blocks. Valgrind also needs `--leak-check=no`, or it searches the whole room of the heap at the end, which takes a minute.

## How locks work

A `Mutex` or an `RwLock` is a channel with one place, which holds the value, so handles are counted in the same way. Next to it is one number: whether someone changes the value, how many read it, whether someone
waits, and whether the lock is broken (`runtime/rt.c`, "locks").

* **Free:** Taking a lock that is free is one atomic operation on this number, and giving it back another one. Readers do not wait for each other, but they all change this number, so very short reads
  on many cores hold each other up a little.
* **Not free:** A task looks again a few times. Then it goes into a line and makes room for other tasks, as at a channel. Whoever leaves the lock wakes the first one, or all readers at the front of the line together.
* **Overtaking:** A task that comes while the lock is free takes it before the one that was just woken. Waking takes much longer than most functions have the lock, so the lock would stand empty otherwise. The first one
  in line can shut the lock for everybody else after a millisecond.
* **A change that waits for readers** lets more readers in for 3 milliseconds, and then shuts the lock. One long read would hold up all other readers otherwise, because the change has to wait for its end
  anyway. So a change waits for these 3 milliseconds and for the reads that run then. That is a balance: with a longer time, readers wait less, and the slowest changes take longer.
* **Memory:** The value lives outside of every arena and every `catch`. While a function may change it, everything is allocated outside, too, and the result is moved in afterwards. A function that only reads
  allocates where the code around it does.
* **Crashes:** The runtime knows which lock a task has. When a crash ends the function, it gives the lock back before the stack is gone, and marks it as broken if the function could change the value.
* **Waiting inside:** `send`, `recv` and scopes look whether their task has a lock, and stop the program, even if they would not have to wait this time.

An `Arc` is one block of memory: how many handles there are, and then the value. Copying a handle and giving one back are one atomic operation each.

* **Changes:** The compiler asks the runtime before each change through `.value`. If there is a second handle, this one gets a block of its own with a copy of the value. Otherwise the value changes in place.
  What the statement has read from the old value before stays until its end.
* **Moves:** Code that moves a field or an item at its last use copies it if it is in an `Arc`, because others may have the same value.
* **In a `catch`:** What code in a `catch` puts into an `Arc` is in the heap of the `catch`, as long as there is one handle. It moves out when the handle is copied or leaves the `catch`. After a crash, the
  runtime gives back the handles that the code had.

## How `catch` works

The code inside a `catch` is a function of its own, which reads the variables around it where they are. The runtime calls it (`run_caught` in `runtime/rt.c`), and it returns a number that
says how it ended: normally, or with a `return`, `break` or `continue` that the code around it then carries out. There are no tables for unwinding, and the backends know nothing of `catch`.

A crash inside goes these steps:

1. It is noted in the `catch`, with its message and place, which are kept outside of the heap below. Only the first one counts.
2. Tasks of this `catch`, and of those nested in it, that wait for a channel, a socket or the clock are taken out of their lines. They crash as well, without a message. Each wait looks for this first, so
   none begins after the crash. So does each use of a channel or a connection that needs no wait.
3. The task that crashed ends its open scopes, the innermost first: it waits for their tasks and runs their cleanups. **This happens on top of the frames that crashed**, which are still in place, because
   cleanups use capabilities that stand there. Each cleanup runs in a `catch` of its own, which the crash around it does not reach.
4. Only then the stack goes back to where the `catch` began, or the task ends if it is another one.

### The heap of a `catch`

Nobody knows who owns what at the moment of a crash. A value can even be there twice, in the middle of a `sort`. So the runtime does not look for owners. Everything that is allocated inside a `catch`
comes from a heap that belongs to it, and the end of the `catch`, with or without a crash, drops this heap as a whole.

* **Pages:** The heap uses the same pages as the one outside, and takes the first one with the first allocation. Small blocks, up to 1 KiB, are cut off one after the other. Eight bytes before each say how large it is. A freed
  block goes into a list for its size and is used again, so a loop inside a `catch` does not grow. At the end the pages go to the next `catch`, without a call of the system.
  They hold blocks of all sizes, because most of these heaps are small and do not last.
* **Large blocks** come from the heap outside, and the `catch` keeps a set of them. The same set has the blocks that came in through a channel, and there is a count for each handle of a channel. After a crash, the runtime frees what is left in the set
  and gives back the handles.
* **What leaves:** The result, and each value that is sent into a channel, must not stay in the heap. The runtime walks through the value, copies its small blocks out, and takes the large ones out of the set, which copies nothing.
  Functions for tasks and cleanups of a scope outside are copied to the outside at once.
* **Which task may touch it:** Each task inside a `catch` has a heap of its own, so allocating needs no lock. A task that frees a block of another one puts it into a list there, with one atomic operation, and the
  other task takes it from the list when it runs out of blocks. The heap of a task that ended goes to the next one in the same `catch`. All of them are dropped together, after the last task has ended.
* **With a limit**, the runtime counts whole pages, large blocks and the parts of arenas, each time one of them is taken or given back, and also for each `catch` with a limit around it. Small blocks are not counted one
  by one, so they take as long as without a limit. A function of the runtime that has a file or a lock in use takes what it needs, and the crash comes with the next allocation.
* **Outside of a `catch`** nothing changes. Each allocation and each free looks whether there is a `catch`.

### Ending tasks without a crash

`scope.cancel()` and a signal use the same steps, from the second one on.

* **`cancel`:** The scope is a `catch` for its tasks, but not for the block, and not one that takes a crash. It has the heaps of the tasks. Only programs that contain a call of `cancel` do this.
* **A signal:** Each task that waits says where, in a field of its own. So noting a wait takes no lock that others need. The thread that got the signal walks through the stacks of all tasks and takes them out
  of their lines. Only programs that contain a cleanup or `http.serve` note anything, and the thread and the handlers of the signals begin with the first of them.
* **Cleanups** are marked, and what they start is as well, so that their waits are left alone.

## Layout

`compiler/` is the compiler, in Water:

| File | Does |
| --- | --- |
| `reader`, `parser` | text to tree, tree to grammar and macros |
| `ast`, `prog`, `types` | what they make, declarations, types |
| `walk`, `tasks` | which variables code uses, and what tasks may use |
| `gen`, `emit`, `builtin` | expressions and calls, memory and IR, operations of the language |
| `ir`, `llvm` | the IR for QBE and its checks, and the LLVM backend |
| `cimport` | C headers |
| `driver`, `main` | modules, programs that run at compile time, linking, the command line |
| `fmt`, `tidy`, `forms`, `wrap` | the formatter, blocks that a function of the project formats, code that has a short and a full form, lines that are too long |
| `migrate`, `change`, `from_0_4`, `from_0_5`, `to_scope` | `water migrate`, edits that keep the rest of a text, what 0.5 and 0.6 changed, and `water migrate scope` |
| `needs`, `reach`, `record` | what functions need through others, how much of it their code can reach, and `project.needs.water` |
| `lsp`, `look`, `notes` | the language server, names and warnings, what the checker writes down for them |
| `cshow` | how an editor shows what comes from a C header |
| `repair`, `known` | reading unfinished text, a list of the built-in names |
| `embed` | writes the library and the runtime into the compiler |

`docs/ir.md` describes the language between the compiler and its backends, `backend/cranelift` is the Cranelift backend, in Rust,
`backend/run` puts the backend, the runtime and `runtime/run.c` together as the `water-cranelift` that comes with Water. It makes object files, and runs code in memory for `water i`, also what its macros and constants need. For a session, `compiler/repl.water`
makes one program of all definitions and the new input, and `runtime/run.c` runs it in a copy of the process, which goes on if the input ends well.
`backend/jit` makes machine code in memory for `eval`, `compiler/worker.water` and `runtime/worker.c` are the process that runs it and
`runtime/eval.c` its other end, `runtime/box.c` runs C code for `Ffi.Sandbox`, `runtime/rt.c` the C runtime, `runtime/profile.c` what takes notes for `--profile`, and `std/prelude.water` has the built-in names written in Water.

## How `water fmt` formats

Without settings, a block is indented by 2 spaces, and at most one blank line stays between two others. `fmt:` in [`project.water`](permissions.md#projectwater) changes that for a project:

```water
fmt:
  indent: 4
  blank_lines: 2
  align: ["->", "#"]
  max_line: 100
  handlers: "full"
  calls: "full"
```

| Setting | Does | Without it |
| --- | --- | --- |
| `indent` | how many spaces a block is indented by, from 2 to 8. A line that continues another one gets twice as many | 2 |
| `blank_lines` | how many blank lines in a row stay, from 1 to 3. It never adds any | 1 |
| `align` | what stands below each other in neighbouring lines: `"->"` for the arms of a `match` and for the lines in a block of a macro, such as `routes`, `"#"` for comments behind code | nothing |
| `max_line` | how long a line may be, from 40 to 1000 characters. Longer ones are broken, and shorter ones never joined | no limit |
| `handlers` | whether the functions of a [handler](syntax.md#lexical-handlers-with) have their types: `"short"` for `fn handle(req):`, `"full"` for `fn handle(req: http.Request) -> http.Response:` | `"short"` |
| `calls` | how to write a function that is the [last argument](syntax.md#calls-without-parentheses): `"short"` for `scope.spawn load(url)` and `xs.map x => x + 1`, `"full"` for `scope.spawn(() => load(url))` and `xs.map(x => x + 1)` | `"short"` |

* The nearest `project.water` around a file counts, so a library in `libs/` keeps its own look. For standard input (`water fmt -`), it is the one around the current folder. Editors format
  in the same way, and VS Code also indents new lines like that.
* A line that is over 20 characters longer or shorter than its neighbours begins a new column, so that it does not move all others.
* With `max_line`, a line that is too long breaks around the arguments of a call, the parameters of a function or the items of a list, so that each has its own line, and before each `|>`
  of a pipe. The outermost comes first, and what is inside only if its line is still too long. Numbers of a list fill their lines. Nothing else breaks: texts with what is in their holes, comments, types in `<...>`,
  operators, and blocks of macros with `@fmt(raw)`. A comment behind the code does not count.
  The names of a function, as in `(sum, x) =>`, stay together.
* `@fmt` before a macro [decides about the blocks of its calls](syntax.md#attributes), whatever the project wants.
* `handlers` and `calls` make a project consistent, and never change what the code does. `water fmt` knows no types, so it looks up each name in the file, in all modules that it
  imports, and in the library. It leaves the code as it is if one of the imports is missing, if functions with the same name differ in what counts here, if a comment or a line break
  would get lost, and inside of macro calls (also `orders` and `mock` of `std.test`), `quote:` and texts such as `"{f(() => g())}"`. A function that only a macro makes, under a name that it puts together, is unknown to it.
* Only a call can stand without a `=>`: `f(() => g() + 1)` becomes `f () => g() + 1`. In a step of a pipe, `x |> f(_, () => g())` stays. So do blocks, `f:` and `f(fn():`, because their last line is the value in one and not in the other.
* A function with a `=>` keeps its parentheses in the short form, or gets them, where something else than the end of the line, `|>`, a bracket, the `:` of a header or the `else` of a `let` follows,
  between commas, in `if ... then ... else ...`, and if a pipe or a line break is in it. So `xs.map(x => x + 1).len()` and `[f(x => x), 1]` stay.
* A type that nobody writes any more may leave an `import` without a use, which `water lint` reports.
* After an error in `fmt:`, no file is changed. Errors elsewhere in `project.water` do not matter here.

## Tests

`water run tests/all.water` tests `target/bootstrap/water`, or the compiler that `WATER_BIN` names. Words after it pick parts, such as `check fmt`. The tests are `tests/syntax` (specification), `tests/check` (programs that must be rejected), `tests/migrate` (code of older versions) and
`tests/run` (programs and their output), `tests/editor` (what `water lint` and `water lsp` say), and `tests/session` (`water i`, also on a terminal). The programs also run with
AddressSanitizer, which finds leaks and uses of freed memory. `tests/heap` tests the heap of the runtime alone, with many threads. The part `apps` builds [apps/wgrep](../apps/wgrep) and runs its tests. `water run tests/syntax/check.water` checks the syntax suite with
a second reader and parser, and compares them with the compiler on damaged input.

## Benchmarks

After `./bootstrap.sh`, `water run bench/run.water` measures build times, sizes, memory, and four programs against the same work in C.
Run it again after a change to a backend, on the same idle machine, and compare.
