# Writing good Water code

Fourteen rules for code that is easy to follow and fast. Each one comes from a mistake or a gain in the code of this repository. `water fmt` and
`water lint` take care of the rest.

## Clear code

### 1. A name says what it holds

Before:

```water
fn cut(t: Str, n: Int) -> Str:
  let p = t.find(" ") ?? t.len()
  t[0..min(p, n)]
```

After:

```water
fn first_word(line: Str, longest: Int) -> Str:
  let space = line.find(" ") ?? line.len()
  line[0..min(space, longest)]
```

One letter is fine for a counter or for `x => x + 1`, where all uses are in sight. It is not for a parameter or a field.
Use the same name for the same thing everywhere, and never for two things.

### 2. One of several cases is an `enum`

Two flags have four combinations, and often one of them means nothing. A number has even more. Before:

```water
struct Search:
  quit: Bool = false  # A zero byte ends the search.
  convert: Bool = false  # After one, a single match is enough.
```

After:

```water
enum OnZero:
  Nothing
  Stop
  OneMore

fn goes_on(on_zero: OnZero, matches: Int) -> Bool:
  match on_zero:
    OnZero.Nothing -> true
    OnZero.Stop -> false
    OnZero.OneMore -> matches == 0
```

Name every case in the `match`, without `_`. Then the compiler shows each place that a new case has to change. With numbers and `mode < LIST`, it says nothing.

### 3. A field means one thing

Before, `count` is a number of steps, another state or a group, and only `kind` says which:

```water
struct State:
  kind: Int
  first: Int
  count: Int
```

After, each case has fields with names of their own:

```water
struct Step:
  first: Int
  count: Int
struct Split:
  first: Int
  otherwise: Int
struct Save:
  next: Int
  group: Int
type State = Step | Split | Save
```

A table in a hot loop may pack several things into one number. Then one function takes them apart, and nothing else knows how.

### 4. A function returns all of its result

Before, `-2` means "not sure", and how far it got is in a field that the caller has to know about:

```water
struct Finder:
  stop: Int = 0

  fn find(self: inout Self, text: Str) -> Int:
    for i in 0..text.len():
      return i if text[i] == 120
      if text[i] > 127:
        self.stop = i
        return -2
    -1
```

After, the type says what can happen, and nobody can forget a case:

```water
struct Unsure:
  at: Int

fn find(text: Str) -> Int | Unsure | None:
  for i in 0..text.len():
    return i if text[i] == 120
    return Unsure(at: i) if text[i] > 127
  None
```

### 5. A function does one thing

Split it where you would write a comment such as "now the rest", or where a variable is only used in one half. Variables that change together become a struct with functions and
tests of its own. A long condition becomes a function whose name says what it asks:

```water
struct Plan:
  before: Int
  after: Int
  first_only: Bool

# Where one match is enough, more would be read than needed.
fn may_read_ahead(plan: Plan) -> Bool:
  plan.before == 0 and plan.after == 0 and not plan.first_only
```

The function of `wgrep` that reads a file had 74 lines and about ten variables that depended on each other. Now it is a `Reader` and three short functions.

### 6. `true` and `false` have a label in a call

Nobody knows what `find(text, 0, true, false)` does.

```water
fn find(text: Str, from: Int, early: Bool, anchored: Bool) -> Int?:
  if early and anchored and from < text.len() then from else None

fn first(text: Str) -> Int?:
  find(text, 0, early: true, anchored: false)
```

### 7. A decision is made in one place

If two parts of a program decide the same thing, one of them gets it wrong sooner or later. `wgrep` wrote the line between two files in
two places, and one of them forgot it from time to time. Now both call one function. This is about decisions: two lines that only look alike can stay.

### 8. Compare values, not their text

```water
struct Entry:
  path: Str
  changed: Duration

fn by_time(files: [Entry]) -> [Entry]:
  files.sort_by (a, b) => a.changed < b.changed
```

With `"{a.changed}" < "{b.changed}"`, `10s` comes before `9s`. Text is for people: make it at the very end.

### 9. What may be missing is a `T?`

Before, the list is empty unless an option was given, and `job.ids[0]` stops the program:

```water
struct Job:
  path: Str
  ids: [Int] = []  # only with `--follow`
```

After, the compiler asks what happens without it:

```water
struct Job:
  path: Str
  device: Int? = None  # only with `--follow`

fn is_on(job: Job, device: Int) -> Bool:
  let own = job.device else:
    return true
  own == device
```

### 10. Handle the error that you expect, and pass on the others

```water
fn settings(path: Str, fs: cap Fs) -> Str | FsError:
  match fs.read(path):
    text: Str -> text
    FsError.NotFound -> ""
    e: FsError -> e
```

`fs.read(path).value_or("")` is shorter, but a file that may not be read then looks like one that is not there.

## Fast code

### 11. Measure first

`water run --profile` names the lines that take the time, and those that [copy the most](details.md#where-the-time-goes). Change one thing, check that the output is the same, and measure
again. If the gain is no larger than the difference between two runs, keep the simpler code.

### 12. Ask only for what you need

```water
import std.regex

fn errors(lines: [Str]) -> Int:
  lines.filter(line => re"error \d+".matches(line)).len()
```

`matches` is cheaper than `find`, and `find` is cheaper than `all`. The same goes for your own functions: answer the cheap question for everything, and the expensive one only for
what is left. `wgrep -o` takes less than half the time since it looks for the two ends of a match first, and for groups only if somebody wants them.

### 13. Take work and memory out of the inner loop

Before, each word makes the same start of the line again:

```water
fn report(path: Str, line: Int, words: [Str]) -> Str:
  var out = ""
  for word in words:
    out += "{path}:{line}:{word}\n"
  out
```

After:

```water
fn report(path: Str, line: Int, words: [Str]) -> Str:
  let start = "{path}:{line}:"
  var out = ""
  for word in words:
    out += start
    out += word
    out += "\n"
  out
```

* **A small struct, not a list,** for a result with two numbers, such as `Span(from: 3, to: 7)`. A list takes memory each time.
* **One list for all rounds:** `found.clear!()` at the start of a round keeps the memory of a small list for the next one. In a small loop, that is ten times as fast as a new list.

This and the start of the line made `wgrep -o` a quarter faster.

### 14. Change a value where it is

Before, each call copies the row with its whole list:

```water
struct Row:
  name: Str
  counts: [Int]

fn count(rows: inout [Row], i: Int):
  var row = rows[i]
  row.counts[0] += 1
  rows[i] = row
```

After, nothing is copied:

```water
struct Row:
  name: Str
  counts: [Int]

fn count(rows: inout [Row], i: Int):
  rows[i].counts[0] += 1
```

With 1,000 numbers in the list, that is about 200 times as fast. Editors show each hidden copy, and `water lint` warns about those in loops, see [copies](details.md#copies).

## Rarely worth it

* **`+%` in place of `+` for speed.** Without any checks, whole programs are mostly 0 to 2% faster. Use it where a number is meant to wrap around, or where a profile points at a sum.
* **Tricks against the check of an index.** LLVM already removes most of those that cost something.
* **`Simd` by hand.** `std.bytes` and `std.regex` already look at 16 bytes at once. `bytes.find` is twice as fast as a loop, even in lines of 80 characters.
* **`fs.map` for small files.** Several tasks that map files wait for each other. Read what is smaller than 1 MB.
