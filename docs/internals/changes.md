# Words, and where to change what

This page is for looking things up. The first half has the words that you meet everywhere in the code. The second half says, for a common change, which places it touches. That is also what to look for in a pull request.

* **Words:** [trees](#trees), [the checker](#the-checker), [memory](#memory), [capabilities](#capabilities), [the running program](#the-running-program), [short names](#short-names)
* **Changes:** [building what you change](#building-what-you-change), then
  [a message](#the-text-of-an-error), [a warning](#a-warning), [an option of `water`](#an-option-of-water), [a flag of `wgrep`](#a-flag-of-wgrep),
  [a method](#a-method-of-a-built-in-type), [a function of a capability](#a-function-of-a-capability), [a runtime function](#a-function-in-c),
  [a module or a macro](#a-module-or-a-macro), [a syntax form](#a-syntax-form), [an instruction of the IR](#an-instruction-of-the-ir)
* [What every change needs](#what-every-change-needs), and [how to read a pull request](#how-to-read-a-pull-request)

## Words

### Trees

| Word | Means |
| --- | --- |
| **atom**, **group**, **block** | parts of the tree of the reader: a word or a sign, a line, and indented lines |
| **item** | something at the start of a line: a function, a struct, an import, a test |
| **mark** | a number on each name that says which macro call it came from. 0 is the source. Two names are the same only if their marks are, too |
| **hygiene** | that names of a macro and names around its call do not mix. `mark` is how it works |
| **quote**, **hole** | code as a value, and the `$x` in it that is filled in |
| **Typed** | a parameter of a macro that gets code whose types are known already |

### The checker

| Word | Means |
| --- | --- |
| **lower**, **IR** | to turn checked code into simple steps, and the language of these steps |
| **generic**, **instance** | a function with `<T>`, and the copy of it for one real type |
| **want** | the type that the code around an expression needs. `ANY` if that is open |
| **settle** | to decide later what an open type is, as for `var out = []` at the first `push!` |
| **conv** | to turn a value into the type that is wanted. Most messages with "expected" come from there |
| **intrinsic** | a name with `__` in front: a call of a C function |
| **backend** | what turns IR into machine code: Cranelift, LLVM or QBE |

### Memory

| Word | Means |
| --- | --- |
| **owner** | the one variable or field that frees a block of memory when it ends |
| **borrow**, **shared** | to use a value that somebody else owns. In `V`, `shared` says whose it is |
| **move** | to give a value to a new owner without a copy. The old variable is empty afterwards |
| **sink** | a parameter that becomes the owner |
| **cleanup** | an entry in the list of what a block has to free at its end |
| **region**, `reg` | in which arena a value is, if it is in one. It must not get out of it |
| **life** | the cleanup after which a borrowed value is gone |
| **temporary** | a value without a name. It ends with its statement |
| **slot** | a place on the stack for a value that does not fit into a register |
| **tag** | the number in a union that says which type it is |

### Capabilities

| Word | Means |
| --- | --- |
| **handler** | the functions behind `with io = Stdio:`, which stand in for the real ones |
| **limit**, **rule** | `Fs.limit(read: "data/**")`, and the text in it |
| **bundle** | one name for several capabilities: `cap Shop = Fs + Net` |
| **thread** (in `gen`) | to pass a capability on to a call that does not name it. It has nothing to do with threads of the system |
| **need** | what a function uses only because of the functions that it calls |
| **lockdown** | what the operating system forbids the whole program, after the capabilities of `main` |
| **sandbox** | the same for code that is not trusted: macros, constants, `eval`, `Ffi.Sandbox` |
| **fake** | what a test gets in place of the system, such as `test.fs` |

### The running program

| Word | Means |
| --- | --- |
| **task** | a function with a stack of its own. Many of them share a few threads |
| **runner** | a thread that runs tasks |
| **scope** | the block that waits for all tasks that were started in it |
| **park**, **ready** | a task stops to wait, and a task can go on |
| **line** (in `rt.c`) | the tasks that wait for the same thing, in order |
| **arena** | memory that is freed all at once |
| **crash**, **panic** | the program, or the code in a `catch`, stops. An **error** is something else: a value that a function returns |

### Short names

Some names are everywhere, so they are short:

| Name | Is | In |
| --- | --- | --- |
| `g`, `Gen` | all that changes while checking | `emit` |
| `p`, `Prog` | all modules of the program. In the parser, `p` is the place in a line | `prog` |
| `l`, `Loader` | what `driver` has loaded so far | `driver` |
| `Fx` | the function that is being written | `emit` |
| `V` | a value: its type, where it is, who owns it | `emit` |
| `Loc` | a place that can be read or changed, such as `a.b[1]` | `emit` |
| `Info` | what is known about a type. The type itself is a number | `types` |
| `Node`, `Ty`, `Expr`, `Stmt`, `Item` | parts of the trees | `reader`, `ast` |
| `Pos` | file, line and column | `reader` |
| `Here` | what belongs to the current thread or task | `rt.c` |
| `w`, `l`, `b`, `h` in the IR | 4, 8, 1 and 2 bytes | |

## Building what you change

```sh
./bootstrap.sh                                                       # once, makes target/bootstrap/water
export WATER_CRANELIFT=$PWD/target/bootstrap/water-cranelift         # once for each terminal
```

Then, after each change:

```sh
target/bootstrap/water run compiler/embed.water                      # only after a change in std/ or runtime/
target/bootstrap/water build compiler/main.water -o /tmp/water       # the compiler with your change, in seconds
/tmp/water run try.water
WATER_BIN=/tmp/water target/bootstrap/water run tests/all.water check
```

The last word chooses [a part of the tests](README.md#how-the-compiler-builds-itself).

## The text of an error

1. Search for a part of it that has no name or number in it: `grep -rn 'printing needs a capability' compiler std`. Leave out `compiler/files.water`, which is made from `std/`.
2. Change the text there. That is all, because tests compare the code and the place, and mostly not the text.
3. If the docs show the message, change it there: `grep -rn 'printing needs' docs`.

A **new** error is `fail("E100", pos, "...")` in the checker and `wrong(...)` or `fail("G002", ...)` in the parser. It needs a case in `tests/check`:

```
=== vectors have no shifts to the left
fn f():
  Simd.splat<U8, 16>(1) << Simd.splat<U8, 16>(1)
--- error E100 2:25
```

In a pull request: does the place (`2:25`) point to what somebody has to change? Does the text say what to write instead?

## A warning

1. `warnings` in `compiler/look.water` goes through all names of a file, with how often each is read and changed. Most warnings are one more `if` there.
2. A case in `tests/editor/lint.txt`, and also cases where it must **not** come.
3. The list in [The compiler](compiler.md#warnings-and-editors).

In a pull request: run `water lint` on `compiler/main.water` and on files of `std/`, before and after. That is a lot of real code, and each new line there is either a find or a wrong warning.

## An option of `water`

1. `run` in `compiler/main.water` has a loop over the arguments. Add an `else if` there, with the commands that take the option.
2. `USAGE` at the top of the same file is the help.
3. If only the loading or checking needs it, put it into `flags`. `driver.water` asks for it with `flags.contains("--name")`.
4. `options` and `usage` in `tests/all.water`, and the section in `docs/details.md`.

In a pull request: `water run` gives everything after the file to the program. So an option that the loop does not know ends the options, and nobody gets an error.

## A flag of `wgrep`

Here `command` does most of it. [When you change `wgrep`](wgrep.md#when-you-change-wgrep) has the four places.

## A method of a built-in type

Most methods are ordinary functions in `std/prelude.water`, with the type in front. This is a whole new method:

```water
# The text twice, one after the other
fn str_twice(s: Str) -> Str:
  s + s
```

After building, `"ab".twice()` gives `abab`. The comment above is what editors show.

Few methods are in the compiler, in `builtin_method` of `compiler/gen.water`: those that need to know how a list lies in memory, such as `push!`, `pop!` and `last`. Such a method also needs a line in `compiler/known.water`, which has the text for editors. The tests complain if it is missing.

Then a test in `tests/run`, and the table in `docs/library.md`.

## A function of a capability

For example one more function of `Fs`. Write it into `cap Fs` in `std/prelude.water`, and let the compiler lead you:

```
std/prelude.water:1061:6: error[E105]: this needs a `fn size_of`
  impl Fs for FsLimit:
       ^
```

These are the places:

| Place | What goes there |
| --- | --- |
| `cap Fs` | the name and the types |
| `native_Fs_size_of` | what it does in a real program, often with a [C function](#a-function-in-c) |
| `impl Fs for FsLimit` | **the check of the limit**, then the same function of `self.inner` |
| `impl Fs for MemFs` in `std/test.water` | what it does in tests |
| `docs/library.md` | the table of `Fs` |

If `native_Fs_size_of` is missing, the message is less clear: `the system has no cap Fs to give to main`.

In a pull request, look at `FsLimit` first. The compiler only sees that the function is there. It does not see whether it asks `limit_enter`. A function that takes a path and does not ask makes a hole in every limit. `tests/run/limits_all.water` calls each one behind a limit.

## A function in C

1. `rt_name` in `runtime/rt.c`, next to others of its kind.
2. `__name<T>(...)` in the prelude. For another file of `std/`, [the list](std.md#how-a-module-gets-into-a-program) has to allow it.
3. The same function in `site/wasm/`, if programs in the editor of the web page should have it.

In a pull request, compare by hand, because nothing else does: the number of arguments, their order, and for each one whether it is a number or an address. Does it set `last_errno` on each way that fails? If it waits, does it park the task? See [How Water code calls C](runtime.md#how-water-code-calls-c).

## A module or a macro

See [When you change the library](std.md#when-you-change-the-library).

In a pull request with a macro: ask for what it writes, for one small example. That is easier to judge than the macro.

## A syntax form

This is the largest kind of change, because many parts read the language. In this order:

| Step | File | At |
| --- | --- | --- |
| 1. The rule in words, with examples | `docs/syntax.md` | |
| 2. Only for a new sign or kind of line | `compiler/reader` | `lines` |
| 3. What the parser makes of it | `compiler/ast` | `Expr`, `Stmt`, `Item` |
| 4. Reading it | `compiler/parser` | `primary`, `stmt`, `item` |
| 5. Which variables it uses | `compiler/walk` | `of`, `of_block` |
| 6. Checking it and writing IR | `compiler/gen` | `value_of`, `stmt` |
| 7. Spaces, if the usual ones are wrong | `compiler/fmt`, `compiler/forms` | |
| 8. Names in an editor, colors | `compiler/look`, `editors/vscode/syntaxes` | `Index` |
| 9. Proofs, if it can stand in one | `std/proof` | `expr`, `statement` |
| 10. The second parser | `tests/syntax/grammar.water` | |

* **Before you do all this:** can it be written with what is there already? Many forms make other nodes: the parser turns the new form into an old one, and steps 5 to 9 are not needed.
* **A new kind in `ast.water`** makes the compiler complain at the `match` in `value_of` and at some others. Follow these messages.
* **Step 5 is easy to forget.** The `match` in `walk` has a `_` for all other kinds, so nobody complains there. But `walk` decides whether a variable is used again later. If it does not see a use, the value is moved away too early.
* **The second parser** is in Water, too, but shares nothing with the first. `tests/syntax/check.water` gives both the same random texts and compares. It finds what nobody thought of.
* **Old code:** if something that was right is now an error, `water migrate` needs [a step for it](compiler.md#water-migrate).

Tests: the tree in `tests/syntax/grammar`, errors in `tests/check`, what it does in `tests/run`, and `tests/fmt`. Run the part `memory`, too.

## An instruction of the IR

1. `docs/ir.md` says exactly what it does, for all inputs.
2. `compiler/ir.water` checks it, and writes it for QBE.
3. Each backend translates it: `function` in `compiler/llvm.water`, `backend/cranelift/src/lib.rs` (and `water.rs`, which reads the IR), `compiler/wasm.water`.
4. `gen.water` uses it.
5. A program in `tests/run`. It runs with each backend, and all have to print the same.

In a pull request, look for inputs at the edge: 0, the smallest number, a shift by 64. There the processors differ, so one backend may be right only on one machine.

## What every change needs

* **A test that fails without it.** That holds for repaired mistakes, too.
* **`CHANGELOG.md`**, under "Unreleased", if somebody who uses Water can see it.
* **The docs**, if they say something about it. The web page is made from `docs/`, but shows the last release. So for a new feature, `site/not_yet.water` takes the new sentences out again until the release. It stops with "has changed" if it cannot find its text.
* **These pages**, if a function that they name has another name now, or is gone.
* `water fmt` on all Water files. The part `fmt` of the tests checks that.

## How to read a pull request

1. **The tests first.** In `.out` and `.txt` files you see what is different for a user, in a few lines. If a test only changed its expected result, ask why.
2. **Then the docs**, for the same reason.
3. **Then the code**, one file after the other, in the order of a build: `reader`, `parser`, `gen`, `ir`, backends, `std`, `runtime`. For each file, its page here says what goes in and what comes out.
4. **Look at what is missing.** The lists above help more with that than the diff, which shows only what somebody thought of.

Some things deserve a second look:

| In the diff | Ask |
| --- | --- |
| a new `own`, `take` or `hold_value` in `gen` | is the value freed on each way, also with `?` and `return`? Did the part `memory` run? |
| a new branch before a general one | what goes another way now that did not before? |
| a loop that became faster | what about an empty text, and one shorter than 16 bytes? |
| anything in `limit_...`, `rules.water` or `the lockdown` | is there a test that something is still forbidden? |
| a lock or an atomic in `rt.c` | who else can come in between these two lines? |
| `std/crypto.water`, `std/encoding.water` | is there an `if` about a secret? |
