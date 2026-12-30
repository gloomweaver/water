# wgrep

Searches for a pattern in files, and in all folders below. It is a port of [ripgrep](https://github.com/BurntSushi/ripgrep) by Andrew Gallant to Water, with the same flags and the same output.
Everything is written in Water, also the regular expressions and the rules of `.gitignore`.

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

`wgrep --help` has a short list. What ripgrep's guide says about them is true here as well, except for these.

**Missing.** Each of these is an error:

* `-z`, `--pre`, `--pre-glob` and `--hostname-bin`, because `wgrep` starts no other programs
* `-P` and `--engine pcre2`
* `--generate`, for man pages and completions
* some encodings, such as `iso-2022-jp` and `x-user-defined`

**Without effect:** `--debug`, `--trace`, `--dfa-size-limit` and `--auto-hybrid-regex`.

**Different:** `gb18030` knows only characters of one and two bytes.

`RIPGREP_CONFIG_PATH` names a file with flags, as for ripgrep. `--no-config` ignores it.

## What it may do

[project.water](project.water) lists what the program can touch: files, the terminal, the environment, the clock, and its own exit code. It has no network and starts no programs.

## How it works

| In `src/` | |
|---|---|
| `main`, `args`, `settings`, `plan` | the flags, and what they mean together |
| `walk`, `glob`, `types` | which files to search |
| `search`, `output`, `encodings` | one file: reading, finding lines and printing them |
| `regex` | picks the quickest way that gives the right answer: |
| `needle` | a word that each match must have |
| `dfa` | a table that is made while searching, with one lookup for each byte |
| `groups` | all ways through the pattern at once, for groups and for words outside of ASCII |
| `syntax`, `ranges`, `nfa` | the pattern as a tree, and as an automaton |

Folders are searched by several threads, and one file always by one.

## License

[MIT](../../LICENSE), like the rest of the repository. The list of file types is from ripgrep, and the tables of Unicode have a license of their own: see [THIRD-PARTY.md](THIRD-PARTY.md).
