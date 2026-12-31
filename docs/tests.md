# Tests

A test stands next to the code it is about, in the same file.

```water
fn average(xs: [Int]) -> Int:
  xs.fold(0, (sum, x) => sum + x) / xs.len()

test "between two numbers":
  assert average([2, 4]) == 3

test "rounds down":
  assert average([1, 2]) == 2
```

```
ok    between two numbers
FAIL  rounds down
      try.water:8:3: assertion failed: 1 == 2
1 passed, 1 failed
```

| Command | Runs |
| --- | --- |
| `water test` | all tests of the project, without those of its libraries |
| `water test file.water` | the tests in this file |
| `water test file.water "rounds down"` | those with this name. More names can follow |
| `water test --live` | also the [live tests](#live-tests) |
| `water test --changed` | only the tests that [a change reaches](#after-a-change), and those that did not pass the last time |
| `water test --timeout=60` | the same tests, each for at most 60 seconds instead of 10. See [below](#time-limit) |
| `water test --require-proofs` | the same tests, but one with [`@proof`](library.md#a-test-that-is-also-a-proof) fails if it is not proven |

If a test fails, the command ends with the code 1. A program that is built has no tests in it.

* `assert` takes any `Bool`. For a single comparison, such as `==` or `<`, the message shows both sides.
* `?` works in a test: an error makes the test fail, and the message shows the error. So `assert load(fs)? == "dark mode"` needs no `match`. This also holds for a task that the test starts itself.
* Everything else that stops a program makes a test fail too, such as an index out of range. The other tests go on.
* `assert catch average([]) is Crash` says that something has to crash.
* A test that takes longer than 10 seconds is [stopped](#time-limit) and has failed.
* `dbg(x)` prints a value and its place. `build --release` refuses a program with a `dbg` in it.

### Time limit

A test may take 10 seconds. Then it is stopped, whatever it does: a loop that never ends, a task or a thread that hangs, C code. The other tests go on.

```water
fn half(n: Int) -> Int:
  var x = n
  while x != 1:
    x = x / 2 + 1
  x

test "halves until one is left":
  assert half(9) == 1

test "doubles":
  assert 2 * 2 == 4
```

```
FAIL  halves until one is left
      try.water:3:3: stopped after 10 s
ok    doubles
1 passed, 1 failed
```

* **The place** is the last loop or call that the test came to, outside of the standard library. If several threads run, it can be in any of them.
* **For all tests of a project**, `project.water` says how long, such as `10.s` or `500.ms`:

  ```water
  tests:
    timeout: 60.s
  ```

  `water test --timeout=60` replaces this for one run, in whole seconds.
* **For one test**, `@timeout` stands above it:

  ```water
  @timeout(60.s)
  test "a very long text" (parts: [Str]):
    assert unpack(pack(parts.join(""))) == parts.join("")
  ```

  It counts instead of the time in `project.water`, whether it is longer or shorter. If `--timeout` is there too, the longer of the two counts, so a quick run with `--timeout=2` does not stop a
  test that is known to be slow.
* **All inputs** of a test with [random values](#random-values) share the time, and the values with which it was stopped stand in the report. If the time ends while Water looks for smaller values
  that fail, it shows the smallest ones so far.
* **It is real time**, also with a `FakeClock`. A proof has the limit of its solver instead, and nothing is stopped under a debugger.

## After a change

`water test --changed` leaves out a test if it has passed the last time and nothing that it uses is different now. With the file from above, where
`rounds down` still fails:

```
FAIL  rounds down
      try.water:8:3: assertion failed: 1 == 2
0 passed, 1 failed, 1 not run again
```

What a test uses comes from the compiled program: every function and constant that it reaches, also through other files, generic functions with the types it needs,
functions as values, stand-ins, and what macros made, for example from a file that they read. You list nothing, and nothing has to run in the background.

* **A comment or a new line** changes nothing, although it moves the lines below. Only a test that uses `catch` or `orders` runs again then, if the lines that it reaches have
  moved, because such a test can read the place of a crash.
* **These always run:** a test that failed or was [stopped](#time-limit), [live tests](#live-tests), and all tests with `--no-handrails`.
* **Everything runs once** with another compiler, backend or C compiler, with `--no-lockdown`, or when the results are gone. Another time limit is no reason, and neither is another `@timeout`. `water` keeps the results in its cache folder, `~/.cache/water`, for each file,
  also those of `water test` without `--changed`.
* **Without a file**, it goes through all files of the project, and names only those where something runs.
* **It saves the time of the tests, not of the compiler,** which still has to look at each file. If all tests of a file are left out, it makes no program for it.
* **Tasks** can run in another order each time. A mistake that shows only now and then may hide in a test that is left out. So run all tests before a commit and in CI.

## Random values

A test with parameters is a *property test*. It says what is true for all values, and Water makes up the values:

```water
# "aaab" becomes "3a1b"
fn pack(s: Str) -> Str:
  var out = ""
  var i = 0
  while i < s.len():
    var n = 1
    while i + n < s.len() and s[i + n] == s[i]:
      n += 1
    out += "{n}{s[i..i + 1]}"
    i += n
  out

fn unpack(s: Str) -> Str:
  var out = ""
  var i = 0
  while i < s.len():
    out += s[i + 1..i + 2].repeat(Int(s[i]) - 48)
    i += 2
  out

test "an example":
  assert unpack(pack("aaab")) == "aaab"

test "any text" (s: Str):
  assert unpack(pack(s)) == s

test "any row" (s: Str, n: Int):
  let row = s.repeat(max(0, n % 20))
  assert unpack(pack(row)) == row
```

```
ok    an example
ok    any text
FAIL  any row  (after 6 inputs, shrunk to:)
      s = "a"
      n = 10
      try.water:17:12: range 3..4 is out of range for length 3
2 passed, 1 failed
```

Ten equal letters become `10a`, and `unpack` takes only one digit. `any text` did not find that, because ten equal letters in a row hardly ever come up
by chance. `any row` makes such texts on purpose. So it is worth thinking about how the values that matter can be made from random ones.

### Which values

A test runs with 200 inputs, or until it fails.

| Type | Values |
| --- | --- |
| `Int` | small ones often, and also some with all 64 bits. Negative ones too |
| `Duration` | the same as nanoseconds |
| smaller integers | the same, but only the lowest bits are kept |
| `F64`, `F32` | up to a million, in steps of an eighth. Never NaN or infinite |
| `Bool`, `Char` | |
| `Str` | mostly short, from a few letters, digits, signs, quotes and line ends, and some characters with two to four bytes |
| `[T]`, `Map<K, V>` | about seven items, often none, and sometimes more than thirty |
| `A \| B`, `T?` | each of the types equally often |
| structs, errors, `Array<T, N>` | every field or item by itself, also private ones |

Function values, channels and locks cannot be made up, which is an error (`E120`).

If a value makes no sense for a test, the test can leave it out with an `if`:

```water
fn largest(xs: [Int]) -> Int:
  xs.fold(xs[0], (a, b) => max(a, b))

test "nothing is larger" (xs: [Int]):
  if not xs.is_empty():
    assert xs.all(x => x <= largest(xs))
```

```
ok    nothing is larger
1 passed, 0 failed
```

With `assume` of `std.proof`, Water tries others until 200 inputs fit:

```water
import std.proof

fn is_sorted(xs: [Int]) -> Bool:
  all i in 1..xs.len(): xs[i - 1] <= xs[i]

fn smallest(xs: [Int]) -> Int:
  xs[0]

test "the first is the smallest" (xs: [Int]):
  assume:
    xs.len() > 0
    is_sorted(xs)
  assert all x in xs: smallest(xs) <= x
```

```
ok    the first is the smallest
1 passed, 0 failed
```

* An input for which a condition crashes does not fit either.
* If an input does not fit, Water sorts its lists of integers and tries again, and then without the numbers that are there twice. So sorted lists of any length come up.
* After 20,000 inputs, it stops. If fewer than 20 did fit, the test fails and says so. If fewer than 200 did, the report has their number.
* `assume` also counts in the functions that the test calls, in `catch` and in [`orders`](#tasks). In a task without one of these two around it, it stops the test with an error
  if it is false. Outside of `water test`, nothing of it runs.
* `@proof` in front of such a test shows that it holds for all values, if the solver Z3 is there. See [`std.proof`](library.md#a-test-that-is-also-a-proof).

### Shrinking

The first input that fails is usually large and confusing. So Water makes it smaller for as long as the test still fails: it leaves out items, and brings numbers
closer to 0 and letters closer to `a`. The report shows what is left, here `"a"` and 10.

* The test runs many times for that, up to a few thousand. What it prints with `dbg` appears for each run.
* The message is the one of the smallest input. It can be another mistake than the one that was found first.
* If the test ends its whole program, for example because a task in it fails, there is no shrinking and the values are not shown.

### Again

The random numbers start at the same point in each run and for each test. So a test that failed fails again with the same values, on every computer, until the
code or the parameters of the test change. It also means that running a test twice does not try more values.

Keep a value that found a mistake as a test of its own:

```water
fn digits(n: Int) -> Int:
  str(n).len()

test "ten has two digits":
  assert digits(10) == 2
```

## Without the system

A test cannot reach files, the network or the clock. The operating system holds it to that, C code included. When its code needs one of them, it gets a *fake* from
`std.test`, which only exists in memory:

```water
import std.test

fn greet(name_file: Str, io: cap Stdio, fs: cap Fs) -> () | FsError:
  io.print("Hello, {fs.read(name_file)?.trim()}!")

fn wait(clock: cap Clock):
  clock.sleep(2.s)

test "greets":
  test.fs.put("name.txt", "Ada\n")
  greet("name.txt")?
  assert test.io.out() == "Hello, Ada!\n"

test "says what is missing":
  assert greet("name.txt") is FsError.NotFound

test "waits two seconds":
  wait()
  assert test.clock.now() == 2.s

test "greets everybody":
  greet("names.txt")?
```

```
ok    greets
ok    says what is missing
ok    waits two seconds
FAIL  greets everybody
      try.water:22:3: error: FsError.NotFound(msg: "names.txt: No such file or directory", path: "names.txt")
      fakes: greet (io, fs)
3 passed, 1 failed
```

* **The calls name no capability**, as in the program itself. The fake has the name `test.fs`, `test.net`, `test.clock`, `test.io`, `test.env`, `test.rand` or `test.log`. This needs
  `import std.test`; a test that only needs a fake and does not look into it works without.
* **Each test starts with new ones**, and so does each input of a test with parameters: no files, nobody in the network, the time 0, nothing to read from the terminal, no
  arguments or variables, and the same random numbers.
* **A test that fails** says which functions got fakes, and shows the last lines that were printed or logged. If a function stands there that should not need files, that is worth a look.
* **What the test binds itself comes first:** a parameter, `with fs = ...` or `mock fs = Fs:`, for this capability only.
* **For the real ones,** a test takes them as parameters: `test "reads notes" (fs: cap Fs)`. It is a [live test](#live-tests) then, and gets fakes for the rest.
* `Proc`, `Eval` and C code have no fake. A test whose code needs one of them does not compile until it binds it or takes it as a parameter.
* With [`--no-handrails`](permissions.md#--no-handrails-without-declaring-anything), tests get the real ones, as all other code does.
* `test.fs` works in the test itself, and in the functions without a name inside of it. Another function can take it as a parameter: `fn prepare(fs: test.MemFs)`.

The clock only moves when somebody sleeps or calls `advance`, so the third test takes no time. How tasks share it is [below](#time).

### Stand-ins of the library

What a test can do with its fakes. `new` makes one more, for two folders that know nothing of each other or a clock that starts at another time:

| Stand-in | Made with | For the test |
| --- | --- | --- |
| `MemFs` | `new()` | `put(path, data)`, `text(path)`, and `deny(path)`, after which everything with this path is `Denied` |
| `FakeNet` | `new()` | `on("example.com:80", reply)` answers, `visit(port, data)` connects to a server, `sent(address)` is what the program wrote |
| `FakeStdio` | `new(input)` | `input(text)` is what somebody types next, `out()` and `err()` give all that was printed |
| `FakeLog` | `new()` | `entries()`, and `lines()`, a text for each: `"INFO order paid order=17"`. For [`std.log`](library.md#logging) |
| `FakeClock` | `new(now)` | `advance(time)` |
| `FakeEnv` | `new(args)` | `set(name, value)`, `set_args(args)` |
| `FakeRand` | `new(seed)` | gives the same numbers for the same seed |

One made with `new` has to stand in the call, as in `greet("name.txt", io, fs)`, because a variable made with `let` is not passed on by itself.

### Mocks

`mock` makes a stand-in for any capability, from the calls that a test expects:

```water
import std.test

error Busy:
  msg: Str
cap Mail:
  fn send(to: Str, text: Str) -> () | Busy

fn remind(names: [Str], mail: cap Mail) -> () | Busy:
  for name in names:
    if mail.send(name, "The pond is open.") is Busy:
      mail.send(name, "The pond is open.")?

test "asks again when the mail is busy":
  mock mail = Mail:
    send("Ada", _) once -> Busy(msg: "later")
    send("Ada", _) once
    send("Bo", _) once
  remind(["Ada", "Bo"])?

test "forgets Bo":
  mock mail = Mail:
    send("Ada", _) once
    send("Bo", _) once
  remind(["Ada"])?

test "writes to somebody else":
  mock mail = Mail:
    send("Ada", _) once
  remind(["Ada", "Cy"])?
```

```
ok    asks again when the mail is busy
FAIL  forgets Bo
      try.water:21:3: mail: `send("Bo", _) once` never came
FAIL  writes to somebody else
      try.water:27:3: `mail` did not expect send("Cy", "The pond is open.")
1 passed, 2 failed
```

Each line is a call, how often it comes, and after `->` what it gives. Without `->` it gives nothing.

* **Arguments** are compared with `==`, and `_` stands for any value. They and the results have the types of the capability, so a wrong one is a compile error.
* **`once` and `3 times`:** the line answers that often. After that, the next line that fits does. At the end of its block, the mock makes the test fail if a line was used less often.
* **`never`:** such a call makes the test fail at once, also if a line below would fit.
* **Without a number**, a line answers any number of calls, also none.
* **A call that no line fits** makes the test fail, and so does a function that no line names.
* **`_ -> other`** as the last line gives all other calls to `other`, also those of functions that no line names. See [below](#only-some-calls).
* **`calls(mail)`** gives all calls so far as text, such as `["send(\"Ada\", \"Hello\")"]`. **`next_call(mail)`** gives the next one, and waits for it if a [task](#tasks) still has to make it.
* **`reset(mail)`** forgets all calls, for a test with several parts: `calls(mail)` is empty, and each line counts from 0 again. If a line was not used often enough until then, the
  test fails there.
* What a mock is for can also be a capability of the system, of a library or a generic one: `mock store = Store<Int>:`. A line for a function with an `inout` parameter is not possible, only a stand-in [of your own](#your-own).
* Like everything that `with` binds, a mock is passed on by itself, and lasts until the end of the block.

#### Only some calls

Often only one call has to go wrong, and the rest should work. `_ ->` names the stand-in for the rest, such as the fake of the test:

```water
import std.test

fn save(name: Str, text: Str, fs: cap Fs) -> () | FsError:
  fs.write(name + ".new", text)?
  fs.rename(name + ".new", name)

test "keeps the old file when the disk is full":
  test.fs.put("notes.txt", "old")
  mock fs = Fs:
    write(_, _) once -> FsError.Other(msg: "no space left", path: "notes.txt.new")
    _                -> test.fs
  assert save("notes.txt", "new") is FsError
  assert test.fs.text("notes.txt") == "old"
  save("notes.txt", "new")?
  assert test.fs.text("notes.txt") == "new"
  assert calls(fs).len() == 3
```

```
ok    keeps the old file when the disk is full
1 passed, 0 failed
```

It can also be the mock from before. So a mock changes in the middle of a test:

```water
import std.test

cap Mail:
  fn send(to: Str) -> Bool

fn tell(name: Str, mail: cap Mail) -> Bool:
  mail.send(name)

test "the mail stops working for Bo":
  mock mail = Mail:
    send(_) -> true
  assert tell("Bo")
  mock mail = Mail:
    send("Bo") -> false
    _          -> mail
  assert not tell("Bo")
  assert tell("Ada")
```

```
ok    the mail stops working for Bo
1 passed, 0 failed
```

`calls(mail)` has all calls of the new mock, with those that it gave on. A real capability is possible, too, if the test takes it as a parameter.

### Your own

`with` makes a stand-in on the spot, for capabilities of the system and for your own. It can use the variables of the test:

```water
cap Mail:
  fn send(to: Str, text: Str)

fn remind(names: [Str], mail: cap Mail):
  for name in names:
    mail.send(name, "The pond is open.")

test "one mail for each":
  var sent = []
  with mail = Mail:
    fn send(to: Str, text: Str):
      sent.push!(to)
  remind(["Ada", "Bo"])
  assert sent == ["Ada", "Bo"]
```

```
ok    one mail for each
1 passed, 0 failed
```

* The functions can also leave out their types: `fn send(to, text):`. They are then those of the capability.
* What is bound by `with` is passed on by itself, so `remind` needs no second argument here.
* A stand-in in a test can leave functions out: `with fs = Fs:` with only `fn read`. If the code calls another one, the test fails and says which. Outside of tests, only
  stand-ins for capabilities of the system can do that.

## Tasks

The order of tasks is different each time, so a mistake can hide for long. `orders 100:` runs its block in 100 orders:

```water
import std.test

# The mistake: it looks and takes in two steps.
fn buy(stock: Mutex<Int>, sold: Mutex<Int>, sync: cap Sync):
  if sync.lock(stock, n => n) > 0:
    sync.lock(stock, fn(n: inout Int):
      n -= 1
    )
    sync.lock(sold, fn(n: inout Int):
      n += 1
    )

fn two_buyers(stock: Mutex<Int>, sold: Mutex<Int>, sync: cap Sync):
  with scope = Scope.default()
  for _ in 0..2:
    scope.spawn buy(stock, sold)

test "the last one is sold once" (sync: cap Sync):
  orders 100:
    let stock = Mutex.new(1)
    let sold = Mutex.new(0)
    two_buyers(stock, sold)
    assert sync.lock(sold, n => n) == 1
```

```
FAIL  the last one is sold once  (after 1 input, shrunk to:)
      try.water:23:5: assertion failed: 2 == 1
      in order 0 of `orders 100`. `orders 0..1` runs only this one
        task 1: try.water:16:5
        task 2: try.water:16:5
        ran: test 1 2 1 2 1 test
0 passed, 1 failed
```

The report shows where each task was started, and which of them ran one after the other. Here task 2 looked at the stock before task 1 had taken the last one.

* **One task runs at a time.** After each wait and before each use of a lock, any task that is ready goes on. The tested code needs no change: `Scope.default()` inside the block
  belongs to the same order.
* **The orders are the same in each run.** `orders 7..8:` runs only order 7, for a closer look.
* **It tries orders, not all of them.** A mistake that needs a rare order can stay hidden.
* **If all tasks wait and nothing can wake them**, the test fails and says so. Without `orders`, it would never end.
* **The block runs from the start for each order**, so make the values in it. It can read variables from outside, but not change them.

### Time

In `orders`, the tasks share the time of a `FakeClock`: `sleep` waits, and when no task can go on, the clock moves to the end of the shortest sleep. So the time says what ran side by side:

```water
import std.test

fn load_all(urls: [Str], clock: cap Clock):
  with scope = Scope.default(at_once: 2)
  for _ in urls:
    scope.spawn clock.sleep(1.s)

test "at most two at once":
  orders 100:
    let clock = test.FakeClock.new(0.s)
    load_all(["a", "b", "c", "d", "e", "f"], clock)
    assert clock.now() == 3.s
```

```
ok    at most two at once
1 passed, 0 failed
```

Outside of `orders`, `sleep` moves the clock at once, and two tasks that sleep a second each take two.

## Live tests

A test that takes a capability gets the real one. This is about all of them but [`cap Sync`](syntax.md#shared-values-cap-sync), which reaches nothing outside: a test that needs only a `Sync` is an ordinary one,
and can have random values, too.

```water
test "the folder has notes" (fs: cap Fs.limit(read: "notes/**")):
  assert fs.list("notes")?.len() > 0
```

```
skip  the folder has notes
0 passed, 0 failed, 1 skipped (`water test --live` runs them)
```

`water test --live` runs these too, one after the other and after all others. A live test cannot have other parameters. How it is held to its limits is in
[permissions.md](permissions.md#tests).
