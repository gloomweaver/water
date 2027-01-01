# How Water works inside

These pages are for people who read or change the code of Water itself. To learn the language, start with the [guide](../guide.md).

This page is the map: what happens between a source file and a running program, what is in which folder, how the compiler builds itself, and how to
run and test it.

The other pages:

* [The compiler, step by step](compiler.md): what each step makes of the same few lines, and where to start reading
* [The runtime, part by part](runtime.md): memory, tasks, channels, files, network and the lockdown
* [The regex engine, step by step](regex.md): from a pattern to a table, and the quick ways around it
* [`wgrep`, from the command to the printed line](wgrep.md): flags, folders, tasks, lines and output
* [The library, module by module](std.md): the prelude, macros such as `@json`, HTTP, gzip, proofs, and what is unusual in each file
* [Words, and where to change what](changes.md): names that come up everywhere, the places that a common change touches, and how to read a pull request

## The way of a program

`water run hello.water` does all of this:

```mermaid
flowchart TD
  src["hello.water<br/>and what it imports"] -->|reader| tree["tree of words,<br/>brackets and blocks"]
  tree -->|"parser, runs macros"| ast["declarations,<br/>statements, expressions"]
  ast -->|"gen: types, capabilities,<br/>memory"| ir["Water IR, a text"]
  ir --> back{"backend"}
  back -->|"Cranelift: water run,<br/>water build"| obj["object file"]
  back -->|"LLVM: --release"| obj
  back -->|"QBE: when asked for"| obj
  obj -->|C compiler links| exe["program"]
  rt["runtime/*.c"] -->|C compiler| exe
  exe -->|starts| lock["lockdown, then main"]
```

Four things in this picture explain most of the code:

* **Everything before the IR is shared.** All errors that a user sees about types or capabilities come from there. A backend only translates.
* **The IR is a text.** You can print it, and every backend reads the same one. [ir.md](../ir.md) describes it.
* **The library is source code.** `std/` is text inside the compiler. What a program uses of it is compiled with the program, each time.
* **The runtime is C**, compiled once, kept in a cache, and linked into every program. Functions that start with `rt_` are there.

### The same way with a real program

```water
fn double(n: Int) -> Int:
  n * 2

fn main(io: cap Stdio):
  io.print(str(double(21)))
```

**1. The reader** (`read` in `compiler/reader.water`) knows brackets, lines and indentation, and no keywords. To it, `fn` is a word like `n`. This is what it makes of `double`:

```
(group fn double (parens (group n : Int)) -> Int
  (block (group n * 2)))
```

**2. The parser** (`parse` in `compiler/parser.water`) knows the language. It also replaces each macro call by the code that the macro gives, so later steps see no macros:

```
(fn double (params (n Int)) Int
  (do (* n 2)))
```

**3. The checker** (`program` in `compiler/gen.water`) finds out the types and writes IR in the same pass. Here are the lines for `n * 2`:

```
  %t7941 =l loadl %t7938
  %t7942 =w smulo %t7941, 2
  %t7943 =l mul %t7941, 2
  jnz %t7942, @l7945, @l7944
@l7945
  call $rt_overflow(l $at7946, l 42, l 3, l %t7941, l 2)
```

`smulo` says whether the product is too large. If it is, the program goes to `@l7945` and stops there, with the place in the source (`$at7946`) in its message.

**4. The backend** makes machine code. This is what Cranelift writes for these lines on x86-64:

```
mov    %rdi,%rax
imulq  0x3a(%rip)
mov    %rdi,%rcx
seto   %r10b
test   %r10b,%r10b
jne    38cb
```

The `2` is in memory behind the function, and `seto` asks the processor whether the product was too large. With `--release`, LLVM sees that 21 * 2 is 42, and nothing of `double` is left in `main`.

**5. The linker** puts the program and the runtime together. When it starts, `main` of `runtime/rt.c` calls `water_main`, which the compiler wrote. That first calls `rt_lock`, which tells the
operating system what this program may do, and then the `main` of the source.

### See each step yourself

`target/bootstrap/water` is the compiler after a build, called `water` here. The first two commands are for the tests, so `water` without words doesn't list them.

| Command | Shows |
| --- | --- |
| `water syntax-outcomes reader < double.water` | the tree of the reader |
| `water syntax-outcomes grammar < double.water` | the tree of the parser, without running macros |
| `water ir double.water` | the IR. Search it for the name of your function: `double` is called `$w_double_205`, with a number that can change |
| `WATER_KEEP=1 water build --release double.water -o double` | keeps the files between the steps in `~/.cache/water/build-...`, such as `out.ll`, the text for LLVM |
| `objdump -d double` | the machine code |

## Who calls what

`main` in `compiler/main.water` reads the command line. For `build`, `run`, `check` and `test` it calls `driver.compile`. These are the steps in there, all in `compiler/driver.water`:

```mermaid
flowchart TD
  compile["compile"] --> generate["generate"]
  generate --> load["load: the prelude, project.water,<br/>the main file and its imports"]
  load --> module["module, for each file:<br/>reader.read, then expand"]
  module -->|"a macro that<br/>computes"| run["run_macro: asks a<br/>small program for the code"]
  generate --> loaded["loaded"]
  loaded --> checked["checked: gen.program<br/>gives IR or an error"]
  loaded -->|"there are constants<br/>that functions compute"| sites["run_sites: computes them<br/>in a small program"]
  sites --> twice["gen.program once more,<br/>with their values"]
```

* **`load` goes depth first.** A file is parsed after everything that it imports, because imported macros decide how it has to be parsed. So the prelude is module 0 and the main file is the last one.
  All modules together are a `Prog` (`compiler/prog.water`).
* **Macros and constants are programs.** The compiler cannot interpret Water. So it compiles the code of a macro, or of a `const X = f()`, into a small program, starts it in a sandbox and talks to it over a pipe.
  That program stays in the cache, and the next build only starts it.
* **`checked` can run the checker several times.** Functions may use a capability that only their callers know about. Then `compiler/needs.water` adds it as a hidden parameter, and the checker starts again. If each function lists what it uses, one round is enough.

With the IR, `main.water` calls `driver.build`. It chooses the backend, compiles the runtime if it is not in the cache yet, and calls the linker. The steps are in `build_in`.

## Folders

| Folder | Has |
| --- | --- |
| `compiler/` | the compiler, in Water. One program with its entry in `main.water` |
| `std/` | the library, in Water. `prelude.water` is what every program sees without an import |
| `runtime/` | the C code that is linked into programs: memory, tasks, files, network, lockdown |
| `backend/` | the Cranelift backend, in Rust. Nothing else is written in Rust, apart from `apps/ripgrep_watered` |
| `tests/` | all tests, and `all.water`, which runs them |
| `apps/wgrep` | a search program with the flags of ripgrep. It is also a large test for the compiler and `std.regex` |
| `apps/ripgrep_watered` | the same program in Rust, to compare the languages. Water does not use it |
| `examples/` | small programs. The tests build them, too |
| `editors/vscode/` | the extension for VS Code. What it knows about a program comes from `water lsp` |
| `site/` | the web page and the editor in it, see [its README](../../site/README.md) |
| `bench/` | four programs in Water and C, and `run.water`, which measures them |
| `docs/` | the docs. The web page is made from those outside of `docs/internals` |
| `.github/` | tests and releases on GitHub |

### `compiler/`

About 36,000 lines. `gen.water` alone has almost 9,000 of them, because checking types and writing IR happen together.

| Step | Files | What they do |
| --- | --- | --- |
| Start | `main` | the command line |
| | `driver` | loads files, runs macros and constants, calls backends and linker |
| | `manifest` | reads `project.water` |
| Read | `reader` | text to tree |
| | `parser` | tree to grammar, and macro calls |
| | `ast` | what the parser makes |
| | `prog` | all modules together, and how names are found |
| Check | `gen` | expressions, calls, statements: types and IR |
| | `emit` | the state while checking, writing IR, rules for memory |
| | `types` | the table of types, and how they lie in memory |
| | `builtin` | the built-in types, in tables |
| | `walk` | questions about trees, such as which variables some code uses |
| | `tasks` | what tasks and cleanups may use |
| | `limits`, `rules` | limits such as `Fs.limit(read: "data/**")`. `rules` also belongs to the prelude, because programs check the same while they run |
| | `needs`, `reach`, `record` | what functions need through others, what their code can reach, and the file `project.needs.water` |
| | `copies` | finds copies that nobody asked for |
| Translate | `ir` | reads and checks IR, leaves out what is not used, and writes it for QBE |
| | `llvm`, `parts` | IR to the text of LLVM, and large programs in several parts |
| | `wasm` | IR to WebAssembly, for the editor on the site |
| | `debug`, `dwarf` | what a debugger needs |
| C | `cimport` | reads C headers |
| | `clibs`, `fetch`, `guess`, `unpack`, `locked` | the C libraries of a project: where they are, `water fetch`, which files belong together, and two small programs that touch foreign code in a sandbox |
| Format | `fmt`, `forms`, `wrap`, `tidy` | `water fmt`: spaces, short and full forms, long lines, blocks of macros |
| Editor | `lsp`, `look`, `notes` | the language server, names and warnings, what the checker writes down for them |
| | `repair`, `help`, `known`, `cshow`, `expand` | unfinished text, the place of the cursor, texts about built-in names, C headers, what a macro made |
| Migrate | `migrate`, `change`, `from_0_4`, `from_0_5`, `from_0_6`, `to_scope` | `water migrate`, one file for each version that changed the language |
| Other commands | `repl` | `water i` |
| | `again` | `water test --changed` |
| | `profile` | `water profile` and `run --profile` |
| | `worker` | the process that compiles code for `eval`. It is part of programs, not of the compiler |
| Build | `embed` | writes `files.water`: the library and the runtime as text, so that the compiler is one file. Git ignores the result |

Most files begin with a comment that says what they are for. Read that first.

### `runtime/`

| File | Has |
| --- | --- |
| `rt.c` | nearly everything. It is divided by lines that start with `// ----`, so `grep -n '^// ----' runtime/rt.c` is its table of contents |
| `tls.c` | HTTPS for clients, with the TLS library of the system |
| `eval.c`, `worker.c` | `eval`: the side of the program, and the process that runs the code |
| `box.c` | the process for C code of `Ffi.Sandbox` |
| `run.c` | `water i`: runs code in memory |
| `profile.c` | takes notes for `--profile` |
| `probe.c` | answers a debugger that asks for the value of an expression |
| `water_lldb.py` | shows Water values in LLDB |

Only `rt.c` is in every program. `build_in` in `compiler/driver.water` adds `tls.c`, `eval.c`, `box.c` or `probe.c` if the IR calls them, and `profile.c` for `--profile`.

### `backend/`

| Folder | Makes |
| --- | --- |
| `cranelift/` | IR to machine code. `src/water.rs` reads the IR, `src/lib.rs` translates it |
| `jit/` | the same into memory. `eval` uses it |
| `run/` | puts the two and the runtime together as `water-cranelift`, the program that stands next to `water`. It writes object files, and runs code for `water i` |

## How the compiler builds itself

The compiler is written in Water, so it takes a compiler to build it. `bootstrap.sh` takes the last release:

```mermaid
flowchart TD
  old["water of the last release"] -->|"runs embed.water"| files["compiler/files.water:<br/>std/ and runtime/ as text"]
  old -->|"builds compiler/"| first["first: today's code,<br/>built by the old compiler"]
  files --> first
  first -->|"builds compiler/ again,<br/>with --release"| water["target/bootstrap/water"]
```

* **Why twice:** The machine code of `first` comes from the old compiler. The second one was made completely by the current code, so it has all improvements, and a mistake in the current code shows.
* **`std/` and `runtime/` are inside of the compiler.** After a change there, build again, or your change has no effect.
* **New syntax in `compiler/`:** the old compiler has to understand it. `bootstrap.sed` can rewrite it for the old one. Code in `std/` and `tests/` does not have this problem, because only the new compiler reads it.
* **Rust** is only needed if `backend/` or the C files that are part of `water-cranelift` have changed since the release. `backend/id.sh` computes a checksum over them, and the release has its own in `backend.id`.

On GitHub, the finished compiler builds itself once more. Both files have to be equal, byte for byte.

## Build and test

```sh
./bootstrap.sh                                         # builds target/bootstrap/water, in about a minute
target/bootstrap/water run tests/all.water check       # one part of the tests
target/bootstrap/water run tests/all.water             # all of them
```

While you change `compiler/`, you don't need the whole script each time. This builds your code with the compiler that you already have:

```sh
target/bootstrap/water build compiler/main.water -o /tmp/water
WATER_CRANELIFT=$PWD/target/bootstrap/water-cranelift WATER_BIN=/tmp/water target/bootstrap/water run tests/all.water check
```

If you changed `std/` or `runtime/`, run `target/bootstrap/water run compiler/embed.water` before it.

Words behind `tests/all.water` choose parts. A test is mostly a text with what has to come out, so a new one needs no new code.

| Part | Takes | Checks |
| --- | --- | --- |
| `syntax` | `tests/syntax` | the tree of the reader and of the parser |
| `check` | `tests/check` | programs with an error, and the message |
| `programs` | `tests/run` | what programs print, with each backend |
| `memory` | `tests/run` | the same programs under AddressSanitizer, which finds leaks and uses of freed memory |
| `fmt`, `damaged` | `tests/fmt`, `tests/styles`, `tests/forms` | `water fmt`, also with broken text. All Water code of the repository and in `docs/` has to be formatted |
| `editor` | `tests/editor` | what `water lint` and `water lsp` say |
| `project`, `c_libs` | `tests/project` | `project.water`, and C libraries |
| `proofs` | `tests/proofs` | `std.proof`, if `z3` is there |
| `migrate` | `tests/migrate` | `water migrate` |
| `session`, `stop`, `tls`, `heap` | the folders of these names | `water i`, signals, HTTPS, the heap alone |
| `debug`, `profile`, `changed` | the folders of these names | debuggers, `--profile`, `test --changed` |
| `options`, `apps` | `apps/`, `examples/` | the command line, `wgrep`, and the examples |

The tests use all three backends. `WATER_BACKENDS=cranelift` in front of the command takes only that one, which is quicker and needs no `qbe`.

### Variables that help

| Variable | Does |
| --- | --- |
| `WATER_BACKEND` | `cranelift`, `llvm` or `qbe`, for all commands |
| `WATER_KEEP` | keeps the files between the steps |
| `WATER_VERIFY` | checks the IR against its rules before a backend gets it. Use it after a change to `gen` |
| `WATER_PART` | from how many lines of LLVM's text on a program is compiled in parts |
| `CC` | the C compiler |

The cache is `~/.cache/water`, or `water` in `XDG_CACHE_HOME`. Deleting it is safe: everything in it is made again.
