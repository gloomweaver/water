# `wgrep`, from the command to the printed line

`wgrep` is the largest Water program outside of the compiler. This page follows one search through it: from the words on the command line to the line on the screen. It says which function does what, so that you know where to change something.

* [The example](#the-example)
* [The files](#the-files)
* [The whole way](#the-whole-way)
* [Step 1: the flags](#step-1-the-flags)
* [Step 2: the plan](#step-2-the-plan)
* [Step 3: who searches what](#step-3-who-searches-what)
* [Step 4: which files](#step-4-which-files)
* [Step 5: reading a file](#step-5-reading-a-file)
* [Step 6: finding lines](#step-6-finding-lines)
* [Step 7: writing a line](#step-7-writing-a-line)
* [Step 8: printing](#step-8-printing)
* [Special ways](#special-ways): [binary files](#binary-files), [one large file](#one-large-file-for-several-tasks), [PCRE2](#pcre2), [other programs](#other-programs)
* [When you change `wgrep`](#when-you-change-wgrep), and [where to start reading](#where-to-start-reading)

[Its README](../../apps/wgrep/README.md) says how to build and use it. How a pattern is found in a text is on [the page about the regex engine](regex.md).

## The example

A folder `demo` has four files:

| File | Text |
| --- | --- |
| `demo/a.txt` | `one`, `xxabbc` |
| `demo/sub/b.txt` | `ac, ac`, `nothing` |
| `demo/old.log` | `abc` |
| `demo/.ignore` | `*.log` |

```sh
wgrep -n 'ab*c' demo
```

```
demo/sub/b.txt:1:ac, ac
demo/a.txt:2:xxabbc
```

`old.log` is left out, because `.ignore` says so. The two files can come in any order, because several tasks search.

## The files

All are in `apps/wgrep/src/`.

| File | Does |
| --- | --- |
| `args` | the flags, and what each of them sets |
| `settings` | everything that is decided before the search, from the flags, the environment and the terminal |
| `plan` | the result of that: the `Plan`. Also the pattern, colors and links |
| `main` | tasks, folders, reading files, printing |
| `walk` | what is in a folder, and which of it is searched |
| `glob`, `types` | `*.log`, and types such as `rust` |
| `search` | goes through the text of one file |
| `regex` | finds the next line with a match |
| `output` | makes the text that is printed |
| `encodings` | texts that are not UTF-8 |
| `programs`, `pcre`, `with_pcre2` | other programs, and PCRE2 |
| `generate` | the help, the manual, completions for shells |

## The whole way

```mermaid
flowchart TD
  run["run, in main"] --> read["settings.read_args:<br/>words to Args"]
  read --> settle["settings.settle:<br/>Args to Plan"]
  settle --> once["at_once: starts<br/>the tasks"]
  once --> work["work: one task.<br/>Takes a folder"]
  work --> walk["walk.open, walk.choose:<br/>which files"]
  walk --> one["one: a single file"]
  one --> file["file: reads it<br/>part by part"]
  file --> step["Search.step:<br/>lines with a match"]
  step --> show["Output.show:<br/>adds the line to a text"]
  show --> flush["flush: prints<br/>the text"]
  flush --> work
```

Five things are passed from function to function. Most functions have them as parameters with these names:

| Name | Is | Belongs to |
| --- | --- | --- |
| `p` | the `Plan`: what was asked for. It never changes during the search | all tasks |
| `sh` | `Shared`: the channel with work, and what was found so far | all tasks |
| `me` | the `Worker`: its output and the ignore files that it read | one task |
| `w` | `regex.Work`: what the regex engine keeps, such as its table | one task |
| `s` | the `Search`: how far it is, and the number of the line | one file |

## Step 1: the flags

**In:** the words. **Out:** an `Args`. **Start at** `command Args` in `args.water`.

`command` is a macro of `std.cli`. Each line describes one flag, and the macro makes the struct and its `parse`:

| A line with | Means |
| --- | --- |
| `flag only_matching 'o': Bool` | `-o` and `--only-matching` set `only_matching` |
| `flag trim no: Bool` | also `--no-trim` |
| `flag max_count 'm' by number: Int = -1` | it has a value, which the function `number` reads |
| `on text 'a':` and a block | runs the block. This is for flags that change more than one thing |

In the block, the last flag wins: `-w` sets `whole_word` and takes `whole_line` back.

`read_args` also reads the file that `RIPGREP_CONFIG_PATH` names. Its flags come first, so those on the command line win.

`-n` sets `line_number`. `ab*c` and `demo` have no flag, so they are in `rest`.

## Step 2: the plan

**In:** the `Args`. **Out:** a `Plan`. **Start at** `settle` in `settings.water`.

Flags depend on each other and on what the program is connected to. All of this is decided here, once. Later steps only ask the plan.

* **The pattern.** `plan.pattern` puts several patterns together with `|`, adds what `-w`, `-x`, `-i` and `-F` mean, and builds the `regex.Regex`.
* **The paths.** Without one, it is the input if something is connected to it, and else the current folder.
* **What is printed.** In a terminal there are colors, line numbers and the path above its lines. If the output goes to a file or another program, there are none.
* **The quick ways.** Some fields say that a simpler way is enough:

| Field | True if | Then |
| --- | --- | --- |
| `simple` | the line is printed as it is | `show` takes the shortest way |
| `spans` | it matters where in the line the matches are, as for colors | only then somebody looks for that |
| `tally` | only the number of lines is wanted | `Regex.count` does everything |
| `map` | the command names up to ten paths, all of them files | the file is mapped into memory, and not read. Not on macOS |
| `quit_early` | `-q`, without statistics | the first match ends the program |
| `slow` | `-P`, `--passthru` or `--null-data` | each line is looked at alone |
| `multi` | a match can go over several lines (`-U`) | the file is read as a whole |

In the example, `simple` is true: the lines have a path and a number, and no colors.

## Step 3: who searches what

**Start at** `run`, `at_once` and `work` in `main.water`.

| If | Then |
| --- | --- |
| `--sort` | `sorted`: one task makes a list of all files first. By path and not reversed, it takes the next row |
| one file, or `-j1`, or `--sort path` | `in_order`: one task, folder by folder |
| everything else | `at_once`: a task for each core, 12 at most |

With several tasks, each has a list of its own. What is in it is a `Batch`: a folder, or up to 16 files of one folder.

```mermaid
flowchart TD
  own["take the last batch<br/>of my list"] -->|"my list is empty"| wait["wait for one<br/>from the channel"]
  own --> do["search it. New folders<br/>go to my list"]
  wait --> do
  do --> idle{"is another<br/>task idle?"}
  idle -->|"yes"| give["send it a batch<br/>over the channel"]
  idle -->|"no"| own
  give --> own
```

So tasks talk to each other only when one of them has nothing to do. A task gives away the first batch of its list. This one is nearest to the top, so it is probably the largest.

`pending` counts the batches that are not finished. The task that brings it to zero closes the channel, and so all others end.

## Step 4: which files

**In:** a `walk.Job`, which is a folder. **Out:** a `Visit` with the files and folders in it that are wanted. **Start at** `decide` in `walk.water`.

1. **`open`** lists the folder and notes which ignore files it has.
2. **`Chain.go`** reads them. A `Chain` has one `Level` for each folder from the root down to this one. The next folder mostly has the same ones above it, so they are kept.
3. **`choose`** asks `decide` for each name.

`decide` asks in this order, until one has an answer:

| | Asks | From |
| --- | --- | --- |
| 1 | `-g` and `--iglob` | `globs` |
| 2 | the ignore files: `.rgignore` of all folders, then `.ignore`, `.gitignore` and `.git/info/exclude`. For each of them, the folder that is nearest comes first | `chain.used` |
| 3 | git's rules for all repositories of this user | `user` |
| 4 | `--ignore-file`, the last one first | `more` |
| 5 | `-t` and `-T`. They are also asked if an ignore file says that a file stays | `types` |

If nobody has an answer, a name with a dot in front is left out, unless there is `--hidden`.

For `demo/old.log`, the rule `*.log` of `demo/.ignore` answers with `Ignore`. `wgrep --files demo` shows what is left.

In `glob.water`, a list of rules is a `Rules`. Many rules compare only a whole name or its end. `by_last` sorts these by their last byte, so a name is compared with a few rules and not with all.

## Step 5: reading a file

**In:** a path. **Out:** calls of `Search.step`, each with whole lines. **Start at** `opened` and `file` in `main.water`.

`opened` decides how to get the text. Normally, `file` reads it part by part:

* The first read is up to 64 KB (`PART`). Most files fit into that, and are searched as a whole.
* If there is more, it mostly goes on up to 1 MB (`WHOLE`) before the search begins.
* A larger file goes through memory in pieces. Each piece is cut behind its last line end. What follows is kept, and the next piece is read behind it.
* `Search.roll` moves everything that counts from the start of the text, and keeps lines that `-B` may still want to print.

The memory for the text belongs to the task, which uses it for one file after the other.

Some files are needed as a whole: with `-U`, or if they have another encoding. Then `search.all_of` searches them. `encodings.is_coded` looks at the first bytes for that.

## Step 6: finding lines

**In:** whole lines. **Out:** calls of `Output.show`. **Start at** `Search.step` in `search.water`.

`step` takes one of four ways:

| Function | For | Does |
| --- | --- | --- |
| `quickly` | nearly everything | goes from one line with a match to the next, and does not look at the lines between them one by one |
| `tally` | `-c` | only counts |
| `slowly` | `slow` in the plan | goes line by line |
| `over_lines` | `multi` in the plan | a match can have several lines |

`quickly` asks `Regex.line` for the next line with a match. It gets a `Span`, which is where the line starts and ends. For `demo/a.txt`, that is 4 to 10.

Then it calls these:

* **`lines_after`** and **`lines_before`** print the lines around a match, for `-A`, `-B` and `-C`.
* **`found`** counts the line and hands it to the output. If it returns false, the search in this file ends.

With `-v` it is the other way round: everything between two matches is found.

**Line numbers** are not counted line by line. `count_lines` counts all line ends between the last match and this one at once, and only if numbers are printed.

| Field of `Search` | Says |
| --- | --- |
| `at` | from where to search next |
| `seen` | up to where lines were printed or passed over |
| `number`, `counted` | the number of the line at `counted` |
| `left` | how many lines are still to print after the last match |
| `base` | where the text at hand starts in the file |
| `count`, `matched` | what was found |

All places count from the start of the text at hand, and not of the file. To get the place in the file, add `base`.

## Step 7: writing a line

**In:** a line. **Out:** more text in `Output.text`. **Start at** `show` in `output.water`.

`show` only adds to a text in memory. It prints nothing.

1. `first` writes what comes before the first line of a file: the path, if it stands above, and the line between two files.
2. If the plan says `simple`, the path, the number and the line are added in one go. This is the case in the example: `demo/a.txt:2:xxabbc`.
3. Else it needs to know where the matches are. `Search.found` called `find` for that before. Now `before` writes path, number, column and offset, and `marked` the line with its matches.

| For | Look at |
| --- | --- |
| `-o`, `--vimgrep` | the end of `show` |
| `-r` | `find` and `replace` |
| colors | `marked`, `painted` |
| `-M` | `long` |
| `--json` | `json_line` |
| `-l`, `-c` | `line_for`, which `search.finish` calls at the end of a file |

Colors and links are added with `mark`. It counts their bytes, because `--stats` leaves them out.

## Step 8: printing

**Start at** `flush` in `main.water`.

A task prints when its text is longer than 64 KB (`ENOUGH`) or when it is done. If the path stands above the lines, or with `--line-buffered`, it prints after each file. So many small files need only one call of the system. If there is only one task, it also prints in the middle of a large file.

Two tasks must not print at the same time. For this there is a channel with one number in it, `turn`. Who takes the number may print, and puts it back afterwards. So all lines of a file stay together.

If nobody reads the output any more, as with `| head`, `stop` is set and all tasks end.

At the end, `run` returns the code for the shell:

| Code | Means |
| --- | --- |
| 0 | there was a match |
| 1 | there was none |
| 2 | something went wrong, such as a file that cannot be read. With `-q`, a match counts more |

## Special ways

### Binary files

A zero byte means that a file is not a text. What happens then depends on how the file was found:

| The file | After a zero |
| --- | --- |
| was named on the command line | the search goes on to the next match, and prints `binary file matches` |
| was found in a folder | the search ends |
| with `-a` | nothing. Zeros are text |

`search.start` decides this, `zero_in` looks for the zero, and `Output.binary` writes the message.

### One large file for several tasks

Only with `--split-files`, and from 4 MB on. **Start at** `in_parts` and `split` in `main.water`.

The file is cut every 960 KB. A line belongs to the part in which it begins. Each task reads a part, searches it with its own `Search` and `Output`, and sends both over a channel. `split` puts them in order with `join`.

Nobody knows the number of the first line in a part before the parts in front of it are counted. So each part has a channel to the next one, which carries this number.

### PCRE2

`-P` needs a library in C, so it is a second program: `with_pcre2.water`. Both have the same `start`. What differs is the capability `pcre.Pcre` that they give it:

* `main.water` passes `Missing`. It answers that there is no PCRE2.
* `with_pcre2.water` passes `Linked`, which calls the library.

So the usual program has no C code from there, and no right to call any.

### Other programs

`-z` and `--pre` start a program and search what it prints. **Start at** `command` and `text_of` in `programs.water`.

`run` limits `Proc` right after it has read the flags: from there on, only the programs for unpacking and the ones that the user named can be started.

## When you change `wgrep`

```sh
cd apps/wgrep
../../target/bootstrap/water test                      # all tests of wgrep
../../target/bootstrap/water test src/args.water       # those of one file
../../target/bootstrap/water build --release -o wgrep
```

Most files have tests at their end. The ones in `main.water` run the whole program with files that exist only in the test.

**A new flag** needs these:

1. A line in `command Args` in `args.water`.
2. An entry in `src/docs/flags.txt`. The help, the manual and most completions are made from it. Only `complete.zsh` is written by hand.
3. If it depends on other flags: a field in `Plan`, set in `settle`.
4. The place that asks for it. `p.a.name` is the flag, `p.name` what the plan made of it.

If the new flag needs more than the line as it is, `simple`, `tally` or `split` may have to be false with it. Otherwise the quick way ignores the flag.

## Where to start reading

| If you see ... | Open | At |
| --- | --- | --- |
| a flag that does the wrong thing | `args.water`, `settings.water` | `command Args`, `settle` |
| an error about a flag | `args.water` | `parse` |
| an error about a pattern | `plan.water` | `by_own` |
| the wrong lines | `regex.water`, `search.water` | `line`, `quickly` |
| a wrong line number | `search.water` | `count_lines`, `roll` |
| wrong lines around a match, `--` at the wrong place | `search.water` | `lines_before`, `lines_after`, `gap` |
| something wrong only in large files | `main.water`, `search.water` | `file`, `roll` |
| something wrong only with several tasks | `main.water` | `work`, `flush` |
| a file that should be left out, or should not | `walk.water`, `glob.water` | `decide`, `fits` |
| wrong colors, separators or columns | `output.water` | `show`, `before`, `painted` |
| wrong `--json` | `output.water` | `json_line`, `json_end` |
| wrong numbers of `--stats` | `search.water`, `main.water` | `finish`, `summary` |
| strange letters | `encodings.water` | `decoded` |
| the help or a completion | `generate.water`, `docs/flags.txt` | `filled` |
