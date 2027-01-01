# The library, module by module

`std/` is the part of Water that is written in Water. This page says what is unusual in each file, so that you know what you are looking at. How to use the modules is in [Library](../library.md).
`std.regex` has [a page of its own](regex.md).

* First: [how a module gets into a program](#how-a-module-gets-into-a-program), [the prelude](#the-prelude)
* [Three ways of writing that come back](#three-ways-of-writing-that-come-back)
* [Macros](#macros): [`log.info`](#loginfo-the-smallest-one), [`html!:`](#html-the-type-decides-what-is-safe), [`@json`](#json-code-for-a-struct), [`routes`](#routes-a-tree-of-ifs), [`command`](#command-a-table-and-a-loop)
* [Modules without macros](#modules-without-macros)
* [Proofs](#proofs), [what tests use](#what-tests-use)
* [When you change the library](#when-you-change-the-library), [where to start reading](#where-to-start-reading)

## How a module gets into a program

```mermaid
flowchart TD
  files["std/json.water"] -->|"compiler/embed.water"| text["text in<br/>compiler/files.water"]
  text --> comp["inside the compiler"]
  comp -->|"import std.json"| same["read, checked and compiled<br/>like a file of the program"]
  same --> exe["only what the<br/>program uses"]
```

* There are no finished binaries of the library. `library` in `files.water` gives the text of a module, and then it is a file like any other.
* A file with `_` in its name, such as `regex_engine.water`, is a part of another module. Programs import that one, and an editor does not offer the part.
* Nearly everything is plain Water. The system is only behind names with `__` in front, which are [C functions](runtime.md#how-water-code-calls-c).

Few files may use such names: the prelude all of them, and `sched`, `test`, `crypto` and `http` those that a list in `global` of `compiler/gen.water` allows. So to see where the library touches the system, search for `__`.

## The prelude

`prelude.water` is what every file sees without an import. It is long, but most of it is one of these:

| In the file | What it is |
| --- | --- |
| `error FsError`, `error NetError`, ... | the errors of the system |
| `cap Fs`, `cap Net`, `cap Stdio`, ... | the capabilities: only the names of their functions |
| `native_Fs_read`, `native_Net_connect`, ... | what these functions do in a real program |
| `struct FsLimit` with `impl Fs for FsLimit` | what they do behind a limit |
| `str_lines`, `list_map`, `chan_send`, `int_add`, ... | the methods of built-in types |

Two rules help to find something:

* **A method of a built-in type is a function with the type in front.** `text.lines()` is `str_lines(text)`, and `xs.map(f)` is `list_map(xs, f)`.
* **`fs.read` of `main` is `native_Fs_read`.** Nobody writes this name in a call. The compiler puts these functions into the table that `main` gets.

A limit is a capability around another one. `fs.read(path)` with `Fs.limit(read: "data/**")` goes through these:

```mermaid
flowchart TD
  call["fs.read(path)"] --> lim["read of FsLimit"]
  lim --> enter["limit_enter: does a<br/>rule fit this path?"]
  enter -->|no| den["FsError.Denied"]
  enter -->|yes| nat["native_Fs_read"]
  nat --> leave["limit_leave"]
```

So two limits are one `FsLimit` in another, and both have to agree. What a rule means is in `compiler/rules.water`. `embed.water` adds this file to the prelude, because the compiler needs the same rules for the lockdown.

Functions that start with `taken_`, such as `taken_sort`, are a second version of a method. The compiler calls them if nobody uses the old list afterwards, so they can change it instead of copying it.

## Three ways of writing that come back

**A text and a place in it, instead of parts.** `json.Token` has a kind, a `start` and an `end`, and no text. `csv`, `http` and `gzip` do the same. Copying a part is the slow step, so they do it only for what somebody wants to keep.

**A channel with one value, for state that changes.** A capability cannot change itself: its functions get `self`, not `inout Self`. What is in a channel can change. So `gzip.Source` and most fakes of `std.test` keep their state in a `Chan` with room for one value. They take it out, change it and put it back.
While it is out, others wait, so this is a lock as well.

**`Source` and `Sink`.** Everything that reads or writes in parts does it through these two capabilities of `std.io`, with one function each. `io.FileSource` is one for a file. `gzip.Source` takes another `Source` and gives the unpacked data. So `csv`, `json.Stream` and `io.Reader` can read packed files without knowing it.

## Macros

A macro gets code and gives code. How the compiler runs it is in [The compiler](compiler.md#macros). To see what a call becomes, put the cursor on it in VS Code and choose *Expand Macro*. All results below come from there.

A file with a macro has two halves. One runs **while the program is compiled** and works with `Ast`. The other runs **in the program**, and is called by the code that the macro wrote. Look which half you are in: a line in `quote:` belongs to the second.

| Macro | In | Writes | Starts with |
| --- | --- | --- | --- |
| `info`, `warn`, ... | `log` | an `if` around `write` | `entry` |
| `html` | `html` | calls of `Sink` | `lines_of` |
| `@json` | `json` | four functions | `json` |
| `routes` | `web` | a function with the routes | `routes`, `checks` |
| `command` | `cli` | a struct with `parse` | `command`, `Made` |
| `embed`, `embed_dir` | `embed` | the content of files | `embed` |
| `@proof` | `proof` | nothing, it only says no | `prove`, `solve` |
| `orders`, `mock` | `test` | a loop, a handler | `orders`, `mock` |
| `re"..."` | `regex` | a pattern that is ready | [its page](regex.md) |

### `log.info`: the smallest one

`info(log, "paid", order: order)` becomes:

```water
if log.wants(2):
  log.write(Entry(
    level: 2, msg: "paid", fields: [Field(name: "order", value: order)],
  ))
```

That is the reason why it is a macro: a function would work out the message and all values first, also if nobody wants the entry.

### `html!:`: the type decides what is safe

```water
html!:
  <a href="/posts/{post.id}">{post.title}</a>
```

becomes

```water
var out = Sink()
out.put!(raw("<a href=\"/posts/"))
out.address_part!(post.id)
out.put!(raw("\">"))
out.show!(post.title)
out.put!(raw("</a>\n"))
out.done()
```

* `Page` reads the text like a browser does, and knows at each `{` where it is: between tags, in an attribute, in an address, in a script. `Place` lists these.
* **For each place there is one function of `Sink`.** `show` escapes `<`, `address_part` turns a space into `%20`. What a place must not take is missing in the type of its function: `code` takes only `Raw`, so a text in a script is an ordinary type error.
* `Page` also has the list of open tags. That is how the macro can say that `<a>` is never closed.

### `@json`: code for a struct

```water
@json
struct Point:
  x: Int
  label: Str?
```

keeps the struct and adds `to_json`, `write_json`, `from_json` and `read_json`. This is the one that writes:

```water
fn write_json(self, out: inout Str):
  out += "{"\x7b\"x\":"}{self.x}"
  out += "{",\"label\":"}"
  match self.label:
    None:
      out += "null"
    x: Str:
      let part1 = if is_plain(x) then x else escaped(x)
      out += "{"\""}{part1}"
      out += "{"\""}"
  out += "{"\x7d"}"
```

`\x7b` and `\x7d` are `{` and `}`. Nothing looks for fields while the program runs: the names are already in the text.

* **`Writer`** makes these lines. It collects texts and numbers that follow each other, and puts up to eight of them into one `out +=`. So `out` has to grow less often.
* **`Writer.value`** is the place that knows all types. Another struct is only a call of its `write_json`, so the macro does not need to know that struct.
* **`read_code`** is its counterpart for reading.
* **`names_json`** does the same for an `enum`, and **`new_json`** for a `type X = new T`.

Without the macro, there is `json.parse`. It makes a tree of `Json` values. Both use `json.Reader`, which goes through the text and says what comes next. `want` in it says what is allowed at this place, and `open` has the arrays and objects around it.

### `routes`: a tree of `if`s

```water
routes app(req: http.Request) -> http.Response | http.HttpErr:
  GET "/" -> web.text("home")
  GET "/notes/new" -> web.text("form")
  GET "/notes/{id: Int}" -> web.text("note {id}")
```

makes two functions. `choose` finds the number of the route, here with the inner part only:

```water
if part == "notes":
  if end < path.len():
    let from = end + 1
    let end = part_end(path, from)
    let part = path[from..end]
    if part == "new":
      if end == path.len():
        return 1 if method == "GET" or method == "HEAD"
        allow += " GET HEAD"
    if is_whole(part):
      if end == path.len():
        return 2 if method == "GET" or method == "HEAD"
        allow += " GET HEAD"
```

`app` then has a `match` with this number, takes `id` out of the path and runs what stands behind `->`.

* The macro sorts the routes first (`before`), so the more specific one is asked first. `clash` finds two of which neither is more specific. That is an error while compiling.
* A route that does not fit just goes on to the next `if`. If nothing is left, `no_route` makes a 404, or a 405 with the methods in `allow`.

### `command`: a table and a loop

`command` makes a struct with a field for each `arg` and `flag`. But its `parse` is short, because the work is in ordinary functions:

1. The macro writes a list of `Spec`, one for each line: names, kind of value, help.
2. `scan` goes through the arguments with this table and gives a list of `Given`: which line of the table, which value.
3. `read_given`, which the macro writes, has one arm for each line and puts the value into its field.

`help` makes the help text from the same table, so it cannot forget a flag.

## Modules without macros

Most of these are easy to read from top to bottom. Only what may surprise you is here.

| Module | What is unusual |
| --- | --- |
| `bytes` | Looks at 16 bytes at once with `Simd`. The last bytes of a text are looked at twice, so that no slow loop is needed for them |
| `random` | `Rng` is a plain struct with one number. The same start gives the same numbers, so tests can repeat them |
| `path` | Only works with text, until `walk`. From there on the functions take `fs` |
| `csv` | `read_row` reads one row, for a whole text and for a `Source` |
| `mem` | `Pool` gives a `Key` with a place and a version. If a place is used again, its version is one higher, so old keys find nothing |
| `encoding` | No table and no `if` about the data. The time it takes must not tell anything about a key |
| `time` | Three ideas: a `Moment` is a number, a `DateTime` is what a clock shows, a `Zone` turns one into the other. `day_number` counts years from March, so 29 February is the last day of a year |
| `sched` | A scheduler written in Water. `work` is the whole loop, and `__pool_...` are its C functions |

### `std.http`

* **A request is not copied.** Its texts point into the memory that was read, see `read_request`. This memory goes when the answer is made. What a handler keeps is a copy, as always.
* **`serve`** starts one task for all new connections (`accept_all`), and each connection has one of its own (`answer_all`).
* **`answer_all` can end and start again.** If no further request is there yet, it returns `true`, and the runtime gives the memory of its stack back. When something comes, it runs again from its first line. That is why it keeps nothing in variables from one request to the next.
* **`guarded`** calls the handler in a `catch`. So a crash ends one request, with status 500.
* The `state` of a `Line`, which stands for a connection, is `BUSY`, `WAITS` or `GONE`. Only who changes it from `WAITS` may close the connection or go on with it.

### `std.gzip`

* **It can stop anywhere.** Data may come in parts that end in the middle of a number. So `Unpacker` keeps everything in its fields: `state` says which part of the format it is in, and `bits` has what is not used up yet.
* **`step`** returns with a reason, `Why`: it needs more data, or its room is full, or it is done.
* **There is a slow way and a quick one.** `quick` runs while there are at least 16 bytes of data left and enough room. Then it needs fewer checks. `codes` does the rest and is easier to read.
* **`Packer`** has two ways to look for repetitions: `find_fast` for the quickest level, and `find` for the others. Both make the same list of `tokens`, and `block` writes it in the shortest of the forms that gzip has.

### `std.crypto`

* Names such as `K256`, `rounds` and `SIGMA` come from the standards. The comment above each function says which one, so read them side by side.
* `block256` asks the processor for its instructions for SHA-256. If it has none, `plain256` does the same in Water. Both must give the same result.
* `same` compares all bytes, also after a difference. Never replace it by `==`.
* `hash_password` takes long on purpose, and 19 MiB of memory.

## Proofs

`@proof` shows that something holds for all inputs. [Proofs](../library.md#proofs-stdproof) says how to use it. Inside it is a second way to run Water code: with names instead of values.

```water
fn larger(a: Int, b: Int) -> Int:
  if a > b:
    return a
  b

@proof(larger)
fn larger_is_right(a: Int, b: Int):
  let m = larger(a, b)
  assert m >= a
```

```mermaid
flowchart TD
  code["the function<br/>and all that it calls"] --> run["Prover runs it once,<br/>with names for values"]
  run --> text["a text with facts<br/>and questions"]
  text --> z3["Z3, a program<br/>that solves formulas"]
  z3 -->|"no input<br/>breaks it"| ok["the proof holds"]
  z3 -->|"an input<br/>breaks it"| bad["an error<br/>with these values"]
```

This is what the macro asks Z3 here, without the definitions that are always the same:

```
(declare-const x1 Int)
(assert (and (<= (- 9223372036854775808) x1) (<= x1 9223372036854775807)))
(declare-const x2 Int)
(assert (and (<= (- 9223372036854775808) x2) (<= x2 9223372036854775807)))
(define-fun t3 () Bool (> x1 x2))
(define-fun t4 () Bool (not t3))
(define-fun t5 () Int (ite t3 x1 x2))
(set-option :timeout 1000)(push)(assert (not (>= t5 x1)))(echo "#")(check-sat)(pop)
```

In words: `a` is `x1`, any number that fits into an `Int`, and `b` is `x2`. `t5` is the result of `larger`: `x1` if `x1 > x2`, otherwise `x2`. The last line turns the question around: is there an input for which `t5 >= x1` is **not** true? Z3 says no (`unsat`), and that is the proof.

With `a < b` in the code there is such an input:

```
wrong.water:11:10: error[E094]: this is not always true, for example with a = 0, b = -1, m = -1
```

### How the prover works

Most of `proof.water` is the struct `Prover`. It reads the code again, because a macro gets a tree without meaning. So there is a function for each part of the language, as in the compiler: `statement`, `expr`, `branches`, `loop`, `call`.

| In the code | In the prover |
| --- | --- |
| a variable | a `Var` with a term, such as `t5` |
| where the program is now | `live`, the condition for getting here |
| `if` | both ways run, one after the other. `meet` joins them, and each variable that differs becomes an `ite` |
| a call | `call` runs the body of the function, every time again |
| `assert`, an index, `a + b` | `check` adds a question to `asks`. From then on it counts as a fact |
| `assume` | `fact`: only inputs for which this is true are left |
| a loop | `steps`, see below |
| a type | `well`, which says what is true for each value, such as the limits of an `Int` |

**A loop runs only once.** Nobody knows how many steps it takes. So `steps` does this:

1. It asks whether each `invariant` is true before the loop.
2. It forgets all variables that the loop changes. They get new names, about which only the `invariant` lines are known.
3. It runs the body once and asks whether the `invariant` lines are still true.
4. After the loop, it knows these lines, and that the condition is false.

That is why a loop needs an `invariant`. Without one, nothing is known about its variables afterwards. Only a `for` over a few numbers that stand in the source, at most 33, runs step by step.

### Asking, and not asking again

* **`solve`** asks all questions in one run, with a second for each. Only one with another answer is asked again, alone and with more time.
* **For a nice example,** `ask_one` first looks only at small values (`small`). Only if there is none, all values count. So you get `a = 0` and not a number with 19 digits.
* **The compiler keeps a proof that held.** `run_proof` and `keep_proof` in `compiler/driver.water` do that. The file is in the cache, its name starts with `proof-`, and it has a checksum for each function that the macro asked about with `Ast.resolve`. If none of them changed, Z3 does not run.

`assume` and `invariant` are macros, too. They become `__assume(...)` and `__invariant(...)`. In a test the compiler makes a check of them, and in a program nothing.

## What tests use

* **Fakes:** `test.fs`, `test.net`, `test.clock` and so on. Each is a struct with an `impl`, such as `impl Fs for MemFs`, and its state is mostly in a `Shared`, so a copy is the same files or the same clock. The compiler makes the ones that a test needs with `new_fs`, `new_net` and so on.
* **`orders`** runs a block many times. `Order` is a scheduler for `std.sched` that chooses the next task at random, from a number that it prints when the test fails. `stuck` is a task of its own that notices when all others wait.
* **`mock`** makes a handler for a capability. Each line becomes an `if` that compares the arguments, and `Mock` counts how often it was used. `source` makes text out of code, for the messages.

## When you change the library

* Run `target/bootstrap/water run compiler/embed.water`, and then build the compiler. Before that, your change is not in it.
* Each module has its tests in `tests/run`, such as `json_structs.water` with what has to come out in `json_structs.out`. Run them with `tests/all.water programs`. The proofs have their own part, `proofs`, which needs `z3`.
* **A change in the prelude reaches every program.** Run all tests.
* **A new module** is only a new file in `std/`. It also needs a section in [Library](../library.md) and a test.
* **After a change of a macro,** look at what it writes, not only at the macro. `water fmt` and the compiler say nothing about code that is right but twice as long.
* **Anything about secrets** in `crypto` and `encoding`: no `if`, no index and no early `return` that depends on them.

## Where to start reading

| If you see | Open | At |
| --- | --- | --- |
| a wrong method of `Str`, a list or `Map` | `prelude` | `str_...`, `list_...`, `struct Map` |
| a limit that allows too much or too little | `prelude`, `compiler/rules` | `limit_enter`, `limit_address`, `rule_fits` |
| a wrong text from `@json` | `json` | `Writer.value` |
| an error of `@json` while reading | `json` | `Reader.next`, `read_code` |
| text in a page that is not escaped as it should be | `html` | `Page.hole`, `value_kind`, `Sink` |
| the wrong route | `web` | `before`, `checks`, `methods` |
| a flag that is read wrong | `cli` | `scan`, and `Made` for what the macro writes |
| a connection that hangs or closes too early | `http` | `answer_all`, `accept_all` |
| a request that is refused | `http` | `read_request`, `parse_head`, `body_length` |
| damaged packed data | `gzip` | `Unpacker.part`, `Packer.block` |
| a wrong time or date | `time` | `Zone.period`, `day_number`, `write`, `scan` |
| "a proof cannot use ..." | `proof` | `no`, and who calls it |
| a proof that should hold and does not | `proof` | `check`, `steps`, `well` |
| a test that fails only in some order | `test`, `sched` | `orders`, `any_of`, `work` |
