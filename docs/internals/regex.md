# The regex engine, step by step

A regular expression is turned into a table of numbers. The search then reads the text and makes one lookup in the table for each byte. This page explains what is in the table, with one small pattern, and when something
quicker than the table is used.

* [The files](#the-files)
* [The example](#the-example): `ab*c`
* [Step 1: the tree](#step-1-the-tree)
* [Step 2: the automaton](#step-2-the-automaton)
* [Step 3: the table](#step-3-the-table), and [what the negative numbers mean](#what-the-negative-numbers-mean)
* [Step 4: where the match starts](#step-4-where-the-match-starts)
* [Step 5: the groups](#step-5-the-groups)
* [Quick ways around the table](#quick-ways-around-the-table): [one fixed text](#one-fixed-text), [several texts](#several-texts), [four places at once](#four-places-at-once)
* [Which way is taken](#which-way-is-taken), in `std.regex` and in `wgrep`
* [What keeps the time low](#what-keeps-the-time-low)
* [When you change the engine](#when-you-change-the-engine), and [where to start reading](#where-to-start-reading)

How to use `std.regex` is in [the library](../library.md#regular-expressions-stdregex).

## The files

All are in `std/`, and their names end with `.water`.

| File | Has | Main names |
| --- | --- | --- |
| `regex` | what programs call, and the macro `re"..."` | `Regex`, `built`, `write`, `Plan` |
| `regex_syntax` | from the pattern to a tree | `read`, `Node` |
| `regex_engine` | the automaton, the table and the search | `build`, `Dfa`, `Matcher` |
| `regex_needle` | the search for one fixed text | `required`, `Needle` |
| `regex_words` | the search for several texts at once | `new`, `find` |
| `regex_sets` | sets of characters, and the tables of Unicode | `table`, `fold` |

`wgrep` uses the same engine, but chooses between the ways by itself, in `apps/wgrep/src/regex.water`.

## The example

The pattern is `ab*c`: an `a`, any number of `b`, a `c`. The text is `xxabbc`.

This program shows what the engine makes of a pattern. All numbers on this page come from it.

```water
import std.regex_engine as engine
import std.regex_syntax as syntax

const KINDS = ["STEP", "SPLIT", "PLACE", "SAVE", "MATCH"]

fn main(io: cap Stdio, env: cap Env) -> () | syntax.Bad | engine.TooBig:
  let p = syntax.read(env.args()[0], syntax.Flags())?
  let n = engine.build(p.tree, p.names.len(), 1000)?
  for i in 0..n.states.len():
    let s = n.states[i]
    io.print("state {i}: {KINDS[s.kind]} {s.first} {s.count}")
  for i in 0..n.steps.len():
    let s = n.steps[i]
    io.print("step {i}: bytes {s.lo} to {s.hi}, then state {s.to}")
  var d = engine.Dfa.new(n, false)
  let _ = d.start!(n, engine.FIRST, false)
  io.print("classes begin at {d.samples}")
  var row = 0
  while row < d.sets.len():
    for class in 0..d.width:
      let _ = d.entry!(n, row, class)
    io.print("row {row}, states {d.sets[row]}: {d.table[row * d.width..(row + 1) * d.width]}")
    row += 1
```

Save it as `table.water` and run `water run table.water 'ab*c'`. Try it with other patterns while you read.

## Step 1: the tree

**In:** the pattern. **Out:** a `Node`. **Start at** `read` and `choices` in `regex_syntax.water`.

| Kind | Is | In the example |
| --- | --- | --- |
| `TEXT` | a fixed text | `a`, `b`, `c` |
| `SET` | one character of a set, as `[a-z]` or `.` | |
| `LOOK` | only a place, as `^` or `\b` | |
| `REPEAT` | its child again and again, from `least` to `most` times. `most` is -1 if there is no limit | `b*` |
| `GROUP` | its child, and where it was | |
| `ALL` | its children, one after the other | the whole pattern |
| `ANY` | one of its children: `x\|y` | |

```
ALL
  TEXT a
  REPEAT least=0 most=-1
    TEXT b
  TEXT c
```

Flags such as `(?i)` are gone after this step. `(?i)a` is already a `SET` with `A` and `a`.

## Step 2: the automaton

**In:** the tree. **Out:** an `Nfa`. **Start at** `build` and `Builder.part` in `regex_engine.water`.

An automaton is a list of **states**. A state says what may come next. A search is always "in" some of them, and moves on with each byte.

There are five kinds of states. A `State` has two numbers, `first` and `count`, which mean something else for each kind:

| Kind | Does | `first` | `count` |
| --- | --- | --- | --- |
| `STEP` | reads one byte | the first of its steps | how many steps it has |
| `SPLIT` | goes two ways | the way to prefer | the other way |
| `PLACE` | goes on only at a certain place, as `\b` | the next state | which place |
| `SAVE` | remembers where the search is now | the next state | the number of what it remembers |
| `MATCH` | the end: this is a match | | |

Only `STEP` reads a byte. Its steps are in a list of their own. A `Step` says: for a byte from `lo` to `hi`, go to the state `to`.

This is `ab*c`. The numbers are the ones that the program prints:

```mermaid
flowchart TD
  s7["7 SPLIT<br/>the search begins here"] -->|"first"| s6["6 SAVE 0<br/>a match starts"]
  s7 -->|"or else"| s8["8 STEP<br/>any byte"]
  s8 --> s7
  s6 --> s5["5 STEP<br/>reads a"]
  s5 --> s3["3 SPLIT"]
  s3 -->|"first"| s4["4 STEP<br/>reads b"]
  s4 --> s3
  s3 -->|"or else"| s2["2 STEP<br/>reads c"]
  s2 --> s1["1 SAVE 1<br/>the match ends"]
  s1 --> s0["0 MATCH"]
```

* **The states 7 and 8** are added by `build`. They skip bytes in front of a match, so the search finds one anywhere in the text. If a pattern can only match at the start of the text, the search begins at 6 and there is nothing to skip.
* **The numbers run backwards**, because `part` makes each piece after the one that follows it. So it always knows where to go next.
* **Characters outside of ASCII** have more than one byte, so they become several `STEP`s in a row. `sequences` finds the ranges of bytes for a range of characters.

## Step 3: the table

**In:** the automaton and the text. **Out:** where the first match ends. **Start at** `Dfa.entry`, which fills in one number, and `Dfa.find`, which reads the table.

To follow several states for each byte would be slow. But always the same few combinations come up. So each combination gets a **row** in a table, and the row says which row comes next for which byte.

A table with 256 columns would be large. Most bytes do the same everywhere, so they share a column. A column is called a **class**. For `ab*c` there are six:

| Class | 0 | 1 | 2 | 3 | 4 | 5 |
| --- | --- | --- | --- | --- | --- | --- |
| Bytes | before `a` | `a` | `b` | `c` | after `c` | the end of the text |

This is the whole table. The first column lists the states of step 2. `SPLIT` and `SAVE` read nothing, so they are followed at once and not in the list:

| Row | States | before `a` | `a` | `b` | `c` | after `c` | end |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | none | -2 | -2 | -2 | -2 | -2 | -2 |
| 1 | 5, 8 | 6 | 12 | 6 | 6 | 6 | -2 |
| 2 | 4, 2, 5, 8 | 6 | 12 | 12 | 18 | 6 | -2 |
| 3 | 0, 5, 8 | -4 | -4 | -4 | -4 | -4 | -4 |

* **Row 1** is "nothing found yet", **row 2** is "an `a`, and maybe some `b`", **row 3** is "a `c` came, so this is a match".
* **A number from 0 on says where the next row begins.** All rows are one long list, and each has six numbers. So 6 is row 1, 12 is row 2 and 18 is row 3. This saves a multiplication for each byte.

Now the search for `ab*c` in `xxabbc`. It begins in row 1:

| Position | Byte | Row before | Number in the table | Row after |
| --- | --- | --- | --- | --- |
| 0 | `x` | 1 | 6 | 1 |
| 1 | `x` | 1 | 6 | 1 |
| 2 | `a` | 1 | 12 | 2 |
| 3 | `b` | 2 | 12 | 2 |
| 4 | `b` | 2 | 12 | 2 |
| 5 | `c` | 2 | 18 | 3 |
| 6 | the end | 3 | -4 | |

-4 means that a match ended before this byte. So the match ends at position 6.

The fast loop in `Dfa.find` is only this: get the class of the byte, get the number, and go on as long as it isn't negative. Everything else is behind this loop.

### What the negative numbers mean

| Number | Name | Means |
| --- | --- | --- |
| -1 | `UNKNOWN` | nobody needed this number so far. `entry` finds it out and writes it into the table |
| -2 | `DEAD` | no match can come any more. Stop |
| -3 | `QUIT` | the table cannot tell. The slow way has to look, see [step 5](#step-5-the-groups) |
| -4 and below | `MATCHED` | a match ended before this byte. The next row is `MATCHED - number` |

**Why "before this byte":** `entry` sees that a row has the state `MATCH` when it asks for the next byte. So a match is always reported one byte late. At the end of the text, the last class takes the place of this byte.

**Why there is a next row after a match:** it could become longer. For `ab*`, the table has a row with a -7:

| Row | States | before `a` | `a` | `b` | after `b` | end |
| --- | --- | --- | --- | --- | --- | --- |
| 2 | 3, 0, 4, 7 | -4 | -4 | -7 | -4 | -4 |

A match ended here, and with a `b` it goes on in row 3, because -4 - (-7) is 3. In all other columns it goes on in row 0, where nothing comes any more. This time it is the number of the row, and not the place where the row begins.

`find` remembers the last position with a match, and gives it back when the search ends. With `early`, it takes the first one. That is enough for the question whether there is a match at all.

**Why the order of the states counts:** of several matches from the same place, the first one in the pattern wins. The states in a row are in this order. When `entry` comes to `MATCH`, it drops all states behind it. In the row above those are 4 and 7, which look for a match that starts later.

**When it is -3:** with `(?u)`, `\b` is about the letters of all alphabets. Those have several bytes, and the table sees one. So next to a byte outside of ASCII, the answer is `QUIT`.

### What came before

`^` and `\b` also need the byte before. So there is not one row to begin with, but one for each kind of byte before: `FIRST` (there is none), `NEWLINE`, `RETURN`, `WORD`, `OTHER` and `FOREIGN` (not ASCII). They are in `starts`.
For a pattern without such places, as `ab*c`, all six are row 1.

If a `PLACE` comes next, `settled` leaves the row open and adds `OPEN` to the kind of the byte before. `entry` decides it when it knows the next byte.

## Step 4: where the match starts

The table says where a match ends, but not where it starts. Each row stands for several possible starts at once.

So there is a second automaton for the same pattern, which reads backwards: `build_back`. The search begins at the end that it knows, goes back, and takes the longest match. **Start at** `Dfa.find_back`.

For `xxabbc` it begins at 6, reads `c`, `b`, `b`, `a` and stops at 2. So the match goes from 2 to 6.

## Step 5: the groups

For `(\w+)=(\d+)`, a program also wants to know where each group is. A table cannot say that, because the place is not in it. So the automaton itself is followed once more, but only inside of the match.

| Function | Where | Used for |
| --- | --- | --- |
| `Plan.follow` | `regex.water` | short matches. It tries one way after the other, and never comes to the same state at the same place twice |
| `Matcher.find` | `regex_engine.water` | everything else. It follows all ways at the same time |

`Matcher` is the slow way that always works. Its `Threads` are the states at one position, and each has its own list of what the `SAVE`s remembered. It also takes over when a table says `QUIT`.

## Quick ways around the table

The table needs a look at each byte. Often there is something quicker.

### One fixed text

Every match of `foo.*bar` has `foo` and `bar` in it. So it is enough to look for the rarer one. Where it isn't, there is no match. Such a text is called a **needle**.

* **`required`** finds the needles in the tree. `commonness` says how often a byte is in usual text, and the needle with the lowest `cost` wins. For `foo.*bar` that is `bar`.
* **`Needle.find`** compares 16 places with one instruction (`Simd`). It looks at the two rarest bytes of the needle first, and compares the rest only where both fit.

A needle is a list of numbers, one for each byte. A number can stand for more than one byte:

| Number | Fits |
| --- | --- |
| 102 | `f` |
| 102 + `FOLD` | `f` and `F` |
| 48 + 9 × `WIDE` | `0` and the 9 bytes after it, so each digit |

So `(?i)foo` has the needle 358, 367, 367, and `\d{4}-\d\d` still has a needle, although only the `-` in it is fixed.

### Several texts

Every match of `foo|bar|quux` has one of three texts in it. `regex_words.water` looks for all of them at once. Others call this method Teddy.

The texts are in eight groups. The search looks at up to three bytes of each text. For each of the three it has small tables that say which groups have such a byte there, and it looks up 16 places with one instruction. Where a group is left after all three, its texts are compared in full.

If that happens too often, the search gives up with `CROWDED`, and the table takes over.

### Four places at once

A lookup has to wait for the one before, because it needs its row. The processor could do more in this time. So `Dfa.find_line` goes through the text at four places, and makes four lookups side by side.

This works only if a match never goes over the end of a line, because each of the four places begins where a line starts. `wgrep` uses it. `std.regex` does not.

| Function | Does |
| --- | --- |
| `find_line` | decides: if the last match was near, it takes the plain `find`, else `find_far` |
| `find_far` | cuts the next part of the text into four pieces of about 1,024 bytes |
| `four` | the loop. It stops when one of the four has a match or cannot go on |
| `quiet` | reads the rest of each piece alone, in order, so that the first match in the text wins |

## Which way is taken

### In `std.regex`

Most of the work is done before the search. `write` puts everything into one text, `Regex.code`: the needle, the tables, the automaton for the groups. For `re"..."` this happens in the compiler, and the program only contains the result. `regex.compile` does the same while the program runs.

`write` makes the whole table at once if it is small: up to 1,000 states (`TABLED`) and 8,192 numbers (`ENTRIES`), and no Unicode words. In this table a number has two bytes and no sign. So 0 means `DEAD` there, and `HIT` is added for a match. `ends` and `starts` read it.

If it is too large, `code` has the automaton instead. Then a `Dfa` makes its rows while it searches, one number at a time.

```mermaid
flowchart TD
  q1{"is there a needle, and the text<br/>has 256 bytes or more?"} -->|"yes"| n["look for the needle.<br/>Nowhere: no match"]
  n --> q2{"is it the whole<br/>pattern?"}
  q2 -->|"yes"| done["this is the match"]
  q2 -->|"no"| q3
  q1 -->|"no"| q3{"is the table<br/>in the code?"}
  q3 -->|"yes"| e["ends, then starts"]
  q3 -->|"no"| f["Dfa.find,<br/>then find_back"]
  f -->|"QUIT"| m["Matcher.find"]
  e --> g{"does somebody<br/>want groups?"}
  f --> g
  g -->|"yes"| h["follow or Matcher,<br/>inside of the match"]
```

This is `Plan.one`. If each match begins with the needle (`LEADS`), the table starts there and not at the beginning.

| Pattern | Table | Needle |
| --- | --- | --- |
| `ab*c` | 4 rows, 6 classes | `c` |
| `foo` | not used in long texts: the needle is the pattern | `foo` |
| `foo.*bar` | 28 rows, 26 classes | `bar` |
| `foo\|bar\|quux` | 10 rows, 16 classes | all three |
| `\w+` | 4 rows, 10 classes | none |
| `(?u)\w+` | made while searching: 322 states | none |
| `(?u)\bfoo\b` | made while searching, because of Unicode words | `foo` |

### In `wgrep`

`wgrep` wants lines. It asks first whether a line has a match, and only then where. **Start at** `Regex.line` in `apps/wgrep/src/regex.water`.

| If the pattern ... | `line` uses |
| --- | --- |
| is a fixed word with `-w` (`whole`) | `word_line`: the needle, then a look at the bytes around it |
| has one needle | `Needle.find`, then the line around it |
| has several, and they are worth it (`many`) | `words.find` |
| has up to 12 needles (`MANY`) | `first`: each needle on its own |
| has none | `Dfa.find_line`, at four places |

If the needle alone is a match (`sure`), the line is done. Else `matches` runs the table over this one line.

`groups` and `span` say where the matches in a line are, for example for colors. They ask the table whether there is one, and then `Matcher` where it is. `count` only counts lines. If the program was built with PCRE2 and gets `-P`, PCRE2 does all of this instead.

`from_tree` decides most of it, once for each pattern. A `Work` is what one task keeps between searches, such as its table. Tasks don't share it, so they don't need a lock.

## What keeps the time low

A pattern can come from a stranger, so no search may take forever. These are the limits:

* **The automaton** has at most 20,000 states (`STATES`) in `std.regex`. Else there is an error before the search begins.
* **The table** has about 4,000 rows at most (`Dfa.most`) while searching. When it is full, `reset` empties it, and the search goes on at the same place.
* **Many matches in one text:** after each match, the search may go on for a longer one, in vain. For `.*;|a` and a text of many `a`, that would be the whole rest of the text each time. `Dead` remembers, for every 64th byte, from which states no match came. The next search stops there.
  If the table was full once, this may not be enough. Then `all_dead` finds it out for the whole text at once, from the end to the start.
* **Nothing twice:** no search comes to the same state at the same place twice, also where it tries one way after the other. `(?=...)` and `\1` would break this, so they don't exist.

## When you change the engine

1. Run `water run compiler/embed.water` and build the compiler again, because it has `std/` inside.
2. `tests/run/regex.water` and `tests/run/regex_words.water` have the tests of `std.regex`. They belong to the part `programs`.
3. `water test apps/wgrep/src/regex.water` tests how `wgrep` uses it, also the four places at once.

A new number for the table has to be negative, or the fast loops take it for a row. If it can end up in `Regex.code`, `write` has to translate it.

A change in `Dfa.find` often needs the same change in `ends`, which is the same loop for the other table. The same goes for `find_back` and `starts`.

## Where to start reading

| If you see ... | Open | At |
| --- | --- | --- |
| a pattern that should be an error, or should not | `regex_syntax.water` | `choices`, `atom`, `escape` |
| new syntax in patterns | `regex_syntax.water` | `atom`, `group` |
| a class or property of Unicode | `regex_sets.water` | `property`, `fold` |
| a match that is not found | `regex_needle.water`, `regex_engine.water` | `required`, `entry` |
| a match that is too short or too long | `regex_engine.water` | `choice`, `entry`, where `MATCH` is |
| a match that starts at the wrong place | `regex_engine.water` | `build_back`, `find_back` |
| `^`, `$`, `\b` at the wrong place | `regex_engine.water` | `Nfa.holds`, `holds`, `holds_back`. All three must agree |
| a wrong group | `regex.water`, `regex_engine.water` | `Plan.follow`, `Matcher.follow` |
| an error of `re"..."` in the compiler | `regex.water` | `macro re` |
| a slow search | `regex.water`, or `regex.water` of `wgrep` | `Plan.one`, or `Regex.line` |
| a slow search with many matches | `regex_engine.water` | `Dead`, `all_dead` |
