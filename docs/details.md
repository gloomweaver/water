# Details

What the [README](../README.md) leaves out. The language itself is in [syntax.md](syntax.md).

## Building and options

`bootstrap.sh` needs git, Rust, a C compiler and `qbe`. The compiler in Rust reads only the first version of the syntax, so the chain has
six links: Rust builds the version called `seed-2`, that one builds `seed-3`, which knows optional types and `error`, `seed-3` builds
`seed-4`, which infers the types of empty lists, `seed-4` builds `seed-5`, which knows `return x if c`, `seed-5` builds the current compiler, and the current one builds itself twice. The last two have to be the same file, byte for byte, and pass all tests. `--no-test` leaves out the tests.

Building programs needs a C compiler, `clang` on the PATH for LLVM, and `qbe` for QBE. Developed on Ubuntu 26.04, arm64.
Commit 7ada098 also passed all tests on macOS 27.3, arm64.

| Command | Does |
| --- | --- |
| `water build file.water [-o out]` | compile to a native program; `--release` uses LLVM and rejects `dbg` |
| `water run file.water [args...]` | compile and run |
| `water check file.water` | report errors only |
| `water test file.water` | run the file's tests, shrinking failures of property tests |
| `water fmt [--check] file.water...` | format files, or name those that are not formatted |

`--backend=cranelift`, `--backend=llvm` or `--backend=qbe`, before the file name, chooses what makes the machine code; `WATER_BACKEND` does the same for all
commands. Cranelift is the default except for `build --release`, because it is the quickest at building. LLVM makes the fastest programs
and is the default for `build --release`. It optimizes the C runtime together with the program. QBE takes the place of either one that is
missing: Cranelift if cargo built without `--workspace`, LLVM if there is no `clang`. All three read the language in [ir.md](ir.md), and the
test suite, which needs all of them, runs every program with each.

`--macro-timeout=SECONDS`, before the file name, changes how long one macro call or one piece of `comptime` code may run. The
default is 10 seconds.

Options for C libraries go before the file: `water run -lsqlite3 examples/sqlite.water` (also `-L` and `-I`; that example
needs the SQLite headers, `libsqlite3-dev` on Ubuntu).

## State

**Works:** functions, structs with methods, generics, unions with `match` and `?`, value semantics with `let` / `inout` /
`sink`, lists, strings, `SoA<T>`, `Array<T, N>`, function values, `arena` with escape checks, capabilities with `with` handlers,
bundles and auto-threading, tasks with
`cap Scope` and `Chan<T>`, modules, tests with generated inputs, hygienic macros, `comptime` with `fields_of<T>()`, and `#import` of C headers.

**Partial**

- Tasks: every `scope.spawn` starts a thread, and the scope joins them all. A panic in a task stops the program. Nothing
  cancels a task, so a scope that is left while a task waits on an open channel never ends.
  C code reached through `cap Ffi` must be safe to call from several threads.
- Macros that compute run as separate native processes with no capabilities and a time limit. There is no OS-level
  sandbox, so do not build code whose macros you do not trust. Such a macro cannot use code that itself needs a macro
  of the same module that computes.
- C interop: `#import` reads a header. Functions, constants, enums, structs by value and callbacks work. Global variables,
  function-like macros, `long double`, and structs with arrays, bit fields, unions or packing do not.
- Every capability call goes through a table of function pointers.
- Integer overflow wraps. The right side of `<<` and `>>` counts modulo 64.
- Library: `cap Fs` reads and writes whole files. `cap Files` has open files and folders. They are separate so that a stand-in
  for `Fs` in a test stays two functions long. There are also `Io`, `Clock`, `Env`, and basic string and list functions.
- `std.io`: `Reader` and `Writer` read lines and collect small writes, over anything with a handler for `io.Source` or
  `io.Sink`. A `Writer` loses what was not flushed. There are functions for paths, too.
- `std.mem`: `Pool<T>` keeps values and gives out keys, for data that refers to each other. There is no `Scratch` type: `arena`
  does its job, and a thread keeps one block of the last arena for the next one.
- `AtomicInt` is a number that tasks share. There are no other atomic types.
- `water fmt` also rewrites `&x.f()`, the old form of `x.f!()`. It rewrites files in place, and `water fmt --check` only names those that need it. It sets indentation, spaces and
  blank lines. It keeps your line breaks, so it neither splits long lines nor joins short ones.
- `std.json`: `json.parse(text)` gives a tree, and `write()` and `pretty()` turn it back into text. `json.Reader` walks through
  a text without building or copying anything, but the text must be in memory as a whole. `json.Stream` reads from a file or connection
  and holds only the current token.
- `cap Udp`: UDP sockets, without broadcast and multicast.
- `cap Net`: TCP connections and listeners. `std.http` is an HTTP/1.1 client and server on top of it, without TLS, redirects
  or connections that are used again. Bodies are held in memory. See the start of `std/http.water` and `examples/server.water`.
- `cap Process` runs other programs, with `run(command)` or `capture(command, input)`, or with `start`, `send`,
  `receive` and `stop` for one that runs next to this one. There is no shell in between.
- `std.bytes`: `find`, `rfind`, `count` and `find_any` for single bytes, 16 at a time.
- `std.path`: parts of paths, walks through folders, and `make_dirs`.
- `cap Random` gives unpredictable numbers from the system, and `std.random` a fast generator that can repeat its numbers.
- `std.cli`: a `command` block makes a struct and its `parse` function, with `--help`. There are no subcommands. See the
  start of `std/cli.water`.

## Rules the syntax specification does not cover

- `?` treats the first member of a union as success and returns the others: `Config | IoError`.
- `?` copies an error out of any arena it leaves. Everything else in an arena must stay there.
- `f(x, in: scratch)` works for every call. Whatever the call allocates goes into that arena.
- A function value cannot use a capability from the scope around it, because its type would hide that. Only a function
  literal written directly in `scope.spawn(...)` can, under the rules of section 2.9.
- Memory outside an arena is freed when the variable or temporary that owns it goes away, or when its value is replaced.
  Nothing is scanned at run time, and only channels count their handles. A program stopped by a failed assertion or another panic frees nothing.
- Passing a local variable that owns memory to a `sink` parameter moves it. Using it afterwards is an error until it gets a
  new value. Parameters, captured variables, fields and elements are copied instead, and numbers are never used up.
- If a `with` handler changes a captured variable, reading that variable copies it, and `f(&x, log)` is an error.
- `Simd<T, N>` holds 128 bits of numbers: `Simd<U8, 16>`, `Simd<I16, 8>`, `Simd<F32, 4>`, `Simd<F64, 2>` and so on; no other N is
  allowed. `Simd.splat<U8, 16>(x)` repeats a value, and `Simd.load<U8, 16>(list, at: i)` reads from a list, or bytes from a `Str`.
  `v.store(&list, at: i)` writes. Both stop the program if the list ends too early. `+ - *` work on each lane and wrap around, `/` is for
  floats, `& | ^` and `not()` for integers; there are no shifts. `eq ne lt le gt ge` give a `Mask<T, N>` with `any all first count bits`,
  `& | ^`, `not()` and `pick(a, b)`. `==` is one `Bool` for the whole vector. Every backend and CPU gives the same results. With QBE each
  operation is a call into the runtime, which is slow, so use it for correctness only.
- `Int` and `U64` have `count_ones`, `trailing_zeros` and `leading_zeros`. For 0 the last two give 64.
- `Array<T, N>` holds N values in place. `N` is a written number, and an array takes at most 65,536 bytes, because it lives on
  the stack. `Array<U8, 16>.new(0)` repeats a value, and `[1, 2]` works where an array is expected. `list()` copies it into a
  list. A function cannot be generic over `N`. In a call to C, `&a` passes the address of the first value.
- `Map<K, V>()` is a hash map with value semantics, like a list. `m.set!(key, value)`, `m.get(key)` (the value or `None`), `m.has(key)`,
  `m.remove!(key)`, `len`, `keys`, `values` and `clear` do what they say, and `Map<K, V>.from(entries)` builds one from a list.
  `m[key]` is the value of a key that must exist, so `m[key] += 1` and `m[key].push!(x)` work, and a missing key stops the program.
  `for e in m` gives entries with `e.key` and `e.value`, in the order they were added until the first `remove`, which moves the
  last entry into the gap. `==` ignores the order. A key can be anything that `==` compares, except floats, `SoA` and other maps.
- `xs.sort_by(before)` sorts with a function, `xs.swap!(i, j)` swaps two items, and `min` and `max` work for anything with `<`.
- A float becomes the integer toward zero. If it does not fit into 64 bits, it becomes the nearest number that does, and a NaN becomes 0.
  Smaller integers then keep the lowest bits, as they do for other integers.
- Storing a variable copies its value, unless the variable is never used again.
- Every union has `x.has_value()`, `x.value_or(other)` and `x.expect("message")`, which stops the program if there is no value. As with `?`,
  the first type of the union is the value. `other` is computed in any case.
- One expression cannot both change a variable and use it elsewhere: `f(&x, x)` is an error. `f(&x, x.len())` is allowed; [syntax.md](syntax.md) 2.5 has the rule.
- `cap Io` has `print`, `eprint` and `read_line`. They take a `Str`; `"{a} {b}"` and `str(a, b)` make one from any values.
- An `Ast` has `kind()`, `text()`, `len()`, `at(i)`, `groups()` and `block()`. `Ast.block`, `Ast.group`, `Ast.parens`,
  `Ast.brackets` and `Ast.braces` build one from a list. `$` also accepts an `Int`, `Bool` or `Str`. The groups of a `text`
  node are its parts: a `string` or `braces` each. `examples/html.water` is a macro that checks HTML.
- Importing a module makes its macros available by their plain names.
- `comptime` code sees constants, functions and type parameters, but no variables. Functions, capabilities, `SoA` and
  addresses cannot be its result.
- A C function takes the `cap Ffi` token first: `c.strlen(ffi, "abc")`. No handler can stand in for `Ffi`.
- C pointers are `CPtr`. A pointer parameter also accepts `None`, a `Str`, `&x` for a number, and a list of numbers (with
  `&` if C may write to it). The copy of a `Str` that C receives is freed at the end of the block with the call. `ffi.text(p)` and `ffi.bytes(p, n)` copy C memory into Water values.
- A C struct is a Water struct with the same field names: `c.point(x: 1, y: 2)`. `&p` passes its address. If its tag is also
  the name of a function, it is called `struct_name`.
- A Water function can be passed where C wants a function pointer. Pointers arrive as `CPtr`, integers of up to 32 bits may be
  `Int`, and it may take `ffi: cap Ffi` first. A function that captures something can only be called until the C function that
  got it returns, on the same thread; a later call stops the program. A function literal written directly in the call may use
  capabilities from outside. A panic in a callback ends the program.
- `ffi.load<T>(p)` and `ffi.store(p, value)` read and write C memory, and `p.add(bytes)` moves a pointer. `T` is a number,
  `Bool`, `CPtr` or a struct of these. Only null is checked.
- C integers of up to 32 bits come back as `Int`. An argument that does not fit its parameter stops the program.

## Layout

`compiler/` is the compiler in Water. `src/` is the compiler in Rust as it was at `seed-2`. It starts the bootstrap from there, and
cannot read what `compiler/`, `std/` and the tests look like now; only `src/ir.rs` is still in use, by the Cranelift backend. The modules have the same names, except that `compiler/` splits `gen.rs` into `prog` (declarations), `types`, `walk` (which
variables code uses), `emit` (memory and IR), `gen` (expressions and calls) and `tasks` (what tasks may use), and that `embed.water`
writes the library and the runtime into the compiler.
`docs/ir.md` the language between the compiler and its backends, `src/ir.rs` its reader and checker, `backend/cranelift` the Cranelift backend, `compiler/llvm.water` the LLVM backend, `src/reader.rs` text to tree, `src/parser.rs` tree to grammar and macros, `src/cimport.rs` C headers,
`src/driver.rs` modules, compile-time programs and linking, `src/gen.rs` types and code generation,
`runtime/rt.c` the C runtime, `std/prelude.water` built-in names written in Water.

## Tests

`water run tests/all.water` tests `target/bootstrap/water`, or the compiler that `WATER_BIN` names. Words after it pick parts, such as `check fmt`. The tests are `tests/syntax` (specification), `tests/check` (programs that must be rejected) and
`tests/run` (programs and their output). The programs also run with
AddressSanitizer, which finds leaks and uses of freed memory. `tests/syntax/check.py` checks the syntax suite independently
of the compiler, and `tests/syntax/differential.py` compares the two on damaged input.

## Benchmarks

`cargo build --release --workspace && python3 bench/run.py` measures build times, sizes, memory, and four programs against the same work in C.
Run it again after a change to a backend, on the same idle machine, and compare.
