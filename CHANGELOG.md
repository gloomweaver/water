# Changes

Versions are `0.MINOR.PATCH`. A new minor version may break programs, and its entry says how. A new patch version
breaks none.

## Unreleased

* **`water: "0.7.1"` in `project:` of `project.water`** says which Water the project is written for: this version or a later one with the same minor version. Any other stops with an error that names both, and
  points to `water migrate` if yours is newer. The line is optional, and `water init` writes it. Water 0.7.1 and older ones do not know it. See [docs/permissions.md](docs/permissions.md#projectwater).
* `water fmt` leaves a call alone whose function has a `then` or `else` without an `if`. Before, formatting such a mistake a second time changed it again.

## 0.7.1

* `fs.read_at(file, text!, at, max)` reads from any position of an open file into a text that is there already, without new memory, so several tasks can share one file.
  See [docs/library.md](docs/library.md).
* `wgrep` finds letters such as `\p{Greek}` several times as fast in files that have few of them.
* `wgrep --split-files` takes a few megabytes of memory, and no longer more than the size of the file. It also no longer stops when a file becomes shorter while it is searched.
* **Lookups in `Simd`:** `table.at(indexes)` on a `Simd<U8, 16>` picks 16 bytes by their place at once, and `v >> 4` shifts all lanes of integers. See
  [docs/details.md](docs/details.md#rules-the-syntax-specification-does-not-cover).
* **Colors in VS Code:** the name of a call without parentheses looks like that of other calls: `spawn` in `scope.spawn load(url)` and in `scope.spawn:` with a block.
* `std.regex` looks for lists of words such as `foo|bar|baz` in one pass, 16 bytes at once and in either case, so searches where they are rare take a fraction of the time. `wgrep` does the same.
* **Commands say what they did:** `water build` ends with a line such as `built ./app  82 KiB, release (LLVM), 0.7 s`, and `check`, `lint` and `fmt` have one too. Before something that can take long, such
  as compiling a C library for the first time, they say what it is. This shows only in a terminal. See [docs/details.md](docs/details.md#releases).
* **`water fetch https://github.com/madler/zlib`** adds a C library to `project.water`: its newest release, with the C files that belong to it. A version can follow the address, and the address can be that of a
  `.tar.gz` or `.zip`. `water fetch raylib`, `pcre2` and `sqlite` also work by name, with the settings that they need. Wrong arguments get an error that says what is wrong. See [docs/c.md](docs/c.md#libraries-of-a-project).
* **C libraries that differ between systems:** an entry in `c_libs:` can have blocks such as `macos:` and `linux:`. `needs: ["X11"]` names libraries of the system, `frameworks: ["Cocoa"]` those of
  macOS, and `sources` takes Objective-C there. See [docs/c.md](docs/c.md#lines-for-one-system).
* **C libraries that are already compiled:** `link: ["lib/libraylib.a"]` takes a static library from an archive, which can be another one for each system. `water fetch` with the address of such an archive
  writes the entry. See [docs/c.md](docs/c.md#libraries-that-are-already-compiled).

**Fixed:**

* Where an editor cannot read a C header or import a module, the only error is at the import, and it says what to do. Before, each use of a type such as `rl.Color` was an error too,
  and one in the `c_libs:` of `project.water`, such as a library that is not downloaded, showed nowhere in the file.
* `water fmt` wrote a name in `bins:` such as `my-tool:` as `my - tool:`, which is an error in `project.water`.
* `water run` takes `--release`. Before, that option and everything behind it went to the program, so `water run --bin app --release --no-lockdown` ran with the lockdown.

## 0.7.0

Some code for 0.6.0 has to change. `water migrate 0.6` shows it, and `water migrate 0.6 --write` rewrites a project. Everybody who runs a server should update, because of `web.failed`,
see the fixes at the end.

**Breaks code, or changes what it does:**

* **`!` in place of `&` for what a call changes:** `grow(&name)` is `grow(name!)` now, and so are `fill(user.tags!, 3)`, `grow(x: xs[0]!)`, `bump(_!)` and the arguments of C functions, as in
  `c.strtol("42", end!, 10)`. So `!` means "this changes" everywhere, as in `xs.push!(4)`, which stays. `&` is only the operator for bits. The old form is an error (`G014`) that shows the new one, editors
  can repair it, and `water migrate 0.6` rewrites a whole project. See [docs/syntax.md](docs/syntax.md#25-expressions).
* **Times have a type:** `10.s`, `clock.now()`, timeouts and the times of files are a `Duration` and no `Int` any more, so `clock.sleep(64.kb)` and `clock.sleep(5)` do not compile. `n * 1.ms` makes a time
  of a number, and `t / 1.ms` a number of a time. There are new units: `1.ns`, `5.m` and `2.h`. A time prints as `1m 30s`, `"1m 30s".parse_duration()` reads that, and `std.cli`, `std.log` and `@json`
  take times too. Sizes such as `16.mb` stay an `Int`. `max_age` of `http.Cookie` was in seconds and is a `Duration` too. `water migrate 0.6` changes old code.
  See [docs/syntax.md](docs/syntax.md#times-duration).
* **Servers without `match`:** `handle` of `http.App` can return an `http.HttpErr`, and the server answers with its status, headers and message. So `fn handle(req):` with `app(req)` is a whole handler. One
  that only returns a `Response` stays as it is. Code that calls `app.handle(req)` itself has to look at the error. See [docs/library.md](docs/library.md#web-backends-stdweb).
* **Time limit for tests:** A test that takes longer than 10 seconds is stopped and has failed, also in an endless loop, in a task that hangs or in C code. The report has the place and the
  made-up values, and the other tests go on. `timeout: 60.s` below `tests:` in `project.water` or `water test --timeout=60` gives them more, and `@timeout(60.s)` one of them. See [docs/tests.md](docs/tests.md#time-limit).
* `a.b! (x) => x` passed for `a.b (x) => x`, and the `!` was ignored. It is an error (`G007`), as it was without the parentheses.
* A proof took an `invariant` behind other lines of its loop as if it stood first. It is an error now.

### The language

* **Functions without parentheses:** A short function that is the last argument needs none, in pipes and in every other call: `data |> .map x => x + 1 |> .filter x => x > 2`,
  `users.map user => user.name` and `xs.fold(0) (sum, x) => sum + x`. It ends at the next `|>`, or with the line. `water fmt` writes this form, or keeps the parentheses with `calls: "full"` in
  `project.water`. See [docs/syntax.md](docs/syntax.md#calls-without-parentheses).
* **Open arguments:** `add(1, _)` is a function that waits for the other argument: `let add_one = add(1, _)`, `xs.map(add(1, _))`, `text.replace(_, "-")`. The other arguments run once, when the function is
  made. See [docs/syntax.md](docs/syntax.md#open-arguments).
* **Types of your own from others:** `type UserId = new Int` makes a type that is no `Int`. `UserId(7)` makes a value, `id.value` is what is inside, and `load(7)` and `load(OrderId(7))` are errors. Comparing,
  printing and keys of a `Map` work as before, and with a number inside also `+`, `-` and a plain factor. It works for any type, as in `new Int | Str`, and costs nothing when the program runs. `type A = Int`
  stays another name for `Int`. See [docs/syntax.md](docs/syntax.md#types-of-your-own-from-others).
* Units work in patterns: `10.s ->` and `16.mb ->` were syntax errors.
* **Fewer copies:** A value also moves in place of being copied if its variable gets a new value before anybody reads it again, if only a `return` stands behind it, if it is the last value of a
  branch, if other fields of the same struct are still needed, and out of a list that only a `for` still needs. `rest = rest[5..]` of a text only moves its start, so eating a text of 3 MB byte by byte
  takes milliseconds in place of minutes.
* `std.regex` looks for words of other letters than English by the bytes that are rare in such a text, so `Шерлок Холмс` in a Russian text is found many times as fast. The same goes for either case, as in
  `(?i)жук`.
* A function of a handler or an `impl` can return a part of what its capability says, such as `-> Int` for `-> Int?`. See [docs/syntax.md](docs/syntax.md#lexical-handlers-with).
* `with out = fs.limit(read: "data/**")` works without the type, as the documentation says. The same goes for the limits of all other capabilities. `with out: Fs = ...` still works.
* **Words of a macro:** `@keywords("GET", "POST")` before a `macro` names what can start a line in the blocks of its calls. Editors suggest these words, color them as keywords and show
  the comment next to each. `routes` and `command` have it. See [docs/syntax.md](docs/syntax.md#attributes).
* The template of a macro can hold a call with a block, such as `scope.spawn:`, and a `catch:` with an `else`. Both were errors where the macro was used.

### Capabilities

* **Capabilities through the scope:** A function that only calls others lists no capabilities for them. `fn handle(n: Note):` can call `save(n)`, which has `fs: cap Fs`, and `fs` comes from whoever
  called `handle`. `main` lists everything, and `with fs:` or `with fs, net` in it opens what goes further than to functions that `main` calls itself. If nobody has the capability, the error shows
  every call on the way to its use. Editors show what a function needs at the end of its signature, and `water check --needs` prints it. Code that passes capabilities on by hand stays valid, and
  `water migrate scope` rewrites it. See [docs/permissions.md](docs/permissions.md#from-the-scope).
* **What a library needs is worked out from its code,** as narrow as that is: `Net.limit(connect: "api.stripe.com:443")` where `Net` stood before. Its functions get no more than that. `caps` in
  `project.water` can be as narrow, and stays the limit. Water writes the needs of each function to `project.needs.water`, which belongs into git, and says so if an update needs more.
  See [docs/permissions.md](docs/permissions.md#projectwater).
* `water lint` and editors warn (`W005`) if `main` takes all of `Net`, `Fs` or `Proc` and the program can only use a certain part.
* They also warn about a `with` in `main` that stays open for lines that do not need it, or that nothing needs (`W008`), that opens more than the calls below can use (`W005`), and that lists names which a bundle could
  have one name for (`W009`). See [docs/permissions.md](docs/permissions.md#from-the-scope).

### Tests and proofs

* **Fakes without a word:** A test whose code needs `Fs`, `Net`, `Clock`, `Rand`, `Env`, `Stdio` or `Log` gets one that only exists in memory, new for each test and each input. Calls name none,
  `test.fs` and `test.clock` look into them, and a test that fails says which functions got fakes and what they printed. The real ones still need a parameter and `--live`. Before, such a
  call was the error `E108`. See [docs/tests.md](docs/tests.md#without-the-system).
* **`water test --changed`** runs only the tests that the last changes reach, and those that did not pass the last time. The compiler knows from the program what each test uses, so you list
  nothing. A comment above a function does not count. See [docs/tests.md](docs/tests.md#after-a-change).
* `_ -> other` as the last line of a `mock` gives all calls that no line fits to another stand-in: `_ -> test.fs`, or `_ -> mail` for the mock from before. See
  [docs/tests.md](docs/tests.md#only-some-calls).
* `reset(mail)` forgets the calls of a mock, so its lines count from 0 again. See [docs/tests.md](docs/tests.md#mocks).
* `FakeStdio.input(text)` and `FakeEnv.set_args(args)` change what the program reads next.
* **Proofs while you edit:** The language server runs proofs in the background, a moment after a change and only those that it reaches. An editor shows above each whether it
  holds, and the values for which it is wrong as an error. Errors and completion no longer wait for Z3. See [docs/library.md](docs/library.md#proofs-in-an-editor).
* **Texts in proofs:** A proof can use `Str` and `Char`, with `+`, `"{x}"`, indexes, `find`, `split`, `trim`, `parse_int` and others. If it is wrong, the error shows the text for
  which it is, and `water test` runs with that text. See [docs/library.md](docs/library.md#proofs-stdproof).
* A test that Z3 has proven leaves out each `invariant` that can take long, such as one with `all`.
* A proof about a function in a struct, as `@proof(Range.size)`, is remembered as others are. Before, it ran again each time.

### Tools

* **Copies that you can see:** Editors show `copy` behind each value that Water copies although nobody wrote `.copy()`, and say why when you point at it. `water lint` and editors warn (`W006`) if
  each round of a loop copies the same list, and `.copy()` says that it is meant. `water run --profile` lists the lines that copied the most bytes. `hints.copies` turns the hint off.
  See [docs/details.md](docs/details.md#copies).
* `water lint` and editors warn (`W007`) about an `inout` parameter that never changes.
* `max_line: 100` of `fmt:` in `project.water` lets `water fmt` break longer lines, around the arguments of a call, parameters and items of a list, and before each `|>`. Without it, all lines
  stay as they are. See [docs/details.md](docs/details.md#how-water-fmt-formats).
* `align: ["->"]` of `fmt:` in `project.water` also lines up the arrows in blocks of macros, such as `routes`, and not only those of a `match`. What `@fmt` says before a macro still counts first.
  See [docs/details.md](docs/details.md#how-water-fmt-formats).
* **What a call takes, in every editor:** the parameters show for everything that can be called: the fields of a new struct or error, functions in variables, all that the language
  brings, and `limit` with what this capability can limit, as in `fs.limit(read: "notes/**", write: "notes/**")`, also in a type. It works while brackets have no end yet.
  Completion has the names of arguments, `true` and `false`, the members of an `enum`, capabilities behind `cap`, and units such as `10.ms`. Every one of them says what it does.
* **Macros in editors:** `note.to_json()` and all else that a macro makes shows in completion, with its parameters and "Made by `@json`", and "go to definition" leads to the `@json`.
  Inside of a macro such as `routes`, completion has your own names first, and none that only the code of the macro uses.
* Editors know the types in tests of a file that uses generic code. Before, hover and completion found nothing there.
* Completion of an imported module said "SPDX-License-Identifier" in place of what the module is for.
* The errors for `a && b` and `a || b` say to write `and` and `or`.
* The error for a `limit` without a rule shows a whole one, such as `clock.limit(monotonic_only: true)`. A capability in a calculation says so.
* `--help` of a `command` shows the default of a time as `5s`.

### Fixes

* `web.failed(e)` showed visitors the message of an error that came from `http.get`, `post` or `send`, which can have the whole address of another server in it, and gave it the status 400. The answer
  is now the status 502 and `Bad Gateway`. The program still gets the message. This was so in 0.6.0 and before.
* `(?i)` and `ignore_case` in `std.regex` missed the other case of a letter if both are next to each other in Unicode: `(?i)š` did not find `Š`, and so with `ž`, `œ`, `ğ` and
  the Ukrainian `ґ`.
* If the time of the solver ended between two questions, a proof failed with "the solver does not understand this: unsat", or assumptions that contradict each other passed.
* A test that failed with random values could say "with values from the proof".

## 0.6.0

Programs for 0.5.0 compile as before. `water migrate 0.5` lists the places to look at.

**Can change what programs do:**

* `assume` of `std.proof` did nothing outside of proofs. When tests run, it now leaves out the inputs that do not fit. A test fails if fewer than 20 inputs are left.
* `invariant` of `std.proof` is checked when tests run, so a test can fail because of a wrong one. Before, only a proof looked at it.
* A function of your own hides a macro with the same name from a module that the file imports. It was the other way round.
* `water fmt` writes handlers and calls in their short form, so it changes such code once. `handlers: "full"` and `calls: "full"` in `project.water` keep the full one.

### The language

* **Results of tasks:** `let a = scope.spawn load(url)` gives a `Task` with the result, and `a.join()` waits for it. A task that nobody asks for its result costs nothing extra.
  See [docs/syntax.md](docs/syntax.md#results-of-tasks).
* **`at_once`:** `Scope.default(at_once: 4)` and `Scope.threads(at_once: 4)` run at most 4 tasks of the scope at the same time. The others wait for a place, and `spawn` does not.
* **Calls without parentheses:** A function that takes another function last can be called as `f g(x)`, which means `f(() => g(x))`, or with a block: `scope.spawn:`,
  `timed("load"):`. It reaches as far as `catch` does. This works for all functions, so `scope.on_exit file.close()` is possible, too. `name:` without a macro of this name is a call now, and an
  unknown name is the error `E101` instead of `E091`. See [docs/syntax.md](docs/syntax.md#calls-without-parentheses).
* `x |> f(a)` is another way to write `f(x, a)`, so calls can stand in the order in which they run: `req.body |> notes.add |> .to_json() |> web.json`. `_` puts the value in another
  place, as in `x |> f(a, _)`, and a method has a dot in front. It costs nothing. See [docs/syntax.md](docs/syntax.md#pipes).
* `0 <= x < n` works, with any number of comparisons in one direction. Each part runs once, and the first comparison that is false ends it. See
  [docs/syntax.md](docs/syntax.md#25-expressions).
* `all x in xs: x > 0` and `any i in 0..n, j in i..n: f(i, j)` ask about all items of a list or numbers of a range. They stop at the first answer, and proofs understand them.
  `all` and `any` stay ordinary names everywhere else. See [docs/syntax.md](docs/syntax.md#all-and-any).
* A function of a `with` handler can leave out its types, which are then those of the capability: `with site = http.App:` and `fn handle(req):`. It writes all of them
  or none, and has to write them if a parameter is `inout` or a capability. Editors show the types as hints. See [docs/syntax.md](docs/syntax.md#lexical-handlers-with).
* A macro with a `Typed` parameter can take any number of arguments before it, as in `macro proof(..about, f: Typed)`, and `Ast.resolve` finds functions in structs.

### Tests and proofs

* `mock mail = Mail:` in a test makes a stand-in for any capability from lines such as `send("Ada", _) once -> true`. A call that is missing or that no line fits makes the test
  fail. `calls(mail)` lists the calls, and `next_call(mail)` waits for one. See [docs/tests.md](docs/tests.md#mocks).
* `orders 100:` runs a block of a test in 100 orders of its tasks. A failure names the order and shows which task ran when, and a test whose tasks all wait for each other fails.
  See [docs/tests.md](docs/tests.md#tasks).
* In tasks with a scheduler of their own, as in `orders`, `FakeClock.sleep` waits for the other tasks, so that tasks can sleep at the same time.
* In a test, a handler can leave out functions of any capability, and not only of the system's.
* `?` works in a task that a test starts directly. An error makes the test fail.
* `@proof` can stand in front of a test with parameters. With Z3, `water test` shows that the test holds for all values, or runs it with the values for which it does not.
  Without Z3, it runs with random ones as before and says that it is not proven. `--require-proofs` makes that a failure. See
  [docs/library.md](docs/library.md#a-test-that-is-also-a-proof).
* `@proof(search)` says which function a proof is about. It has to exist, and the proof has to call it. Editors show the proof above the function, and lead there and back.
* `invariant:` and `assume:` of `std.proof` take a block with one condition in each line, and an error names the line that is wrong. `invariant(x)` still works.
* `water test` checks each `invariant` of `std.proof` while the loop runs, and a wrong one makes the test fail with its line and values. Programs still leave them out. See
  [docs/library.md](docs/library.md#proofs-stdproof).
* `assume` of `std.proof` works in tests: inputs that do not fit are left out, and others are tried. Before, it did nothing there. See
  [docs/tests.md](docs/tests.md#which-values).
* Errors about an `invariant` name it: "the invariant `low <= high` is not always true when the loop starts".
* A proof can use methods of structs with type parameters, such as `Pool<Int>`, and `Int(x)` of a `Bool`.

### Tools

* `water i` starts a session: type code and see what it gives. Definitions and variables stay, and a mistake ends nothing. `water i main.water` runs a file without making a program. The code gets only the
  terminal, the clock, random numbers and its arguments, and `--allow Net`, `--allow 'Fs.limit(read: "data/**")'` or `--allow-all` gives it more. See [docs/details.md](docs/details.md#a-session).
* `--no-handrails` lets every function use `io`, `fs`, `net` and the other capabilities without taking them as parameters, and turns the lockdown off. In VS Code, "Water: Switch Handrails Off" does it for a folder.
  See [docs/permissions.md](docs/permissions.md#--no-handrails-without-declaring-anything).
* `fmt:` in `project.water` says how `water fmt` and editors format a project: `indent`, `blank_lines`, and `align` for the arrows of a `match` and for comments behind code.
  `handlers` and `calls` choose between the short and the full form of code that has two: `fn handle(req):` or with its types, and `scope.spawn load(url)` or
  `scope.spawn(() => load(url))`. Both are `"short"` without a setting, so `water fmt` changes such code once. See [docs/details.md](docs/details.md#how-water-fmt-formats).
* `water migrate 0.5` lists the places in the code of a project where this version does something else, and `water migrate 0.4 --write` also changes what 0.5 changed.
  See [docs/details.md](docs/details.md#code-of-an-older-version).
* Editors help with C headers as with Water code. After `#import "stdlib.h" as c`, `c.` lists the functions, constants, structs and types of the header, with their types
  in Water. Hover shows the declaration in C and the comment above it, "go to definition" opens the header, and a call shows its parameters. In a folder that you do not trust,
  no header is read.
* The name of a header without `as`, such as `math` after `#import "math.h"`, is known to editors, and `water lint` reports it if nothing uses it.
* Completion after a scope offers `on_exit` and `cancel`.
* `import std.` lists all modules of the library in an editor, and not only eight of them.

### Faster

* `build --release` links large programs with ThinLTO of LLVM if clang and the linker can do that together. Some were slower in 0.5.0, because it compiles them in parts: code
  that calls a function of another part in a loop is up to a third faster now. A build without ThinLTO says why, and what helps. See [docs/details.md](docs/details.md).
* A program with constants that need code to run (`const TABLE = build(256)`) compiles faster, most of all after a change. The compiler made a second program of the whole
  source to compute them, and now takes only what they need.

### Fixed

* The language server crashed when `project.water` was open in an editor, but not on disk, for example after it was deleted.
* `water fmt` rejected a file with `F001` if a raw text had a hole with only a number and a comma, as in `re"a{2, }"`.
* If a function that a proof calls had an `assume` that no input fits, every proof counted as proven. It is an error now, so run such proofs again.

## 0.5.0

**This version stops programs that worked before.** Most need a few changes, and each error shows what to write:

| Before | Now |
| --- | --- |
| `with fake: Fs:` | `with fake = Fs:` |
| `const TABLE = comptime(build(256))` | `const TABLE = build(256)` |
| `arena a:` with a block | `with a = Arena.new()` |
| `io.join(dir, name)` with `import std.io` | `path.join(dir, name)` with `import std.path` |

**Can stop existing programs from compiling:**

* `with fake: Fs:` is an error. The new form is `with fake = Fs:`, and a capability that exists already needs no type: `with scope = Scope.default()`.
* `comptime` is gone. `const TABLE = build(256)` computes the value while the program is compiled, without another word, and an error shows what to write in place of the
  old form. `fields_of<T>()` works in every function, and code for `eval` can have such constants. See [docs/syntax.md](docs/syntax.md#constants).
* `arena a:` with a block is gone. `with a = Arena.new()` makes an arena that lasts until the end of the block around it, and `in: a` works as before. An error shows what to
  write, and `arena` is an ordinary name now. See [docs/library.md](docs/library.md#arenas).
* `catch` is a reserved word, so nothing can have this name any more.
* `NetError` has a new member, `Untrusted`. A `match` that names every member needs it too.
* `ProcError` has a new member, `Failed`, for `proc.output`. A `match` that names every member needs it too.
* An expression can have at most 500 operators. More than about 900 crashed the compiler.
* `cli.UsageErr` has more fields, such as `kind` and `flag`. `str(e)` shows them, and `e.msg` is still the message alone.
* `std.io` has no `join`, `name`, `parent` and `extension` any more. They are in `std.path`, where `extension` is `ext`. `path.parent("a")` is `.`, and not an empty text.

**Can change what programs do:**

* A constant whose value a function computes is computed once, while the program is compiled. Before, the function ran at each use of the constant.
* Everything runs from left to right. In `a[f()] = g()`, `a[f()] += g()`, `a[f()].push!(g())`, `append!` and `swap!`, `g` ran before `f`, in `text()[f()..g()]` the
  ends ran before `text`, and arguments with labels ran in the order of the parameters. See [docs/syntax.md](docs/syntax.md).
* A task has 1 MiB of stack, and may go on in another thread after it waited. C code that keeps something for each thread needs `Scope.threads()`.
* `http.serve` keeps connections open, and a crash in a handler no longer ends the server. `SIGTERM` and Ctrl+C let its answers finish first.
* In raw text, `{2,3}` and `{2,}` stand for themselves. They were holes.

### The language

* **`with fs = Fs:`** is the new form of `with fs: Fs:`, with the functions of a stand-in below it. The old one is an error that shows the new one. A capability that exists already
  needs no type any more: `with scope = Scope.default()`, `with api = net.limit(connect: "example.com:443")`.
* `enum When:` with `Auto`, `Never` and `Always` on lines of their own is a type for one of a few names. `match` has to cover all of them, and plain numbers do
  not fit in. See [docs/syntax.md](docs/syntax.md#enums). With `@json` before it, a value is its name as text in JSON.
* A macro whose last parameter is `f: Typed` runs after the item below it has been checked. `node.type()` gives the type of any value in it, as code. See
  [docs/syntax.md](docs/syntax.md#macros-that-know-types).
* `Ast.resolve(name)` gives a macro with `Typed` the function, struct or constant that a name stands for.
* `@fmt(with: tidy)` before a macro names a function that formats the blocks of its calls, for example SQL. It can only move things: if it changes more, crashes or
  takes too long, the block stays as it is and `water fmt` says why. See [docs/syntax.md](docs/syntax.md#attributes).
* `s[a..]` is the part of a text or a list from `a` to the end.
* `[a, ..xs, b]` is a list with all items of `xs` between two others. See [docs/syntax.md](docs/syntax.md#25-expressions).
* `catch run(job) else(crash):`, or `catch:` with a block, keeps a crash inside, such as an index out of range. Tasks in it end, cleanups run, and its memory is given back.
  `catch` is a reserved word now. See [docs/syntax.md](docs/syntax.md#crashes-and-catch).
* `catch.limit(max_bytes: 16.mb) f(x) else(crash):`, or with a block, crashes when the code inside has more than that in memory at the same time. `http.Limits(memory: 16.mb)` does the same for
  each request of a server, and answers with the status 500. See [docs/syntax.md](docs/syntax.md#crashes-and-catch).
* `xs.last()` is the last item of a list, or `None`.
* `x.copy()` is the same value with memory of its own, for example to take it out of an arena. The error for a value that would leave its arena says so, and names the arena.
* `a.blocks()` and `a.bytes()` say how much an arena has given out, for tests.
* `xs.append!(ys)` adds all items of another list. Numbers go in as one copy of memory, which is several times faster than a loop.
* `[x].repeat(n)` is a list with `n` times the same item, and works with longer lists too.
* The last part of a call can give a variable away that the parts before it have read, as in `parts[x.id % 2].put!(x)`. It was the error `E106`. See
  [docs/syntax.md](docs/syntax.md).
* In raw text, `{2,3}` and `{2,}` stand for themselves and need no doubled braces. An attribute can take raw text: `@name"..."`.
* In a hole of a raw text, such as `html!:`, an `if` with a block can have an `else`. A macro sees each `else` as a further group in the braces of the hole.

### Tasks

* Tasks are light. `Scope.default()` runs them on as many threads as there are cores, so starting one and switching between them takes well under a microsecond. Before,
  every task was a thread of the system. Programs stay as they are, with two differences: a task has 1 MiB of stack, and it may go on in another thread after it
  waited. `Scope.threads()` still gives each task a thread.
* `Mutex<T>` and `RwLock<T>` hold values that tasks share and change. The new `cap Sync` opens them for the time of a function: `sync.lock(m, f)`, `sync.read(m, f)`,
  `sync.write(m, f)` and `sync.set(m, value)`. A second lock inside of `f`, printing and sleeping do not compile. A crash in `lock` or `write` breaks the lock until `set`, and one in
  `read` does not. One long `read` does not hold up the others when a change waits. See [docs/syntax.md](docs/syntax.md#shared-values-cap-sync).
* `Arc<T>` has a value that many tasks can have without copying it: `Arc.new(value)`, `a.value` and `a.is_same(b)`. A change copies the value first if others have it, too, so a search can go on with
  the old one while the new one is in the lock already. See [docs/syntax.md](docs/syntax.md#snapshots-arct).
* `SIGTERM` and Ctrl+C end a program cleanly: `http.serve` finishes its answers and returns, all tasks end the next time they wait, and the cleanups of `scope.on_exit` run.
  `finish` in `http.Limits` says how long the answers may take. The exit code stays that of the signal. See
  [docs/syntax.md](docs/syntax.md#when-the-system-stops-the-program).
* `scope.cancel()` ends the tasks of a scope the next time they wait, with everything in them, and their cleanups run.
* `scope.on_exit(cleanup)` runs a function when the block of the scope ends, also after `return` and `?`: after all tasks, and the last one that was
  registered first. It gives a `Cleanup`, whose `cancel()` takes the function out again. A struct with a `Cleanup` cannot be used any more after
  a `sink` parameter took it, so nothing is closed twice.
* `std.sched`: `sched.scope(s, workers)` runs tasks in an order that your own code decides. See [docs/library.md](docs/library.md#schedulers-stdsched).
* `sched.Random.new(seed)` runs tasks in a random order that the same seed gives again, for tests that look for mistakes between tasks. See
  [docs/library.md](docs/library.md#finding-the-order-that-goes-wrong).
* A task whose time is up, or whose data came, gets its turn within a few milliseconds, also next to tasks that compute for a few milliseconds each.
* A task that waits at a channel keeps its place when it wakes up and somebody else was faster. It went to the end of the line before, so an unlucky one waited several rounds.
* Tasks that write to standard error at the same time no longer wait for each other. A line is one system call in place of two.

### The library

* `std.regex`: regular expressions. `re"\d{4}"` is checked while the program is compiled, `@re"..."` before a struct fills its fields from groups, and `regex.compile` is for
  patterns from outside, which cannot make a search take forever. See [docs/library.md](docs/library.md#regular-expressions-stdregex).
* `std.html`: `html!:` writes pages. Tags are checked while the program is compiled, values are escaped for the place where they stand, and what cannot be made
  safe there does not compile. `html.raw` is the way around that. See [docs/library.md](docs/library.md#pages-stdhtml).
* `std.web`: a `routes` block for web backends becomes an ordinary function, whose signature says what requests may touch. There are helpers for responses, JSON bodies,
  files from a folder and a log. See [docs/library.md](docs/library.md#web-backends-stdweb).
* `@json` before a struct adds `to_json()` and `from_json(text)`. A field can be a `Map<Str, T>`.
* HTTPS: `http.get("https://...")`, `post` and `send` check the server's certificate and name. `net.connect_tls` is an encrypted connection for other protocols.
  Both use the system's own TLS, so programs contain none: the Network framework on macOS, and OpenSSL 3 or 4 on Linux, which has to be installed there. See
  [docs/library.md](docs/library.md#https).
* `http.serve` answers a request whose handler crashes with the status 500 and goes on. Before, the whole server ended.
* `http.serve` keeps connections open for more requests, which makes small ones several times faster. Clients that wait for the end of the connection have to
  send `Connection: close`, or use the `Content-Length`.
* `std.http`: requests have `form` and `cookie`, and responses `with_status`, `with_header` and `with_cookie`. An `HttpErr` can carry headers.
* `std.http` sends `User-Agent: water`, unless the request has a header of that name.
* `std.log`: a log with levels and named values, for people or as JSON. It is a capability, and `test.FakeLog` keeps the entries for a test.
* `std.time`: moments, dates, spans, formats such as `[day].[month].[year]`, RFC 3339, the dates of HTTP, and time zones.
* `std.crypto` has SHA-256, SHA-512, HMAC, random bytes, hashes of passwords with Argon2id, and signed values, for cookies. SHA-256 uses the
  instructions that most ARM and newer x86-64 processors have for it.
* `std.encoding` has hex and base64, and `std.csv` reads and writes tables.
* `std.gzip` packs and unpacks gzip, zlib and deflate, whole texts and step by step. See [docs/library.md](docs/library.md#packed-data-stdgzip).
* `std.proof` shows that something is true for all inputs, with the solver Z3. `@proof` stands above a function that says what, `invariant` says what a loop
  keeps true, and a claim that is wrong comes with values that show it. See [docs/library.md](docs/library.md#proofs-stdproof).
* `proc.output(["git", "log"])?` gives what a program writes, and an error with its message if it fails. `Command(words: ..., dir: ..., env: [...])` starts one in
  another folder or with more in its environment, for `output` and for the new `proc.execute`. See [docs/library.md](docs/library.md#the-rest-of-the-system).
* A line of `command` in `std.cli` can say more: `"--name"` for other or several names of a flag, `no` for the opposite such as `--no-color`, and `by size` for a function of yours that reads the value.
  `on name:` runs code for a flag that is no field, `var` is a field that only this code changes, and `Bool?` tells a flag that was not given from one that is off. `cli.UsageErr` says what is wrong
  with which flag, for programs with messages of their own. `-p=80` works like `-p80`, and a flag can have a digit as its letter. The start of `std/cli.water` shows it all.
* `path.temp_dir("/tmp")` makes a folder that is removed at the end of the scope, and `path.remove_all` removes a folder with everything in it.

### C

* `c_libs:` in `project.water` names C libraries: downloaded with a checksum or commit, from a folder of the project, or installed. Water compiles their C files
  itself, in the sandbox of the operating system. `copies` gives a file the name that a build script would give it. `water fetch` downloads them,
  and is the only command that downloads anything. See [docs/c.md](docs/c.md#libraries-of-a-project).
* C functions that wait can be named below the import, as in `#import "sqlite3.h" as sql:` and `blocking: [sqlite3_step]`. Then another thread runs the other
  tasks meanwhile. See [docs/c.md](docs/c.md#c-functions-that-wait).
* `Ffi.Unsafe.limit(lib: "sqlite")` allows only the functions of one of the `c_libs`, in `caps`, in signatures and as `ffi.limit(...)`. `headers:` says which
  files belong to an installed library. See [docs/c.md](docs/c.md#only-one-library).
* `Ffi.Sandbox` runs C code in a process of its own, without files, network and the data of the program: `ffi.run(file, decode, memory: 64.mb, time: 1.s)`. If the C code
  crashes, that is an error and not the end of the program. See [docs/c.md](docs/c.md#c-code-in-a-sandbox).
* `ffi.view(text)` as an argument of a C function gives C the text itself and not a copy. See [docs/c.md](docs/c.md#text).

### Tools

* `water run --profile` runs a program at almost full speed and says which functions and lines take the most time, with a file for `go tool pprof` and
  speedscope. `water build --profile` makes a program that takes such notes itself. In VS Code, "Profile" above `fn main` shows the times behind the lines.
* `water lint` and the editor warn when a function takes a bundle of capabilities and uses only one of them, or takes a capability and uses nothing of it. The editor
  can narrow the signature and everything that has to change with it.
* `water lsp --no-macros` runs no macros and no C compiler. The VS Code extension uses it in folders that you do not trust, where it showed only
  colors before. Now errors, formatting and definitions work there as well, and a note says which macro did not run.
* `water fmt` formats raw text on a line that continues another one, also with blocks in its holes. It left such files alone.
* The names of programs in `bins:` can have a `-`.
* On macOS, a program that already runs inside the sandbox of something else prints a warning, because the system then does not hold it to its own capabilities. See
  [docs/permissions.md](docs/permissions.md#the-lockdown-of-the-finished-program).

### Speed, memory and size

* Programs are smaller, because the linker leaves out the parts of the runtime that they do not use: hello world with `--release` has 73 KiB in
  place of 155 on ARM Linux. With `--debug`, everything stays in.
* Small values come from a heap of Water's own in place of the system's `malloc`. Programs that make many of them are faster, most need less memory, and more of it goes back to
  the system after a peak. See [docs/details.md](docs/details.md#how-memory-works).
* `build --release` is several times faster for large programs, and faster still after a small change: it compiles a program in parts, and only those that changed. See
  [docs/details.md](docs/details.md).
* `push!` in a loop is up to six times as fast in release builds, because the list stays in registers.
* A small function that calls itself, such as a recursive `fib`, is up to 2.5 times as fast in release builds, and its calls can go deeper.
* Programs of `water run` and `build` are faster where they pass on texts and slices, because Cranelift keeps small values in registers.
* Fewer values are copied. A field that nobody uses again is moved, and so is what a `match`, an `else` or a `for` takes out of a value that nobody else has. `from_json` of
  a struct with texts no longer copies each of them.
* `xs[x.id % 2].push!(x)` and `m.set!(x.id, x)` move `x` if nothing uses it afterwards. They copied it, because the index or the key mentions it.
* `m.get(key)` of a map no longer copies the value, unless it is stored or the map changes while it is in use.
* `m.set!(key, (m.get(key) ?? 0) + 1)` looks the key up once, and `set!` copies the key only for a new entry. Counting texts takes less than half the time.
* `replace`, and `pop!()` on an `inout` parameter, take the same short time for a value of any size, unless an arena is open.
* Lists whose items are all known when the program is compiled, such as a `const` table, are a part of the program. Before, each use made such a list again.
* The branches of an `if` or a `match` share their room on the stack, because only one of them runs. A function with hundreds of branches needs no more than one with a few, so
  tasks take less memory, and a server with many `routes` makes a smaller program.
* `std.regex` and SHA-512 check once where they read several bytes next to each other, which makes them 10 to 20% faster in release builds.
* `std.json` and `from_json` read texts 16 bytes at a time.
* `text.replace` is more than twice as fast, `upper` and `lower` even more on long texts, and a `Map` grows faster.
* Each thread watches the connections of its own tasks, so a server with many open connections uses all cores and answers more requests.
* A connection of `http.serve` that waits for its next request needs no stack: 10,000 of them take about 20 MB in place of 140, and busy ones are answered faster. See
  [docs/details.md](docs/details.md#connections-that-wait).
* A connection that waits has no buffer any more, neither in `net.read` nor in `http.serve`, and the stacks of tasks that ended go back to the system as a whole. How
  much memory a task and a connection take is in [docs/syntax.md](docs/syntax.md#29-structured-concurrency-cap-scope-and-chant) and
  [docs/library.md](docs/library.md#web-backends-stdweb).
* `http.serve` reads a request without copying it: method, address, headers and body are parts of what was read, for as long as the handler runs.

### Fixed

* `assert -x < 0` and `assert [1, 2] == xs` were the error "no variable or function named `assert`".
* A condition with 200 parts such as `a == 1 and b == 2 and ...` took seconds to compile, because each part looked at all others again.
* `build`, `check` and `ir` take options after the file, too: `water build main.water --release`. They showed the usage.
* `"x".repeat(n)` copies memory in large pieces. It added one text after the other.
* A variable that only the condition of a `while` used was empty from the second round on, if the condition stored it in a struct or a list, as in
  `while more(Note(text: x)):`.
* A variable was empty in the branches of an `if` or `match` whose condition, value or guard has an `if` of its own that stores the variable, as in
  `match (if n > 1 then Note(text: a) else none):` with `a` in an arm.
* An index that changes a list could read freed memory, if a part of an expression came from the same list, as in `(if c then xs else ys)[grow(&xs)]`. So could a key, as in `m[ks[0]].xs[grow(&ks)]`.
* A struct of numbers, or an `Array` of them, could change inside of a function that only borrows it, if a `with` handler changed the variable meanwhile.
  Values with texts or lists were right already.
* Writing to a pipe that nobody reads any more, such as `/dev/stdout` or a named pipe, is an error that the program can handle. It ended the program.
* Several compilers that started at once with an empty cache could stop with "File exists". `path.make_dirs` accepts a folder that another program just made.
* `out += x` and `join` in a function that was called with `in: a` copied the whole text for each piece, and all copies stayed until the arena ended. 80,000 pieces of
  one letter took 3 GB.
* `eval` on macOS sometimes said that the worker stopped, for code without a mistake.
* `scope.cancel()` or a crash around `http.serve` left connections open whose task had not begun yet.
* While all cores were busy, a ready task could be forgotten for seconds: behind a task that computes for long, or in the queue of a thread that went to rest. Now other threads take it.
* The compiler and the language server crashed on a generic function or struct that uses itself with a larger type each time, such as
  `fn f<T>(x: T)` with `f([x])` in it. Now this is the error `E119`.
* The compiler and the language server crashed on code that is nested very deeply, and on expressions with about 1,000 operators. Now the limit is 500 levels,
  and the error `R017` says so. [docs/syntax.md](docs/syntax.md) has what counts.
* A missing C library or function was called a bug in the Water compiler. Now the error names it, and says that `-l` or `c_libs:` is missing.
* The compiler and the language server crashed on an error without fields from a group in another module, such as `files.Fault.Late`.
* `water fmt` wrote `x is[A]` for `x is [A]`.
* A program in a folder below that of another program of `bins:` could not import the files beside it, unless it came first in the list.
* A C header next to the Water file, with the same name as a library's, included itself with `#include <name.h>`. Now `<` and `>` look in the libraries first.
* `std.json` read a number that no `F64` can hold, such as `1e999`, as infinity, and wrote that as `null`. Now it is a `JsonErr`.
* On Linux before 6.2, C code and started programs could empty files that the capabilities of `main` only let them read, or not even that. The lockdown now stops
  that on these systems too. There, C code can no longer call `truncate`, except with `Fs` for all files; `ftruncate` works.

## 0.4.0

**This version can stop programs that worked before:** integers no longer wrap around, and an error cannot be dropped any more.

Water has a license now: MIT for the compiler and the tools, and MIT-0 for the runtime and the library, so programs built with Water need
no notice. A program that uses `eval` also contains the packages in `licenses.txt`.

**Can stop existing programs from compiling:**

* Dropping an error is a compile error (`E139`). `fs.write(path, text)` on a line of its own used to hide that the file could not be written. Add
  `?`, an `else`, or `let _ = ` in front if it does not matter. `send` can still stand alone: when a channel is closed, nobody waits for the value.

**Can stop existing programs while they run:**

* Integers no longer wrap around. If the result of `+`, `-`, `*`, `/` or `-x` does not fit, or a number does not fit in the type of a conversion
  such as `U8(n)`, the program stops and says where, also with `--release`. With constants it is a compile error. Where wrapping is meant, as in
  hashes, write `a +% b`, `a -% b`, `a *% b` or `U8.wrap(n)`. `a.add(b)`, `a.sub(b)` and `a.mul(b)` return an error instead. Look for
  `bits & bits - 1`, which has to be `bits & bits -% 1`. Most programs are as fast as before, but one that does little except add can be slower:
  `bench/fib.water` takes about 60% longer.
* `<<` and `>>` with a count below 0, or as large as the number of bits of the type, stop the program, too. They used to count modulo 64.
* On Linux, programs that a program starts no longer see other processes in `/proc`, unless `main` takes `Fs` for all files. `ps` does
  not work there any more.

**New:**

* `fs.map(path, in: arena)` makes a file a part of the memory until the arena ends, which is quicker than `read` for large files.
* Floats and vectors of floats have `sqrt`, `floor`, `ceil`, `trunc` and `abs`, which are one instruction each on most computers.
* `Str` has `upper()`, for the letters A to Z.
* `bytes.count` takes about a fifth fewer instructions.
* `fs.entries`, `fs.list` and searching text for one letter need fewer steps.
* Adding several pieces to a text at once, as in `out += "{path}:{line}\n"`, is quicker.
* VS Code: "Water: Expand Macro" shows the code that a macro call stands for, with the macros in it expanded as well. Hovering over the call
  shows the start of it. Other editors can ask `water lsp` with `water/expandMacro`.
* Debugging takes expressions of Water: conditions of breakpoints, Watch, hovering, log messages and the debug console in VS Code, and `water` and `water-when` in LLDB.
  They can call the program's functions, and cannot change or disturb the program.
* The debug console and the conditions of breakpoints in VS Code complete variables, fields, methods and functions.
* VS Code shows the capabilities of a function in a group of their own beside its variables, with their limits and where they come from.

**Fixed:**

* `with log: Log = ...` takes a struct that comes from a macro, or from an arm of `match`.
* After a `{...}` over several lines in a text block, a block in a later `{...}` could be refused with "needs an indented block below it".
* A block at the end of `Ast.group([...])` was taken for a value, so a macro could not put a function together from its parts.
* With `--debug`, a breakpoint in the body of a loop could stop once before the loop.
* Completion no longer offers variables of tests everywhere, or functions that only the library uses.
* `Ast.expand` failed with "no macro named" for code with a `match` that names a value, such as `n: Int:`.
* C code in a program with `Ffi.Unsafe` can load the system's libraries again while it runs, as the documentation says.
* Names of hosts are found where `/etc/resolv.conf` is a link to a file outside of `/etc`, as in some containers and in WSL.

**Safer:**

* A macro and the programs that it starts no longer get the environment of the build, which may hold secrets such as `GITHUB_TOKEN`. Until now, a macro
  with `Proc` could read it, also when an editor opened the project. They still get `PATH`, `HOME` and [a few more](docs/permissions.md#the-sandbox-while-building).
* A limit for one file, such as `Fs.limit(read: "conf/app.conf")`, no longer opens the whole folder to C code and to programs that the program
  starts. If the file is replaced by a new one meanwhile, such a program cannot read it until it starts again.
  [docs/permissions.md](docs/permissions.md) says when it is still the folder.
* C code and started programs can no longer read the network's configuration through a socket if `Net` has a limit.

## 0.3.0

**Please update:** two mistakes in 0.2.0 let ordinary programs use memory after it was freed, so they could crash or print garbage. They are the
first two under "Fixed".

**Programs may need changes for this:**

* The operating system holds each program to the capabilities of its `main`: C code in it, and the programs that it starts. So a program that runs
  `make` needs `cap Fs` next to `cap Proc`, and one with SQLite needs `cap Fs`. `water build --no-lockdown` turns it off.
* The names that capabilities had in 0.1.0 are gone: `Io`, `Files`, `Process`, `Random`, `Udp` and `Ffi`. The error for each says what it is called now,
  and `water check` of 0.2.0 lists them all.

**New:**

* Macros and `comptime` code run in a sandbox of the operating system. `--no-sandbox` turns it off.
* Limits: `cap Fs.limit(read: "config/**")` in types and `fs.limit(read: "{dir}/**")` in code, also for `Net`, `Env`, `Proc`, `Stdio` and `Clock`.
  The compiler rejects what it can see, and the program checks the rest before each operation. Links cannot lead out of a limited `Fs`.
* `project.water`: the name and main file of a project, what the program may do, its libraries and macros, and what each of them may do. A library
  that asks for more is an error, whatever the program has. `water init` makes one. See [docs/permissions.md](docs/permissions.md).
* A project can have several programs, each with its own capabilities: `bins:` in `project.water`, and `water run --bin worker`. `build`, `check`, `test`
  and `ir` take `--bin` too.
* `Ast.error(tree, message, at: n)` points at a place inside of a text.
* Lists have `any`, `all` and `position`, which take a function.
* `fs.entries` lists a folder with the kind of each entry, `fs.info` also has the times, the device and the inode, `fs.real_path` tells where a path leads, `env.cores` how many tasks can run at the same moment, also in a container with a CPU limit, and `io.stream` tells whether
  the input or output is a terminal, a file or a pipe.
* `water test` without a file runs every test of the project. Tests run several at once, each with the same random numbers every time, and one that
  crashes no longer stops the others.
* A test can take capabilities: `test "live"(net: cap Net):`. Only `water test --live` runs it.
* `std.test` has stand-ins for files, network, clock, random numbers, environment and terminal, in memory.
* In a test, `?` makes the test fail with the error. `assert x == 1` needs no parentheses. `test` is a name like any other inside of functions.
* `water build`, `run`, `check` and `ir` need no file name in a project. `water config` prints what the project and the environment allow.
* Macros can ask for `Fs` and `Proc`, if `project.water` allows it. `std.embed` puts files into the program.
* `Clock.monotonic`, for measuring time.
* `fs.read_next` reads the next bytes of a file onto the end of a text, and drops what is no longer needed at its start, without new memory.
* Numbers become text quicker, and `text += "{a}: {b}"` puts the parts straight at the end. `a + "/" + b` makes one text and not two.
* LLVM knows how much memory there is behind each parameter, so it can move reads out of loops. `bytes.find`, `bytes.count` and `sum()` are quicker.
* `Simd` has `sum()`. In a loop such as `while i + 16 <= n:`, `Simd.load` and indexing need no check of their own any more with LLVM.
* Reading files is quicker: large ones use large memory pages, parts are not copied, and tasks that open files do not wait for each other.
  `bytes.count` takes a third less time.
* `eval<Bool>("cpu > 90", env: {cpu: 95}, caps: [])` compiles code from outside and runs it in a locked process of its own, with limits on steps, memory and
  time. It needs `cap Eval`. Programs without it carry nothing for it. See [docs/permissions.md](docs/permissions.md).
* Sizes and times can have a unit: `16.mb`, `50.ms`.
* Debugging. `water build --debug` makes a program for LLDB, and `water lldb` names a script with which LLDB shows values as Water writes them. The
  extension for VS Code uses both: F5, breakpoints, and "Debug" above each test.
* `water test file.water "name"` runs only that test, and `water build --test` makes a program that runs the tests.

**Changed:**

* Programs hold only the functions that they can reach.
* Servers can have thousands of connections open at once. Before, only 128 could wait to be accepted, and each one made the others slower.
* The numbers inside `File`, `Conn`, `Listener`, `UdpSocket` and `Child` are private. Stand-ins for tests are made with `Conn.fake(1, peer)` and the like.

**Fixed:**

* After `let t = if c then a else b`, passing `a` to a `sink` parameter could free the text or list that `t` stood for. The same went for `match` and `for`
  over such a value.
* A struct without texts or lists in it, taken out of a list that was needed no longer, as in `let p = points()[0].at`, was read after its memory had
  been freed.
* `let x = a ?? b ?? c` was an error if `c` could fail as well.
* `water fmt` refused a file with a comment between a text block and the `)` after it.
* `water lint` said that an import with the name of a hidden helper, such as `words`, is never used.
* `water fmt` refused a file in which a line of an aligned table began with the token that lines it up.
* Programs built with QBE on macOS could crash, because QBE uses a register that the system keeps for itself.
* Hints in the editor named the same capabilities twice, as in `post(svc + svc; body)`. Now they stand where they would be written: `post(body, svc)`.
* `water fmt` removed empty lines after a `text!:` block.
* The message for `fs.read(...)` without an `fs` says which parameter is missing.

## 0.2.0

**Programs need changes for these:**

* `cap Fs`, `cap Net` and `cap Env` have errors of their own: `FsError`, `NetError` and `EnvError` in place of `IoError` and `None`.
* Capabilities come after the other parameters. C functions take `ffi` last, or not at all.
* `Io` is now `Stdio`, `Process` is `Proc`, `Random` is `Rand`, `Files` is part of `Fs`, `Udp` of `Net`, and `Ffi` is `Ffi.Unsafe`. The old names work until
  0.3.0, and `water check` lists them.

**New:**

* Groups of errors (`error FsError:`), `else(err):` after any expression, and `-> Never` for functions that do not return.
* `private` fields, `impl Cap for Struct`, and capabilities in structs.
* `Stdio.read` and `Stdio.write` for exact bytes, and `Proc.exit`.
* `io.FileSource` and `io.FileSink` read and write open files in small steps.
* `water init folder` starts a project: a program with a test, and a `.gitignore`. `water init .` uses the current folder.
* `water lsp`, a language server, and an extension for VS Code: `water.vsix`. How to install it is in
  [its README](https://github.com/gloomweaver/water/blob/main/editors/vscode/README.md).
* `water lint` reports every error of a file, and warnings.

## 0.1.0

The first release.

* The language of [docs/syntax.md](docs/syntax.md).
* A compiler written in Water, which compiles itself to the same bytes. It makes machine code with Cranelift, LLVM or QBE.
* A library with lists, maps, text, files, JSON, TCP, UDP, HTTP/1.1, command lines and property tests.
* `water run`, `build`, `check`, `test`, `fmt`, `ir` and `--version`.
