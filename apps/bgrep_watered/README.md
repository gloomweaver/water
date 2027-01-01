# bgrep_watered

[wgrep](../wgrep), translated from Water to [Blood](https://github.com/anomalyco/blood) one to one. Patterns, searching and ignore files are
translated, too, and don't come from Blood's libraries.

`wgrep` is a port of [ripgrep](https://github.com/BurntSushi/ripgrep) to Water. This program has the same files, functions, names, algorithms, buffer sizes, vector widths and number of
tasks, and the same output, so the two show how the same code looks and behaves in both languages. [ripgrep_watered](../ripgrep_watered) is the same in Rust. For everyday use, take
`wgrep` or ripgrep itself.

## Build it

This needs Blood 0.0.30, from the archives of its [releases](https://github.com/anomalyco/blood/releases).

```sh
./tables.sh
BLOOD_CPU=x86-64-v2 blood build --release --opt 2 -o bgrep_watered
./bgrep_watered 'fn \w+' src
```

`tables.sh` writes the list of file types and the tables of Unicode and of encodings into `src/made_*.blood`, from the files of the other two programs, because Blood can't put a file into
a program. The flags are those of `wgrep`, and the messages call the program `wgrep`, too. It is for Linux.

## Where what is

| Blood | Water |
|---|---|
| `src/app.blood` | `apps/wgrep/src/main.water` |
| `src/{args,encodings,glob,output,plan,regex,search,settings,types,walk}.blood` | `apps/wgrep/src/*.water`, file by file |
| `src/{bytes,cli,path,regex_engine,regex_needle,regex_sets,regex_syntax,regex_words}.blood` | the files of `std` with these names |
| `src/rt.blood`, `src/sys.blood` | what Water has by itself: work with texts, `Simd`, files, streams |

## How the languages were matched

| Water | Blood |
|---|---|
| `Int` stops at overflow, indexes are checked | the same, in all builds |
| a panic ends the program with 101 | a trap does |
| `build --release` runs LLVM with `-O2` | `--release --opt 2` |
| `Simd<U8, 16>`, and one instruction more (`pshufb`) if the processor has it | `simd<u8, 16>`, with `BLOOD_CPU=x86-64-v2`, where every processor has this instruction. That also allows a few others up to SSE 4.2. Without the variable, Blood builds for AVX2 |
| `cap Fs`, `Stdio` and `Env` | `needs { fs.Fs }` and `needs { std.sys.Env }`. `main` provides them |
| `T \| FsError` | `T fails { fs.FsError }` |
| `Scope` and tasks | `scope` and `fork` |
| `Chan`, `Atomic` | `std.sync.Channel`, `std.sync.Atomic` |
| a macro makes the code for the flags | a table with a small function for each flag |
| lists and texts are copied when two places keep them | `clone()` at the same places where ownership needs it, too, else a borrow |

Some things are different:

* Memory comes from Blood's heap, and the tasks run on its pool, which has one thread for each processor. With a larger `-j`, the other tasks wait for a free thread.
* There is no lockdown by the operating system. In Water it comes from the capabilities of `main`.
* A `linear` value can't be in two places. So with `--split-files`, the channels for the line numbers are in one list, and not in the parts of the file. The tasks get the number of
  the open file, and not the file.
* Blood has no sum of the 16 bytes of a vector in one instruction. `sum_of` uses a dot product with ones, in the count of line ends.
* `--sort modified` and `--sort accessed` compare times to the nanosecond.

## Left out

* `-P`, `--engine auto`, `--pre`, `-z`, `--json`, `--hyperlink-format`, `--generate` and `--help`. The program says so and ends with 2.
* The parts of `std` that `wgrep` does not call.
* The tests inside of the Water files. This takes their place: it runs random searches with both programs, and compares output, messages and exit code.

```sh
tests/compare.py ../wgrep/wgrep ./bgrep_watered --seconds 60
```

## License

[MIT](../../LICENSE), like the rest of the repository. What `wgrep` has from others is in here as well: the flags, the list of file types and the tables of Unicode. See its
[THIRD-PARTY.md](../wgrep/THIRD-PARTY.md), which a copy of this program needs, too.
