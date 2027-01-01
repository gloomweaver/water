# The compiler, step by step

This page follows a few lines of Water from the source to machine code. For each step it says what goes in, what comes out, and where to start reading. [The map](README.md) shows how the
steps fit together. Each section can be read alone.

* [The example](#the-example)
* Read: [reader](#the-reader), [parser](#the-parser), [macros](#macros), [names](#names-of-all-modules)
* Check: [types](#types), [checker](#the-checker), [who frees what](#who-frees-what), [calls](#calls), [capabilities](#capabilities), [after the last function](#after-the-last-function)
* Translate: [IR](#the-ir), [Cranelift](#cranelift), [LLVM](#llvm), [QBE, WebAssembly, memory](#the-other-ways)
* Around it: [errors](#errors), [warnings and editors](#warnings-and-editors), [`water fmt`](#water-fmt), [`water migrate`](#water-migrate)
* [Where to start reading](#where-to-start-reading)

## The example

```water
error NoName

macro twice(x):
  quote:
    $x + $x

fn greet(name: Str) -> Str | NoName:
  return NoName() if name == ""
  let shout = twice(name)
  "Hello, {shout}!"

fn main(io: cap Stdio):
  match greet("Ada"):
    s: Str -> io.print(s)
    NoName -> io.print("who?")
```

It prints `Hello, AdaAda!`. It is small, but it has a macro, a result that can fail, text that needs memory, and a capability. Save it as `greet.water` to follow along.
[The map](README.md#see-each-step-yourself) lists the commands that print each step.

## The reader

**In:** the text of one file. **Out:** a tree of `Node`. **Start at** `read` in `compiler/reader.water`.

The reader knows brackets, lines and indentation. It knows nothing about what words mean. This is `greet`:

```
(group fn greet (parens (group name : Str)) -> Str | NoName
  (block
    (group return NoName (parens) if name == "")
    (group let shout = twice (parens (group name)))
    (group (text (group "Hello, ") (group (braces (group shout))) (group "!")))))
```

* A **group** is one line, or one part between commas.
* A **block** is the indented lines after a `:`.
* A **text** with holes is a list of pieces. The code in `{shout}` is read like all other code.

A `Node` has a `kind`, a `pos`, and either a `text` (words, numbers, operators) or `kids` (everything that contains something). `pos` stays with the code through all later steps, so an error can
always point to the source. `mark` is for [macros](#macros).

The struct `Reader` holds the place in the text. `lines` reads a block, and calls itself for the blocks inside. The kinds of nodes are constants at the top of the file.

**Why it is a step of its own:** a macro gets these trees and gives back others. So a macro can take code that is no valid Water, as long as its brackets and lines are right.

Errors start with `R`. [Chapter 1 of the specification](../syntax.md#1-the-reader) has all rules.

## The parser

**In:** the tree of a file, and the macros it can use. **Out:** a list of `Item`: functions, structs, constants and so on. **Start at** `parse` in `compiler/parser.water`, then `item`, `stmt` and `expr`.

`greet` is now this. The command that prints it does not run macros, so `twice` is still a call:

```
(fn greet (params (name Str)) (union Str NoName)
  (do
    (if (== name "")
      (do (return (call NoName))))
    (let shout (call twice name))
    (text "Hello, " shout "!")))
```

`return ... if ...` has become an ordinary `if`. Short forms end here, as far as possible, so the checker has less to know. `compiler/ast.water` has all types that the parser makes. It is short, and a good file to
have open next to any other.

Two values go through the whole parser:

* `Parser` has the macros, and how deep the macro calls are.
* `At` is the place in the tree: which group, and which word in it. A method that reads something moves it forward.

**Operators** are read by `binary`. `level` gives every operator a number, from `or` (0) to `*` (11). `binary` takes the next operator only if its number is high enough, and calls itself for the right side. So
`a + b * c` becomes `a + (b * c)` without a grammar table.

Errors start with `G`.

## Macros

**In:** the trees of the arguments. **Out:** a tree, which the parser reads in place of the call. **Start at** `expand` in `compiler/parser.water`.

`collect_macros` looks for macros before anything is parsed, so a macro may be used above its definition. There are two kinds:

```mermaid
flowchart TD
  call["twice(name)"] --> q{"is the macro only<br/>a quote with<br/>its arguments?"}
  q -->|yes| fill["fill: copies the tree and<br/>puts the arguments in"]
  q -->|no| prog["run_macro: compiles the<br/>macro to a program"]
  prog --> ask["sends the arguments,<br/>gets a tree back"]
  fill --> stmts["parser reads the tree"]
  ask --> stmts
```

`twice` is of the first kind. `fill` turns `$x + $x` into `name + name`. No program runs.

A macro with more in it, such as a loop, has to run. The compiler cannot interpret Water, so `run_macro` in `compiler/driver.water` does this:

1. `macro_program` in `compiler/gen.water` compiles the macro, and what it calls, to a program of its own.
2. `start` puts the program into the cache under `ct-` and a checksum, and starts it. The next build finds it there.
3. `ask` sends the arguments through a pipe and waits for the answer. Trees travel as bytes, `decode` reads them.
4. If the macro asks for something, such as `Ast.expand`, the compiler answers and waits again.

The program keeps running for further calls of the same macro. If it takes too long, the compiler stops it and reports an error.

**Names in a macro stay apart from names around the call.** Every expansion gets a number, the `mark`. All words that come from the macro carry it, and words from the caller keep theirs. `shout` with mark 0 and `shout` with
mark 5 are different variables. `Prog.marks` remembers which module each mark's macro is from, so a macro can call functions that the caller has not imported.

**Macros that know types** (with a `Typed` parameter) have to wait. `typed` in `driver.water` checks the program first, runs those macros with what it learned, and adds their code.

## Names of all modules

**In:** the items of each file. **Out:** one `Prog`. **Start at** `compiler/prog.water`.

`Prog` has a table for each kind of thing: `funs`, `structs`, `caps`, `consts`, `aliases`. Each `Module` has a map from a name to a `Decl`, which says what kind of thing it is, and at which place in the table.


`Prog.find` looks a name up. It tries the module, and then the prelude. For `json.parse`, it looks for `parse` in the module that is imported as `json`. For a name from a macro, it uses the macro's module instead of the caller's.

Names that start with `native_` are functions of the runtime. Only the prelude can use them.

## Types

**In:** a type in the source. **Out:** a number. **Start at** `resolve` and `lay_out` in `compiler/types.water`.

Inside of the checker, a type is an `Int`: its place in the table `Types.all`. What the compiler knows about it is in `Info`: its parts, its size, whether it owns memory. Asking for `[Int]` twice gives the same number. Two
spellings of one type, such as `A | B` and `B | A`, can have two numbers, so compare types with `same` and not with `==`.

Three things are enough to read most IR:

| Type | In memory |
| --- | --- |
| `Int`, `Bool`, a capability, ... | one value in a register |
| `Str`, `[T]` | 24 bytes: address, length, capacity |
| a struct | its fields, one after the other |
| a union | 8 bytes that say which type it is (the **tag**), then room for the largest one |

Everything that does not fit into a register is passed by its address. `agg` tells which types are like that.

The result of `greet` is `Str | NoName`, so it has 8 + 24 = 32 bytes. A type has the same tag in every union. So turning `Str | NoName` into `Str | NoName | Other` only copies bytes. The numbers are given in
the order in which types are met, so they can change with any edit. In this page, `Str` is 12 and `NoName` is 44.

## The checker

**In:** the `Prog`. **Out:** IR, or the first error. **Start at** `value_of` in `compiler/gen.water`.

Checking and writing IR happen together. Each function that checks an expression also writes the code for it. That makes `gen.water` long, but there is only one place for each kind of expression.

```mermaid
flowchart TD
  program["program"] --> all["check_all: every function<br/>that is not generic"]
  all --> fun["top_fun: one function"]
  fun --> block["block, stmts, stmt:<br/>one statement after the other"]
  block --> expr["expr: one expression"]
  expr --> valueof["value_of: one branch for<br/>each kind of expression"]
  valueof -->|"parts of it"| expr
```

`value_of` is one large `match` over the kinds in `ast.water`. To see how something works, find its branch there and follow the call.

`expr(g, p, e, want)` takes four things that you meet everywhere:

* `g`, the `Gen`: everything that changes while checking. `compiler/emit.water` has it.
* `p`, the `Prog`: does not change while code is written.
* `e`, the expression.
* `want`, the type that the code around it needs, or `ANY` if that is open. This is how `[]` learns what kind of list it is.

It gives back a `V`, a value:

| Field | Says |
| --- | --- |
| `t` | the type |
| `r` | where it is in the IR: a register, a number or `$data` |
| `shared` | whether we own it (`OWN`), or it belongs to something that cannot change (`FIXED`) or can (`VAR`) |
| `reg`, `life` | how long it is valid |

### From source to IR

This is the whole of `greet`. The notes on the right are added here, the IR has no comments.

```
function $w_greet_205(l %ret, l %p7938 24) {     name, 24 bytes at %p7938
@start
  %t7948 =l alloc8 8
  %t7949 =l alloc8 32                            room for values
  %t7953 =l alloc8 24
  %t7964 =l alloc8 24
  %t7966 =l alloc8 32
  %t7943 =l call $h_eq324(l %p7938, l $d7942)    name == ""
  jnz %t7943, @l7944, @l7945
@l7944
  begin %t7949
  storel 44, %t7949                              the tag of NoName
  %t7950 =l add %t7949, 8
  blit %t7949, %ret, 32                          return it
  ret
@l7951
  jmp @l7946
@l7945
  end %t7949
  jmp @l7946
@l7946
  call $rt_str_concat(l %t7953, l %p7938, l %p7938)    let shout = name + name
  call $rt_show_begin()                          "Hello, {shout}!"
  call $rt_show_str(l $d7961)
  call $rt_show_str(l %t7953)
  call $rt_show_str(l $d7963)
  call $rt_show_end(l %t7964)
  storel 12, %t7966                              the tag of Str
  %t7967 =l add %t7966, 8
  blit %t7964, %t7967, 24                        and the text behind it
  call $rt_str_drop(l %t7953)                    frees shout
  blit %t7966, %ret, 32
  ret
@l7970
  hlt
}
```

How to read it:

* **`%ret`** is the address where the caller wants the result. The result is 32 bytes, too large for a register.
* **`alloc8 24`** makes room for 24 bytes on the stack. `blit a, b, 24` copies 24 bytes from `a` to `b`.
* **`$d7942`, `$d7961`** are texts in the program: `""` and `"Hello, "`.
* **`begin` and `end`** say when a place is in use, so that two branches can have the same bytes.
* **`$h_eq324`** is a helper that the compiler writes once for each type that needs it: equal, copy, drop, hash, print. See `helper_body`.
* **Some blocks are never reached**, such as `@l7951`. They come from code after a `return`. Writing them is simpler than finding out, and the backend leaves them out.

### How one line is made

`"Hello, {shout}!"` has type `Str`, but the function gives `Str | NoName`. `conv` closes the gap between what we have and what is wanted. Here it stores the tag 12 and the text behind it. If there is no way, `conv` is
where this message comes from:

```
error[E100]: expected `Int`, found `Str`
```

The IR itself is written by a few small methods of `Gen` in `emit.water`: `op` writes an instruction with a result, `o` one without, `slot` makes room, `label` invents a name for a block, `place` begins it, `jmp` and `jnz` go to it. They write to `Fx`, the function
that is being compiled. `Fx` also has its variables (`locals`), its loops, and what has to be freed.

### Generic functions

`fn same<T>(x: T) -> T` has no code by itself. When somebody calls it with an `Int`, `instance` puts a job on a list, and `drain` works the list off. Each set of types gets its own function:

```
function l $w_same_7957(l %p7960) {             same<Int>
function $w_same_7967(l %ret, l %p7970 24) {    same<Str>
```

So an error in a generic function may only show when it is called with a certain type.

## Who frees what

Water has no garbage collector. **Every block of memory has one owner**, a variable or a field. When the owner ends, the memory is freed. The compiler writes the calls that do it. In `greet`, that is
`rt_str_drop(%t7953)`. Only things that are made for sharing, such as `Chan` and `Arc`, count how many hold them.

[How memory works](../details.md#how-memory-works) describes the rules for users. In the compiler, these are the parts:

| Function | When |
| --- | --- |
| `hold_value` | a variable gets a value: writes down that it has to be freed |
| `temp` | a value has no name: it is freed when the statement ends |
| `take` | somebody else becomes the owner: we no longer free it |
| `own` | somebody needs to own it. Copies it if it belongs to something else |
| `last_use` | is this the last time that the variable is used? Then it can be moved, not copied |
| `cleanup` | a block ends: writes the code that frees what is on the list |
| `give_back` | `return`, or `?` with an error: frees everything first |

This shows a copy and a move:

```water
fn twice(name: Str) -> [Str]:
  let a = name + "!"
  var out: [Str] = []
  out.push!(a)
  out.push!(a)
  out
```

The list owns its texts. The first `push!` has to copy `a`, because `a` is used again. The second one is the last use, so it takes the 24 bytes of `a` themselves:

```
  call $rt_str_copy(l %t7970, l %t7959)           first push: a copy
  ...
  blit %t7959, %t7978, 24                         second push: a itself
  call $memset(l %t7959, w 0, l 24)               a is empty now
```

`memset` is there because the end of the function still frees `a`. An empty text has nothing to free, so this does no harm, and it stays right if only one branch has moved the value.

Parameters do not own what they get, which is why `greet` does not free `name`. Only a `sink` parameter does.

**When you change this code**, run the `memory` part of the tests. It finds memory that is never freed or freed twice. `compiler/copies.water` warns about copies that nobody asked for, see [Copies](../details.md#copies).

## Calls

**Start at** `call` in `compiler/gen.water`. There are many ways to write a call, and each has its function:

| Call | Function |
| --- | --- |
| `greet("Ada")` | `global` |
| `json.parse(s)` | `call_member`, for a module |
| `Chan.new<Int>(1)` | `static_call` |
| `out.push!(a)` | `method`, then `struct_method`, `cap_method` or `builtin_method` |
| `f(1)`, where `f` is a variable | `call_value` |

They meet in `prepare`, which does what all calls need:

1. puts arguments with a label at their place, and adds defaults,
2. finds out the type parameters by comparing types (`unify`),
3. converts each argument to the type of its parameter,
4. adds capabilities that the call left out (`thread`).

Then `emit_call` writes the call.

## Capabilities

At run time, a capability is the address of a table. First comes an address for its own data, then one function for each thing that it can do. `io.print(s)` in `main` is:

```
  %t8000 =l loadl %t7983            io: the address of the table
  %t8001 =l loadl %t8000            its data
  %t8002 =l add %t8000, 8
  %t8003 =l loadl %t8002            the first function: print
  call %t8003(l %t8001, l %t7998)
```

So a function that uses `io` cannot tell whether it prints to the screen or calls a handler from a `with`. This is the table that `main` gets:

```
data $d8742 = align 8 { l 0, l $w_native_Stdio_print_8736, l $w_native_Stdio_eprint_..., ... }
```

* **A handler** (`with io = Stdio:`) makes a table on the stack, with its own functions. See `handler`.
* **A limit** (`fs.limit(read: "x")`) is a table, too. Its functions test the path and then call the table behind it. See `limit`.
* **A bundle** (`cap Shop = Fs + Net`) is the address of a list of tables.

**Capabilities that are missing in a signature.** Here `two` needs `fs`, but does not say so:

```water
fn two():
  three()

fn three(fs: cap Fs):
  let _ = fs.read("x")

fn main(fs: cap Fs):
  with fs
  two()
```

```mermaid
flowchart TD
  thread["thread: looks for fs<br/>in the blocks around the call"] -->|found| ok["passes it on"]
  thread -->|"not found"| wants["writes it down in g.wants"]
  wants --> spread["spread: gives two and its<br/>callers a hidden parameter"]
  spread --> again["checker starts again"]
  again --> thread
```

In the IR, `two` has become `$w_two_207(l %p7959)`. Starting again costs time, so `guess` in `compiler/needs.water` finds most of these before the first round, only by the names of the functions that are called. `right` tests afterwards
whether the guess was correct. `water check --needs` lists what was added.

**Tasks** need more: a capability must still be there when the task runs. `compiler/tasks.water` tests that at the end, when all calls are known.

## After the last function

**Start at** `output` in `compiler/gen.water`.

1. **`water_main` is written.** It is the function that the runtime calls:

   ```
   export function w $water_main() {
   @start
     call $rt_lock(l $d8743)
     call $w_main_207(l $d8742)
     ret 0
   }
   ```

   `$d8743` is a text with what the operating system should allow. `lock_text` makes it from the capabilities of `main`. Here it is empty: a program that only prints needs nothing more.
2. **What is not used goes away.** `reachable` in `compiler/ir.water` starts at the exported functions and keeps what they call. The checker has seen the whole library, but only a few functions of it are left.
3. **Constants** that call functions are computed, as described in [the map](README.md#who-calls-what), and the checker runs once more with their values.

## The IR

**In:** text from the checker. **Out:** text for a backend. [ir.md](../ir.md) is the full description.

The checker writes text, and never looks at it again. Backends read it into a `Module` with functions, blocks and instructions (`parse` in `compiler/ir.water`). `verify` tests that it follows the rules: every register is set once
and before its use, the classes fit, and every block ends with a jump, a `ret` or a `hlt`. The tests always do this. If you change the checker, do it too, with `WATER_VERIFY=1`. A wrong line is much easier to find there than in a crash.

`build_in` in `compiler/driver.water` calls the backend and then the linker.

## Cranelift

**Used by** `water run` and `water build`, because it is fast. **Start at** `object` and `function` in `backend/cranelift/src/lib.rs`.

It is a program of its own, `water-cranelift`, in Rust: IR file in, object file out. `backend/cranelift/src/water.rs` reads the IR. `function` translates one function, and `ins` one instruction. Large programs are divided between up to 8 threads.

One thing is more than translation: `slots` looks for places on the stack whose address nobody else gets. Those become registers. In `greet`, the 32 bytes of the result are never written to the stack first. This is the end of `greet` on x86-64:

```
movq   $0xc,(%rdi)          tag 12 = Str
mov    %rbx,0x8(%rdi)       address
mov    %r12,0x10(%rdi)      length
mov    %r13,0x18(%rdi)      capacity
```

The two `blit`s from the IR are gone.

## LLVM

**Used by** `--release`, because its code is faster. **Start at** `translate` in `compiler/llvm.water`.

It writes the text that `clang` reads. The start of `greet`:

```
define internal void @w_greet_205(ptr %ret, i64 %p7938)
```

LLVM wants to know which values are addresses (`ptr`), and the IR only has `l`. So `study` follows the values through each function: what is used as an address is one. In `%ret` it found that, in `%p7938` not. That is not wrong, because the
number is turned into an address where it is used. LLVM only knows less.

The runtime comes along as LLVM code, so that LLVM can also put small `rt_` functions into the program's own. Large programs are cut into parts by `compiler/parts.water`, and the parts are compiled at the same time.

## The other ways

* **QBE**, a small C program. `qbe` in `compiler/ir.water` rewrites the few lines that it does not know. It is a second opinion: if a test fails with one backend only, the mistake is probably in there, and not in the checker.
* **WebAssembly**, `translate` in `compiler/wasm.water`. Only the editor on the web page uses it.
* **Into memory**, `backend/jit`. It uses the code for Cranelift, but writes the machine code to memory and not to a file. `water i` and `eval` need this.
* **`--debug`** uses LLVM without optimizing. `compiler/debug.water` adds lines to the IR that name places and variables (`dbgloc`, `dbgvar`), and `compiler/dwarf.water` turns them into what a debugger reads.

**`eval`** puts the checker into your program. `compiler/worker.water` is a small process with the checker and the backend for memory. It gets code, compiles it, runs it, and sends the result. Before it reads any code, it locks itself.

## Errors

**Start at** `fail` in `compiler/reader.water` and `show` in `compiler/driver.water`.

An error is a value: `Error` with a code, a place and a message. Each function gives it to its caller with `?`, so the first error ends the build.

| Code | From |
| --- | --- |
| `R...` | reader |
| `G...` | parser |
| `E...` | checker, macros, capabilities |
| `W...` | warnings of `water lint` |
| `F001` | `water fmt`, if it would change the meaning. That is a bug in Water |

To find where a message comes from, search for its code: `grep -rn '"E107"' compiler`.

**An editor needs all errors, not only the first.** So for `water lint` and `water lsp`, `notes.on` is set. Then `go_on` writes the error down, and goes on with the next statement. From then on, no IR is written. With this file, `water check` shows
the first error, and `water lint` also the second:

```
fn f(x: Int) -> Str:
  let a = x
  a +

fn main():
  let y = f(1)
  y.foo()
```

```
edit.water:3:5: error[G002]: expected an expression
edit.water:7:3: error[E101]: `Str` has no function `foo`
```

For that, `compiler/repair.water` changes the text around a mistake until the reader accepts it. Nothing moves in its line, so all places stay right.

## Warnings and editors

**Start at** `serve` in `compiler/lsp.water`, and `index` in `compiler/look.water`.

`water lsp` reads messages of the editor and answers them. When the text changes, it checks the whole program again. There is no second, simpler checker for editors.

```mermaid
flowchart TD
  ed["editor: text has changed"] --> serve["serve"]
  serve --> look["look_at: the same steps as<br/>a build, but without IR"]
  look --> index["index: all names,<br/>where each is defined<br/>and used"]
  index --> ans["go to definition,<br/>rename, hover"]
  index --> warn["warnings"]
  look --> err["errors"]
```

While the checker works, it writes down what an editor may ask, such as the type of each variable. `compiler/notes.water` keeps that. `index` puts it together with the names. `warnings` uses the same table: a variable without a use is `W001`.

| Code | Warns about |
| --- | --- |
| `W001`, `W002` | a name or an import that nothing uses |
| `W003` | a `var` that never changes |
| `W004` | code that never runs |
| `W005`, `W008`, `W009` | capabilities that are wider or open longer than needed, or that should be a bundle |
| `W006` | a hidden copy in a loop |
| `W007` | an `inout` that is not needed |

## `water fmt`

**In:** text. **Out:** the same program as text. **Start at** `format` and `once` in `compiler/fmt.water`.

It does not use the parser. The reader can note everything that it sees (`read_events`), comments too. `fmt` goes through these notes, and writes each word again with the right space before it. So it also works for code inside of macros.

At the end, it reads its own result. If the tree or the comments differ from before, it changes nothing and reports `F001`. A mistake in `fmt` cannot break code this way.

`compiler/forms.water` changes code that can be written in a short and in a full way to the one that the project wants. `compiler/wrap.water` breaks long lines, if a project sets a limit. [How `water fmt` formats](../details.md#how-water-fmt-formats) has the rules.

## `water migrate`

**In:** a project for an older version. **Out:** the same project for this one. **Start at** `run` in `compiler/migrate.water`.

There is one file for each version that changed the language, such as `from_0_6.water`. Its `find` gets the files and gives back a list of changes: at this place, replace this by that. `step` applies them and asks again, until nothing is left.
A change often needs types, so `find` can use what the checker knows and the errors that it gives.

A new version that breaks code needs a new file, one line in `find`, and one in `VERSIONS`.

## Where to start reading

| If you see ... | Open | At |
| --- | --- | --- |
| a change to lines, brackets, comments | `reader.water` | `lines` |
| new syntax | `parser.water`, `ast.water` | `item`, `stmt`, `primary` |
| a macro that gives the wrong code | `parser.water`, `driver.water` | `fill`, `run_macro` |
| a name that is not found | `prog.water` | `find` |
| a size, a layout, two types that should be equal | `types.water` | `lay_out`, `same` |
| how an expression works | `gen.water` | `value_of` |
| how a statement works | `gen.water` | `stmt` |
| a method of `Str`, `[T]` or `Map` | `builtin.water`, `gen.water` | `builtin_method` |
| "expected ..., found ..." | `emit.water` | `conv` |
| a leak, a double free, a copy too many | `emit.water`, `gen.water` | `own`, `last_use`, `cleanup` |
| a capability that is not passed on | `gen.water`, `needs.water` | `thread`, `spread` |
| a program that is wrong with one backend only | `llvm.water`, `lib.rs` | `translate`, `function` |
| something in the editor | `lsp.water`, `look.water` | `request`, `index` |
