# Water

Water is a small programming language that compiles to native programs. It manages memory without a garbage collector and without
lifetimes to write down, and a function can only touch files or the network if its signature says so.

It is an experiment, and nobody has audited it. The compiler is written in Water and compiles itself, which so far it has survived.

```water
# Greets the person whose name is in a file.
error Unnamed:
  file: Str

fn read_name(path: Str, fs: cap Fs) -> Str | FsError | Unnamed:
  let name = fs.read(path)?.trim()
  if name == "":
    return Unnamed(file: path)
  name

fn main(io: cap Stdio, fs: cap Fs):
  let name = read_name("name.txt", fs) else(err):
    io.print("no name: {err}")
    return
  io.print("Hello, {name}!")
```

* `read_name` can read files because it asks for `cap Fs`. It cannot print, because it does not ask for `cap Stdio`.
* It returns a `Str`, or one of two errors. `?` passes an error on to the caller.
* `else(err)` handles whatever went wrong. Its block has to leave the function, so `name` is always a real name after it.

## Install

With [Homebrew](https://brew.sh), on macOS 14 or newer (arm64) or Linux with glibc 2.39 or newer (arm64 and x86-64):

```sh
brew tap gloomweaver/tap && brew trust --formula gloomweaver/tap/water
brew install gloomweaver/tap/water
```

On Linux you also need a C compiler: `sudo apt install gcc` on Ubuntu. Every version stays available as a formula of its own, such as
`water@0.1.0`; the [tap](https://github.com/gloomweaver/homebrew-tap#water) says how to use one.

### Without Homebrew

There are programs for Linux (arm64 and x86-64, with glibc 2.39 or newer) and macOS 14 or newer (arm64) with each
[release](https://github.com/gloomweaver/water/releases). You also need a C compiler, which Water uses to link: `sudo apt install gcc` on Ubuntu,
`xcode-select --install` on macOS. With `clang`, `--release` makes faster programs.

```sh
name=water-0.2.0-linux-arm64    # or water-0.2.0-linux-x86-64, or water-0.2.0-macos-arm64
curl -LO https://github.com/gloomweaver/water/releases/download/v0.2.0/$name.tar.gz
tar -xzf $name.tar.gz
export PATH="$PWD/$name:$PATH"
```

Then:

```sh
water init hello
cd hello
water run main.water
```

In a project with a `project.water`, `build`, `run`, `check` and `test` need no file name. `water init` writes one, but only after 0.2.0.
It can list more programs, and `water run --bin worker` starts one of them.

| Command | Does |
| --- | --- |
| `water init folder` | start a project; `.` is the current folder |
| `water run file.water` | compile and run |
| `water build file.water -o out` | make a program; add `--release` for the real thing |
| `water check file.water` | only report errors |
| `water test file.water` | run the tests in the file, or in the whole project without one |
| `water fmt file.water` | format the file |
| `water lint file.water` | report all errors, and what is unused or never runs |

There is an [extension for VS Code](editors/vscode/README.md) with each release, which also debugs programs. Other editors can use `water lsp`.

### Build it yourself

```sh
git clone https://github.com/gloomweaver/water
cd water
./bootstrap.sh
```

This downloads the last release, checks it against a checksum in the script, and builds the current compiler with it, which then builds itself.
The result is `target/bootstrap/water`, and `target/bootstrap/water run tests/all.water` tests it. You need Rust too if
`backend/` has changed since that release. The tests also need `clang`, `python3` and [QBE](https://c9x.me/compile/).

## What is in it

**Optional values and errors.** `T?` is a `T` or `None`. `??` gives a default, and `match` looks at each case.

```water
fn port(text: Str?) -> Int:
  match (text ?? "80").parse_int():
    n: Int -> n
    e: ParseError -> 80
```

**Capabilities.** Access to the outside is a value that `main` receives and passes on. A test can hand in a fake.

```water
fn load(fs: cap Fs) -> Str | FsError:
  fs.read("settings.txt")

test "works without a disk":
  with fs: Fs:
    fn read(path: Str) -> Str | FsError:
      "dark mode"
    fn write(path: Str, data: Str) -> () | FsError:
      FsError.Denied(path: path, msg: "read-only")
  assert(load(fs) == "dark mode")
```

**Values.** Assigning a list or struct gives you your own copy. A function that changes its argument says `inout`, and the call shows `&`.

```water
fn add_twice(xs: inout [Int], x: Int):
  xs.push!(x)
  xs.push!(x)

fn numbers() -> [Int]:
  var xs = []
  add_twice(&xs, 7)
  xs
```

**Arenas.** Everything made inside is freed at once at the end. The compiler checks that nothing escapes.

```water
fn longest(text: Str) -> Int:
  arena scratch:
    let lines = text.split("\n", in: scratch)
    lines.fold(0, (best, line) => max(best, line.len()))
```

**Tasks.** They belong to a scope, and the scope waits for all of them.

```water
fn both(io: cap Stdio):
  with scope: Scope = Scope.default()
  scope.spawn(() => io.print("one"))
  scope.spawn(() => io.print("two"))
```

**Macros.** They are written in Water and work on code as a tree.

```water
macro twice(body):
  quote:
    $body
    $body

fn cheer(io: cap Stdio):
  twice:
    io.print("hip hip hooray")
```

**Projects.** `project.water` says what the program, each library and each macro may do. A library that asks for more does not
compile. Files can become a part of the program. (Newer than 0.2.0.)

```water
project:
  name: "shop"
  main: "main.water"
app:
  caps: [Stdio, Fs.limit(read: "data/**")]
libs:
  stripe:
    version: "1.2"
    caps: [Net.limit(connect: "api.stripe.com:443")]
macros:
  embed:
    caps: [Fs.limit(read: "assets/**")]
```

**Code from outside.** `eval` compiles a text and runs it in a locked process of its own, with limits on time and memory. It can use the
values that you give it, and nothing else. (Newer than 0.2.0.)

```water
fn matches(rule: Str, cpu: Int, eval: cap Eval) -> Bool | EvalError:
  eval(rule, env: {cpu: cpu}, caps: [], timeout: 50.ms)
```

**C libraries.** Import the header and call it.

```water
#import "string.h" as c

fn c_length(ffi: cap Ffi.Unsafe) -> Int:
  Int(c.strlen("water", ffi))
```

There is more in [examples/](examples): a config reader, a web server, checked HTML, and SQLite.

## Numbers

Best of several runs, in a Linux arm64 virtual machine. `python3 bench/run.py` repeats them.

| Program | Water, `--release` | C, `gcc -O2` |
| --- | --- | --- |
| `fib`: many small calls | 0.44 s | 0.22 s |
| `sieve`: loops over a list, every index checked | 0.40 s | 0.23 s |
| `nbody`: floating point | 0.24 s | 0.21 s |
| `words`: a million small strings, sorted | 0.41 s, 124 MiB | 0.19 s, 47 MiB |

So C is still 1.1 to 2.2 times as fast. Compiling is quick: hello world takes 12 ms and makes a program of 156 KiB, and the
compiler, about 12,000 lines of Water, compiles itself in 0.22 s without `--release`.

## What works, and what does not

* **Tested:** Linux on arm64 and x86-64, and macOS on arm64. Every change builds the compiler and runs all tests on the three.
* **Works:** the language features above, a formatter, property tests, and a library with lists, maps, files, JSON, TCP, UDP, HTTP/1.1
  and command lines.
* **Limits:** There is no TLS, no HTTP/2 and no package manager, and the syntax can change. Every task is a whole thread, and integers wrap around when they overflow.
* **Be careful:** building a program runs its macros. They run in a sandbox, but that is new. Do not build code you do not trust. See [SECURITY.md](SECURITY.md).

## More

* [docs/syntax.md](docs/syntax.md): the language, in full
* [docs/details.md](docs/details.md): everything the list above is too short for: library, limits, options, layout of the source, tests
* [docs/ir.md](docs/ir.md): what the compiler hands to its backends
