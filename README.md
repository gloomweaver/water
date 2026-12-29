# Water

A small systems language: no garbage collector, no lifetimes, native code through [QBE](https://c9x.me/compile/).
The syntax is specified in [docs/syntax.md](docs/syntax.md). This is an early compiler.

```
cargo build --release
target/release/water run examples/config.water app.conf
```

Building programs needs `qbe` and a C compiler on the PATH. Developed on Ubuntu 26.04, arm64.

| Command | Does |
| --- | --- |
| `water build file.water [-o out]` | compile to a native program |
| `water run file.water [args...]` | compile and run |
| `water check file.water` | report errors only |
| `water test file.water` | run the file's tests, shrinking failures of property tests |

## State

**Works:** functions, structs with methods, generics, unions with `match` and `?`, value semantics with `let` / `inout` /
`sink`, lists, strings, `SoA<T>`, function values, `arena` with escape checks, capabilities with `with` handlers,
modules, and tests with generated inputs.

**Partial**

- `nursery` and `spawn`: tasks run on threads and are joined at the end of the block. Failure and cancellation do not
  pass between tasks. A handler that changes a captured variable is not protected when several tasks use it.
- Macros: the body must be one `quote:` using `$name`. `$(expr)`, `$..list` and macros that compute do not work.
- `sink` copies instead of moving, and does not stop later use of the variable.
- Memory outside an `arena` is not freed until the program ends.
- Integer overflow wraps.
- Library: `Fs` reads and writes whole files. There are also `Clock`, `Env`, and basic string and list functions.

## Rules the syntax specification does not cover

- `?` treats the first member of a union as success and returns the others: `Config | IoError`.
- `?` copies an error out of any arena it leaves. Everything else in an arena must stay there.
- `f(x, in: scratch)` works for every call. Whatever the call allocates goes into that arena.
- A function value cannot use a capability from the scope around it, because its type would hide that.
- One expression cannot both change a variable and use it elsewhere: `f(&x, x)` is an error.
- `print` needs no capability.

## Layout

`src/reader.rs` text to tree, `src/parser.rs` tree to grammar and macros, `src/gen.rs` types and code generation,
`runtime/rt.c` the C runtime, `std/prelude.water` built-in names written in Water.

## Tests

`cargo test` runs everything: `tests/syntax` (specification), `tests/check` (programs that must be rejected) and
`tests/run` (programs and their output). `tests/syntax/check.py` checks the syntax suite independently of the compiler,
and `tests/syntax/differential.py` compares the two on damaged input.
