# Guide

This is for reading from top to bottom, with a terminal next to it. It ends with a small program that has two files, a file to read, and tests. You should
have written programs before, in any language. [syntax.md](syntax.md) describes everything exactly.

## A project

[Install Water](../README.md#install), then:

```sh
water init minutes
cd minutes
water run
```

```
Hello, world!
```

`main.water` has the program and a test for it:

```water
fn greeting(name: Str) -> Str:
  "Hello, {name}!"

fn main(io: cap Stdio):
  io.print(greeting("world"))

test "greets by name":
  assert(greeting("Ada") == "Hello, Ada!")
```

* A `:` at the end of a line opens a block, and the block is indented. Only spaces count, no tabs.
* The value of a function is its last line. `return` is for leaving earlier.
* `{name}` puts a value into a text.
* `main` can print because it asks for `cap Stdio`. More on that [below](#capabilities).

`water test` runs the test. For the examples that follow, make a file `try.water` next to it, and run it with `water run try.water`.

## Variables and numbers

```water
fn main(io: cap Stdio):
  let price = 250
  var count = 1
  count += 2
  io.print("{price * count}")
  io.print("{7 / 2} {7 % 2} {7.0 / 2.0}")
  io.print("{F64(price) / 100.0} {Int(3.9)}")
```

```
750
3 1 3.5
2.5 3
```

* `let` never changes, `var` can. The compiler finds out the type. `let price: Int = 250` says it.
* `Int` has 64 bits, and so has the float `F64`. There are smaller ones too, such as `U8` for a byte.
* Numbers are never converted by themselves: `1 + 2.0` is an error. `F64(n)` and `Int(x)` convert.
* **A result that does not fit stops the program**, and so does a number that is too large for a smaller type, or a division by zero:

```water
fn main(io: cap Stdio):
  var small: U8 = 250
  for _ in 0..3:
    small += 2
    io.print("{small}")
```

```
252
254
main.water:4:5: panic: 254 + 2 does not fit in `U8`
```

If that can happen, `add`, `sub` and `mul` give an error instead. `+%`, `-%`, `*%` and `U8.wrap(x)` wrap around, which hashes and random numbers
need:

```water
fn main(io: cap Stdio):
  let small: U8 = 250
  let sum = small.add(6) else(e):
    io.print("{e.msg}")
    io.print("{small +% 6} {U8.wrap(300)}")
    return
  io.print("{sum}")
```

```
250 + 6 does not fit
0 44
```

## Texts

```water
fn main(io: cap Stdio):
  let line = "  tea, 250 "
  let parts = line.split(",")
  io.print("{parts.len()} parts, the first is '{parts[0].trim()}'")
  io.print("tea" + "pot")
  io.print("{"tea".contains("e")} {"tea"[0..2]} {"é".len()}")
```

```
2 parts, the first is 'tea'
teapot
true te 2
```

* Any expression can stand between `{` and `}`, also one with quotes. `{{` is a brace.
* A `Str` is a row of bytes, so `len()` counts bytes, and `é` has two of them.
* `+` joins texts only. For anything else, use `"{x}"` or `str(x)`.

## Lists and maps

```water
fn main(io: cap Stdio):
  var names = ["Mo", "Ada"]
  names.push!("Bo")
  io.print("{names.sort()} {names.len()} {names[0]}")
  io.print("{names.map(name => name.len())} {names.filter(name => name.len() > 2)}")

  var ages = Map<Str, Int>()
  ages.set!("Ada", 36)
  ages["Ada"] += 1
  io.print("{ages["Ada"]} {ages.has("Bo")}")
```

```
["Ada", "Bo", "Mo"] 3 Mo
[2, 3, 2] ["Ada"]
37 false
```

* A `!` after the name means that the call changes the variable, so that has to be a `var`. `sort` has none: it gives a new list.
* The type of a list of texts is `[Str]`.
* `name => name.len()` is a short function. With two parameters it is `(a, b) => a + b`.
* `names[7]` and `ages["Bo"]` stop the program here, because there is nothing at that place. `names.get(7)` and `ages.get("Bo")` do not, see
  [below](#values-that-can-be-missing).
* `names[1..]` is the list from place 1 to the end, `names.last()` is the last item or `None`, and `names.append!(others)` adds all items of another list. `["Ada", ..names, "Bo"]` is a new list with all of `names` in it.

[library.md](library.md) has all functions of texts, lists and maps.

## Choosing and repeating

```water
fn size(n: Int) -> Str:
  if n > 10:
    "big"
  else if n > 5:
    "medium"
  else:
    "small"

fn day(n: Int) -> Str:
  match n:
    1 -> "Monday"
    6 | 7 -> "weekend"
    _ -> "some day"

fn main(io: cap Stdio):
  for n in 5..8:
    io.print("{n}: {size(n)}, {day(n)}")
  for word in ["a", "b"]:
    io.print(word)

  var n = 100
  while n > 10:
    n = n / 2
    continue if n % 2 == 0
    io.print("{n} is odd")
  io.print(if n < 10 then "done" else "not yet")
```

```
5: small, some day
6: medium, weekend
7: medium, weekend
a
b
25 is odd
done
```

When something is one of a few things, give them names with `enum`:

```water
enum Size:
  Small
  Medium
  Large

fn price(s: Size) -> Int:
  match s:
    Size.Small -> 3
    Size.Medium -> 4
    Size.Large -> 5

fn main(io: cap Stdio):
  let s = Size.Medium
  io.print("{s} costs {price(s)}")
```

```
Size.Medium costs 4
```

* `if` and `match` have a value. On one line it is `if c then a else b`, always with `else`.
* A `match` has to cover everything. `_` is for the rest. Without `_`, a name that you add to an `enum` later is an error in every `match` that forgets it.
* `5..8` ends before 8, and `5..=8` includes it.
* `return`, `break` and `continue` can have an `if` behind them. This is the only short form: `if c: return` on one line is an error.
* A condition is a `Bool`. A number or a list is not one, so write `xs.len() > 0`. The words are `and`, `or` and `not`.

## Structs

```water
struct Item:
  name: Str
  cents: Int
  count: Int = 1

  fn total(self) -> Int:
    self.cents * self.count

  fn add(self: inout Self, n: Int):
    self.count += n

fn main(io: cap Stdio):
  var tea = Item(name: "tea", cents: 250)
  tea.add!(2)
  io.print("{tea.name}: {tea.total()}")
  io.print("{tea}")
```

```
tea: 750
Item(name: "tea", cents: 250, count: 3)
```

* Make a struct with the names of its fields. A field with a value behind `=` can be left out.
* A method has `self` first. One that changes the struct says `self: inout Self`, and is called with `!`.
* Every struct can be printed and compared with `==`.
* A function with a sign as its name, such as `fn +(self, b: Vec) -> Vec`, says what `a + b` means for a struct. So do `-`, `*` and `/`, see [syntax.md](syntax.md#operators-of-a-struct).

Two numbers that mean different things can have types of their own, so that nobody mixes them up:

```water
type UserId = new Int
type OrderId = new Int

fn load(id: UserId) -> Str:
  "user {id.value}"

fn main(io: cap Stdio):
  io.print(load(UserId(7)))
```

```
user 7
```

* `load(7)` and `load(OrderId(7))` are errors. `id.value` is the number inside.
* It costs nothing when the program runs. [syntax.md](syntax.md#types-of-your-own-from-others) says what works with such a type.

## Copies

A variable has its value for itself. Nothing else can change it, also not through another variable:

```water
fn add_all(xs: inout [Int], more: [Int]):
  for x in more:
    xs.push!(x)

fn main(io: cap Stdio):
  var a = [1]
  var b = a
  b.push!(2)
  io.print("{a} {b}")

  add_all(a!, b)
  io.print("{a}")
```

```
[1] [1, 2]
[1, 1, 2]
```

* A parameter can only be read. With `inout`, the function changes the variable of its caller, and the call shows that with `!`.
* A function that wants to keep a value takes it with `sink`. Then nothing has to be copied, and the caller cannot use the variable any more:

```water
fn finish(words: sink [Str]) -> Str:
  var all = words
  all.push!("end")
  all.join(" ")

fn main(io: cap Stdio):
  let words = ["the"]
  io.print(finish(words))
  io.print("{words}")
```

```
try.water:9:14: error[E107]: `words` was passed to a `sink` parameter at 8:19, so it has no value here
    io.print("{words}")
               ^
```

You rarely need `sink`. It is for making large values without copies. An editor shows `copy` where Water copies a value, and
[details.md](details.md#copies) says when it does.

Memory is freed when the variable that has it goes away. There is nothing to free by hand, and no garbage collector.

## Values that can be missing

There is no null. `Str?` is a `Str` or `None`, and the compiler makes you look before you use it.

```water
fn main(io: cap Stdio):
  let names = ["Ada", "Bo"]
  io.print(names.get(5) ?? "nobody")

  let first = names.get(0)
  if first is Str:
    io.print("first: {first}")

  let third = names.get(2) else:
    io.print("only {names.len()} names")
    return
  io.print("third: {third}")
```

```
nobody
first: Ada
only 2 names
```

* `??` gives a value for the case that there is none.
* After `first is Str`, `first` is a `Str` in that block.
* `else:` runs if there is no value, and has to leave: with `return`, `break` or `continue`. After it, `third` is a `Str`.

## Errors

There are no exceptions either. A function that can fail says so in its result, and an error is a value like any other:

```water
error TooYoung:
  years: Int

fn age(text: Str) -> Int | ParseError | TooYoung:
  let years = text.parse_int()?
  return TooYoung(years: years) if years < 18
  years

fn main(io: cap Stdio):
  for text in ["36", "7", "old"]:
    match age(text):
      years: Int -> io.print("{years} years")
      e: TooYoung -> io.print("wait {18 - e.years} more years")
      e: ParseError -> io.print(e.msg)
```

```
36 years
wait 11 more years
not an integer: `old`
```

* `Int | ParseError | TooYoung` is one of the three. `match` finds out which, and has to cover all of them.
* `?` gives the number, or leaves the function and returns the error.
* An error cannot be forgotten: `fs.write(path, text)` on a line of its own does not compile. `fs.write(path, text)?` passes the error on, and
  `let _ = fs.write(path, text)` says that it does not matter.
* `??` and `else:` work as for `None`. `else(err):` also names the error:

```water
fn main(io: cap Stdio):
  let years = "old".parse_int() else(err):
    io.print("no number: {err.msg}")
    return
  io.print("{years}")
```

```
no number: not an integer: `old`
```

## Two files

Now the program. It adds up the minutes in a file such as `minutes.txt`:

```
reading 40
running 25
reading 15
```

The part that calculates goes into a file of its own, `sheet.water`:

```water
# sheet.water
struct Entry:
  what: Str
  minutes: Int

error BadLine:
  line: Int
  text: Str

fn parse(text: Str) -> [Entry] | BadLine:
  var entries = []
  var line = 0
  for row in text.lines():
    line += 1
    let words = row.split(" ")
    return BadLine(line: line, text: row) if words.len() != 2
    let minutes = words[1].parse_int() else:
      return BadLine(line: line, text: row)
    entries.push!(Entry(what: words[0], minutes: minutes))
  entries

fn totals(entries: [Entry]) -> Map<Str, Int>:
  var sums = Map<Str, Int>()
  for e in entries:
    sums.set!(e.what, (sums.get(e.what) ?? 0) + e.minutes)
  sums

test "adds up":
  let sums = totals(parse("reading 40\nrunning 25\nreading 15\n")?)
  assert sums["reading"] == 55
  assert sums["running"] == 25

test "says which line is wrong":
  assert parse("reading 40\nrunning fast") == BadLine(line: 2, text: "running fast")
```

And this is the new `main.water`:

```water
# main.water
import sheet

fn load(path: Str, fs: cap Fs) -> [sheet.Entry] | FsError | sheet.BadLine:
  fs.read(path)? |> sheet.parse

fn main(io: cap Stdio, fs: cap Fs) -> () | FsError | sheet.BadLine:
  let entries = load("minutes.txt")?
  for e in sheet.totals(entries):
    io.print("{e.key}: {e.value}")
```

* `import sheet` loads `sheet.water` from the same folder. Its names are used with `sheet.` in front. Modules of the library are imported as `std.json`.
* `x |> f` is the same as `f(x)`, so calls stand in the order in which they run: `load` reads the file and gives its text to `sheet.parse`.
* `()` is the type for "nothing". If `main` returns an error, the program prints it and ends with the code 1.

## Capabilities

`water run` does not accept that yet:

```
main.water:8:24: error[E135]: this program may not use `cap Fs`; add `Fs` to the `caps` of `app` in project.water
  fn main(io: cap Stdio, fs: cap Fs) -> () | FsError | sheet.BadLine:
                         ^
```

A function can only reach files, the network or the terminal through a *capability*, which it takes as a parameter. `parse` has none, so it cannot
do more than calculate. `load` has `fs`, so it can read files, but not print.

`main` gets its capabilities from the system, as far as `project.water` allows. This program only has to read text files in its own folder:

```water
project:
  name: "minutes"
  version: "0.1.0"
  main: "main.water"

app:
  caps: [Stdio, Fs.limit(read: "*.txt")]
```

```
reading: 55
running: 25
```

* `main` calls `load("minutes.txt")` without `fs`. A capability that the caller has is passed on by itself. If it has none, that is an error.
* Whatever the program does, it cannot write files or read others. With `load("/etc/passwd")` it prints:

```
error: FsError.Denied(msg: "/etc/passwd: the limit of this capability does not allow it", path: "/etc/passwd")
```

[permissions.md](permissions.md) has the other capabilities and their limits.

## A test without files

In a test, `load` gets a file system that only exists in memory, and `test.fs` is its name. Add this to `main.water`:

```water
import std.test

test "reads a file":
  test.fs.put("day.txt", "reading 40")
  assert load("day.txt")? == [sheet.Entry(what: "reading", minutes: 40)]
  assert load("night.txt") is FsError.NotFound
```

`water test` runs the tests of all files:

```
== main.water
ok    reads a file
1 passed, 0 failed
== sheet.water
ok    adds up
ok    says which line is wrong
2 passed, 0 failed

2 files with tests, no failures
```

## The finished program

```sh
water build --release
./minutes
```

This makes one file, `minutes`, which runs without Water. `water fmt main.water` formats a file, and `water lint main.water` finds what is unused.

## Where to go from here

* [tests.md](tests.md): tests with random values, and stand-ins for the network and the clock
* [library.md](library.md): JSON, HTTP, command lines and the rest
* [examples/](../examples): a config reader, a web server, checked HTML, and SQLite
* [syntax.md](syntax.md): tasks, macros, and everything above in full
