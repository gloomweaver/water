# wgrep

Searches for a pattern in files, and in all folders below. It is a port of [ripgrep](https://github.com/BurntSushi/ripgrep) by Andrew Gallant to Water, with the same flags and the same output.
Everything is written in Water, also the regular expressions and the rules of `.gitignore`. Only the engine for `-P`, which you can leave out, is in C.

```sh
wgrep 'fn \w+' src            # lines with a match, in all files of a folder
wgrep -i -t rust error         # ignore case, and only look at *.rs
wgrep -l TODO                  # only the names of the files
wgrep --files -g '*.md'        # the files that it would search
git log | wgrep -w fix         # what another program prints
```

What ignore files such as `.gitignore` name, hidden files and binary files are left out. `-u`, `-uu` and `-uuu` bring them back.

## Build it

`../../bootstrap.sh` makes the compiler. Then, in this folder:

```sh
../../target/bootstrap/water build --release -o wgrep
../../target/bootstrap/water test
```

## Flags

`wgrep -h` has a short list, and `wgrep --help` a long one. What ripgrep's guide says about them is true here as well.

* **`--generate`** prints the manual, or completions for bash, fish, zsh and PowerShell: `wgrep --generate man | man -l -`.
* **`--split-files`** is not in ripgrep: several threads search one large file, with the same output. It is faster and needs about a megabyte of memory for each thread, but uses more processor time.
* **Without effect:** `--debug`, `--trace` and `--dfa-size-limit`.
* **`-z` and `--pre`:** What the other program prints is in memory as a whole before it is searched. The path of a file that begins with `-` gets a `./` in front.

`RIPGREP_CONFIG_PATH` names a file with flags, as for ripgrep. `--no-config` ignores it.

### `-P`

The usual engine for patterns has no `(?=...)` and no `\1`, because they can take very long. `-P` uses [PCRE2](https://www.pcre.org) in its place, and `--engine auto` only for the
patterns that need it. As with ripgrep, this is a choice when building. PCRE2 is a library in C, and a program of its own has it:

```sh
../../target/bootstrap/water fetch
../../target/bootstrap/water build --bin wgrep_pcre2 --release -o wgrep
```

Without it, `-P` is an error.

## What it may do

[project.water](project.water) lists what the program can touch: files, the terminal, the environment, the clock and other programs. It has no network.

It starts another program only for these flags:

| Flag | Starts |
|---|---|
| `-z` | `gzip`, `bzip2`, `xz`, `lz4`, `brotli`, `zstd` or `uncompress`, by the ending of the file |
| `--pre` | the program that you name |
| `--hostname-bin` | the program that you name, for `{host}` in `--hyperlink-format` |

`project.water` allows any program, because nobody knows the names for the last two before. After it has read the flags, `wgrep` narrows this down to the programs above. What it starts is held
to the same rules, so **a script for `--pre` has no network either**.

`wgrep_pcre2` also has `Ffi.Unsafe`, for the code in C. That code could do anything to the memory of the program, and the limits inside the program do not bind it. The operating system still does: it could
read and write files and start programs, but has no network.

## How it works

| In `src/` | |
|---|---|
| `main`, `args`, `settings`, `plan` | the flags, and what they mean together |
| `walk`, `glob`, `types` | which files to search |
| `read`, `search`, `output`, `encodings` | one file: reading, finding lines and printing them |
| `programs` | other programs that unpack a file or turn it into text |
| `generate` | the help, the manual and the completions, from `docs/` |
| `regex` | picks the quickest way that gives the right answer, from what `std.regex` is made of |
| `pcre`, `with_pcre2` | what the search needs from PCRE2, and the program that has it |

The regular expressions are those of the standard library. `wgrep` uses the parts of `std.regex` directly, because it looks for lines and not for matches.

Folders are searched by several threads, and one file by one, unless you ask for more with `--split-files`.

## License

[MIT](../../LICENSE), like the rest of the repository. The list of file types, the help and the manual are from ripgrep, and the tables of Unicode in the standard library have a license of their own, like PCRE2: see [THIRD-PARTY.md](THIRD-PARTY.md).
