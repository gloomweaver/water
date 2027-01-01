# Water

Water is a small programming language that compiles to native programs. It manages memory without a garbage collector and without
lifetimes to write down, and a function can only touch files or the network if its signature says so. The compiler checks that, the library
checks it again before each operation, and the operating system holds the whole program to it, C code included.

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
name=water-0.7.1-linux-arm64    # or water-0.7.1-linux-x86-64, or water-0.7.1-macos-arm64
curl -LO https://github.com/gloomweaver/water/releases/download/v0.7.1/$name.tar.gz
tar -xzf $name.tar.gz
export PATH="$PWD/$name:$PATH"
```

Then:

```sh
water init hello
cd hello
water run
water test
```

In a project with a `project.water`, which `water init` writes, `build`, `run`, `check` and `test` need no file name.

| Command | Does |
| --- | --- |
| `water init folder` | start a project; `.` is the current folder |
| `water run file.water` | compile and run |
| `water i` | type code and see what it gives, see [docs/details.md](docs/details.md#a-session) |
| `water build file.water -o out` | make a program; add `--release` for the real thing |
| `water check file.water` | only report errors |
| `water test file.water` | run the tests in the file, or in the whole project without one |
| `water fmt file.water` | format the file |
| `water lint file.water` | report all errors, and what is unused or never runs |
| `water migrate 0.6` | show what this version changes in code of an older one; add `--write` to change it |
| `water fetch [address]` | download the C libraries that `project.water` names, or add one |
| `water config` | print what the project and the environment allow |

There is an [extension for VS Code](editors/vscode/README.md) with each release, which also debugs programs. Other editors can use `water lsp`.

### Build it yourself

```sh
git clone https://github.com/gloomweaver/water
cd water
./bootstrap.sh
```

This downloads the last release, checks it against a checksum in the script, and builds the current compiler with it, which then builds itself.
The result is `target/bootstrap/water`, and `target/bootstrap/water run tests/all.water` tests it. You need Rust too if
`backend/` or the runtime has changed since that release. The tests also need `clang`, `python3`, `openssl` and [QBE](https://c9x.me/compile/).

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
  with fs = Fs:
    fn read(path):
      "dark mode"
    fn write(path, data):
      FsError.Denied(path: path, msg: "read-only")
  assert load(fs) == "dark mode"
```

**Limits, checked three times.** A capability can be narrowed, in a type or with values that are only known at run time.

```water
fn page(name: Str, fs: cap Fs.limit(read: "pages/**")) -> Str | FsError:
  fs.read("pages/{name}.html")

fn main(io: cap Stdio, fs: cap Fs.limit(read: "pages/**")):
  io.print(str(page("../../etc/passwd", fs)))  # FsError.Denied
```

1. **The compiler** rejects a call that passes on more than the caller has, and a path such as `"/etc/passwd"` that stands in the code.
2. **The library** checks what the program computes, before each operation. Neither `..` nor a link leads out.
3. **The operating system** gets the capabilities of `main` before the program starts, through Landlock and seccomp on Linux and the sandbox of macOS. So a
   C library, or a program that yours starts, is held to them too. How far that goes is in [docs/permissions.md](docs/permissions.md#the-lockdown-of-the-finished-program).

**Values.** Assigning a list or struct gives you your own copy. A function that changes its argument says `inout`, and the call shows `!`.

```water
fn add_twice(xs: inout [Int], x: Int):
  xs.push!(x)
  xs.push!(x)

fn numbers() -> [Int]:
  var xs = []
  add_twice(xs!, 7)
  xs
```

**Arenas.** Everything made `in: scratch` is freed at once at the end of the block. The compiler checks that nothing escapes.

```water
fn longest(text: Str) -> Int:
  with scratch = Arena.new()
  let lines = text.split("\n", in: scratch)
  lines.fold(0) (best, line) => max(best, line.len())
```

**Tasks.** They belong to a scope, and the scope waits for all of them.

```water
fn both(io: cap Stdio):
  with scope = Scope.default()
  scope.spawn io.print("one")
  scope.spawn io.print("two")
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

**Projects.** `project.water` says what each program, each library and each macro may do. A library that asks for more does not
compile. `water run` starts `main`, and `water run --bin worker` the other program.

```water
project:
  name: "shop"
  main: "main.water"
app:
  caps: [Stdio, Fs.limit(read: "data/**")]
bins:
  worker:
    main: "worker.water"
    caps: [Stdio, Net]
libs:
  stripe:
    version: "1.2"
    caps: [Net.limit(connect: "api.stripe.com:443")]
macros:
  embed:
    caps: [Fs.limit(read: "assets/**")]
```

**Code from outside.** `eval` compiles a text and runs it in a locked process of its own, with limits on time and memory. It can use the
values that you give it, and nothing else.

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

**Tests.** They stand next to the code. With parameters, a test runs with many random values. `std.test` has files, a network and a clock in memory.

```water
fn clamp(x: Int, low: Int, high: Int) -> Int:
  max(low, min(x, high))

test "stays in the range" (x: Int):
  let y = clamp(x, 0, 100)
  assert y >= 0 and y <= 100
```

**Profiling.** `water run --profile` says which functions and lines take the most time.

**Debugging.** `water build --debug` makes a program for LLDB, which then shows values as Water writes them. In VS Code, click left of a line and press F5.

There is more in [examples/](examples): a config reader, a web server, checked HTML, and SQLite. And [apps/wgrep](apps/wgrep) searches in files, with the flags of ripgrep.

## Numbers

Best of several runs, in a Linux arm64 virtual machine. `water run bench/run.water` repeats them.

| Program | Water, `--release` | C, `gcc -O2` |
| --- | --- | --- |
| `fib`: many small calls | 0.26 s | 0.21 s |
| `sieve`: loops over a list, every index checked | 0.20 s | 0.18 s |
| `nbody`: floating point | 0.18 s | 0.18 s |
| `words`: a million small strings, sorted | 0.15 s, 44 MiB | 0.16 s, 47 MiB |

So C is up to 1.3 times as fast. `fib` is the worst case, because it does little except add, and Water checks that every sum fits. Compiling is
quick: hello world takes 16 ms, and the compiler, about 36,000 lines of Water, compiles itself in 0.6 s without `--release`. With it, hello
world is a program of 73 KiB.

## What works, and what does not

* **Tested:** Linux on arm64 and x86-64, and macOS on arm64. Every change builds the compiler and runs all tests on the three.
* **Works:** the language features above, a formatter, property tests, and a library with lists, maps, files, JSON, TCP, UDP, HTTP/1.1,
  HTTPS for clients, and command lines.
* **Limits:** There is no TLS for servers, no HTTP/2 and no package manager, and the syntax can change.
* **Be careful:** building a program runs its macros. They run in a sandbox, but that is new. Do not build code you do not trust. See [SECURITY.md](SECURITY.md).

## More

* [docs/guide.md](docs/guide.md): learn the language, up to a small program with tests
* [docs/syntax.md](docs/syntax.md): the language, in full
* [docs/library.md](docs/library.md): what the library has
* [docs/tests.md](docs/tests.md): tests, random values, and stand-ins for the system
* [docs/c.md](docs/c.md): how to use C libraries
* [docs/permissions.md](docs/permissions.md): capabilities, limits, `project.water`, the sandbox, and `eval`
* [docs/details.md](docs/details.md): everything the list above is too short for: limits, options, tests
* [docs/ir.md](docs/ir.md): what the compiler hands to its backends
* [docs/internals/](docs/internals/README.md): how Water works inside, for people who read or change its code

## License

The compiler and the tools are under the [MIT license](LICENSE). The [runtime](runtime/LICENSE), the [library](std/LICENSE), and
whatever the compiler writes into a program are under MIT-0, so programs built with Water need no notice. Only a program that uses
`eval` contains more: a part of the compiler, and Rust packages with [licenses of their own](backend/licenses.txt).

The [fonts](site/fonts) and the [liquid](site/page/liquid.water) of the page keep their licenses.
