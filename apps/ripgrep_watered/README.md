# ripgrep_watered

[wgrep](../wgrep), translated from Water to Rust one to one. `wgrep` is a port of [ripgrep](https://github.com/BurntSushi/ripgrep) to Water, and this is the way back: the
same files, functions, names, algorithms, buffer sizes, vector widths and number of threads, and the same output. So the two programs show how the same code looks and behaves in
both languages. For everyday use, take `wgrep` or ripgrep itself.

The only crate is `libc`.

## Build it

```sh
cargo build --release
target/release/ripgrep_watered 'fn \w+' src
```

The flags are those of `wgrep`, and the texts and messages call the program `wgrep`, too. It is for Linux, and has the few parts that macOS needs. It takes the help, the list of
file types and the tables of encodings from the folder `../wgrep`.

## Where what is

| Rust | Water |
|---|---|
| `src/*.rs` | `apps/wgrep/src/*.water`, file by file |
| `src/wstd/*.rs` | `std/{bytes,cli,path,regex_engine,regex_needle,regex_sets,regex_syntax,regex_words}.water` |
| `src/rt.rs` | what Water has by itself: `Int`, texts, `Simd`, channels, files, streams |
| `data/tables.txt` | the tables of Unicode in `std/regex_sets.water` |

## How the languages were matched

| Water | Rust |
|---|---|
| `Int` stops at overflow | `i64` with `overflow-checks = true` |
| indexes are checked | indexes are checked; `unsafe` is only for system calls, `mmap` and vector instructions, whose ranges are checked first |
| a panic ends the program | `panic = "abort"` |
| `build --release` runs LLVM with `-O2` and optimizes across files | `opt-level = 2`, LTO, one codegen unit |
| `"{a}{b}"` and `text += ...` ask for memory once, then copy | the macros `text!` and `add!` do that |
| lists and texts are copied when two places keep them | `clone()` at the same places where the borrow checker needs it, too, else a borrow |
| `Chan` is a ring with a lock and two conditions | the same with `std::sync`. The channels of Rust have one receiver only |
| folders are read with `getdents64` into 32 KiB on the stack | the same, because `std::fs::read_dir` works otherwise |

Some things are different:

* Memory comes from `malloc`, and not from Water's own heap.
* There is no lockdown by the operating system. In Water it comes from the capabilities of `main`.
* `--sort modified` and `--sort accessed` compare times to the nanosecond.

## Left out

* `-P`, which needs PCRE2. It gives the same message as a `wgrep` without PCRE2.
* The parts of `std` that `wgrep` does not call.
* The tests inside of the Water files. This takes their place: it runs random searches with both programs, and compares output, messages and exit code.

```sh
tests/compare.py ../wgrep/wgrep target/release/ripgrep_watered --seconds 60
```

## License

[MIT](../../LICENSE), like the rest of the repository. What `wgrep` has from others is in here as well: the flags, the help, the list of file types and the tables of Unicode. See
its [THIRD-PARTY.md](../wgrep/THIRD-PARTY.md), which a copy of this program needs, too.
