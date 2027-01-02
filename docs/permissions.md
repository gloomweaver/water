# Capabilities and Permissions

What a program, a library and a macro may do, and what holds them to it. The syntax is in [syntax.md](syntax.md).
`[choice]` marks decisions that could have gone another way.

## Principles

* **No ambient authority:** A function is pure unless its signature has a `cap` parameter.
* **Unforgeable roots:** Only `main` and live tests receive root capabilities. Nothing can make one.
* **Only narrower:** `limit` takes away. Nothing gives back.
* **Failures are values:** Every operation that can fail returns `T | SomeError`. A refusal is the error's `Denied` member. It never panics and is never silent.
* **No hidden cost:** A capability is a plain parameter. A call through it is direct, or goes through one table of functions.

## Root capabilities

| Capability | Gives | Narrowing | Errors |
| --- | --- | --- | --- |
| `Fs` | files and folders | `Fs.limit(read: RULES, write: RULES)` | `FsError` |
| `Net` | TCP, UDP and DNS | `Net.limit(connect: RULES, listen: RULES)` | `NetError` |
| `Stdio` | the terminal | `Stdio.stdin()`, `Stdio.stdout()`, `Stdio.stderr()` | `IoError` |
| `Env` | environment variables and arguments | `Env.limit(read: NAMES, args: true)` | `EnvError` |
| `Proc` | other programs, `exit` | `Proc.limit(exec: PROGRAMS)` | `ProcError` |
| `Clock` | the time, `sleep` | `Clock.limit(monotonic_only: true)` | none |
| `Rand` | random numbers of the system | none | none |
| `Ffi.Unsafe` | C code inside the program | `Ffi.Unsafe.limit(lib: NAMES)` | those of the C code |
| `Ffi.Sandbox` | C code in a [process of its own](c.md#c-code-in-a-sandbox) | `Ffi.Sandbox.limit(lib: NAMES)` | `SandboxError` |
| `Eval` | `eval`, code from outside | none | `EvalError` |
| `Scope` | tasks, [syntax.md](syntax.md) 2.9 | none | none |
| `Sync` | values that tasks share, [syntax.md](syntax.md#shared-values-cap-sync) | `Sync.limit(read: true)`, `Sync.limit(write: true)` | none |

* What a limit does not mention is not allowed: `Fs.limit(read: "data/**")` cannot write, and `Proc.limit(exec: "git")` cannot call `exit` unless it also has `exit: true`. `[choice]`

### Rules

A rule is a string, or a list of strings of which any may match.

* **Paths:** The parts between slashes are compared one by one. A part is plain text with at most one `*`, which stands for any characters in that part. `**` can only be the last part, and stands for the folder and everything below it. A relative path starts at the folder in which the program was started; for a macro, at the project's folder.
* **Hosts:** `host:port`. `*.example.com` is every name below `example.com`. `*` as the port is every port. The name is compared as the program wrote it, in lower case, before it is looked up; a raw address needs a rule of its own.
* **Variables and programs:** the exact name.
* **Values:** `limit` on a capability at run time may put values into a rule, `fs.limit(read: "{dir}/**")`. A value is plain text. If it contains `*`, or `/`, `:` or `..` where it is only a part, the rule matches nothing.

One rule is **narrower** than another if everything it matches is matched by the other. With these forms that can always be decided. A list is narrower than a list if each of its rules is narrower than one rule of the other. `[choice]` So `["a/*", "b/*"]` fits into `"**"`, but `"*"` is not found to fit into a list that only covers it together.

## In code

### Signatures

```water
fn fetch_config(path: Str, fs: cap Fs.limit(read: "config/**"), net: cap Net.limit(connect: "api.example.com:80")) -> Config | FsError | HttpErr | NetError:
  let raw = fs.read(path)?
  let res = http.get("http://api.example.com/validate", net)?
  parse(raw, res)
```

* A limit stands directly in the type, or has a name: `cap GithubApi = Net.limit(connect: "api.github.com:443")`. Both are the same type. The rules in a type are constants.
* `with local = net.limit(connect: "{host}:443")` narrows for the rest of the block, with values known at run time.
* Bundles (`+`), auto-threading and `with` handlers work with limits too. Two limits of one capability are two members of a bundle, so they need names.
* `get` and the like are functions of `std.http` on top of `Net`.

### From the scope

> One with to rule them all,\
> One scope to find them,\
> One main to bring them all,\
> And in the water bind them.

A function lists the capabilities that its own code uses. One that only calls it lists nothing:

```water
fn save(n: Note, fs: cap Fs) -> () | FsError:
  fs.write("{n.name}.txt", n.text)

fn handle(n: Note) -> () | FsError:
  save(n)

fn main(fs: cap Fs):
  with fs:
    let _ = handle(Note(name: "a", text: "drip"))
```

* **Where it comes from:** the innermost place that has one, which is a `with`, then a parameter, then whoever called the function. If nobody has one, it is an error when compiling (`E108`) that shows every call on the way to the use.
* **`main`** lists everything the program needs, and says with `with` what goes deeper. Without it, a capability gets no further than to functions that `main` calls itself and that list it, so `save(note)` would do, and `handle(note)` is the error `E108`: `` `main` does not open `Fs`, which `save` needs ``. Editors can add the line.
  * `with fs:` opens it for the lines below, and after them it is closed again. `with fs` without a block opens it for the rest of the block that it stands in.
  * `with fs, net:` opens two. The same ones in several places can have one name, a bundle: `cap Shop = Fs + Net.limit(connect: "bank:443")`, `fn main(shop: cap Shop)` and `with shop:`.
  * `with net = net.limit(connect: "{host}:443")` opens less than `main` has, and so do stand-ins such as `with log = Log:`.
  * All other functions, tests and the inputs of `water i` need no such line: what they list is there for all that they call. So a function that lists less than `main` has can never get the rest to the ones below it.
* **What a function needs through others** is shown by editors at the end of its signature, `needs Fs (through save)`, and printed by `water check --needs`.
* **As narrow as the code:** `http.get("https://api.stripe.com/v1/{id}")` needs `Net.limit(connect: "api.stripe.com:443")`. Texts, constants and parameters count, also through several calls. What only the running program knows is any address or any path.
* **What cannot ask its callers:** a function of an `impl`, a function used as a value and a constant, because their signatures say all that anybody knows of them. A test has no callers and gets [fakes](tests.md) for what its functions need, also through others. `cap Scope`, `Ffi` and `Eval` are always written down, and so is a limit such as `cap Fs.limit(read: "data/**")`, which makes less of what the callers have.
* **To choose another one** for a single call, name it in the call if the function lists it, or bind it in front with `with`.
* **`main` with too much:** `water lint` and editors warn (`W005`) if `main` takes all of `Net`, `Fs` or `Proc` and the program can only use a certain part, and offer the narrow line. A limit that allows everything, such as `read: "**"`, counts as all.
* **`with` with too much:** They also warn about a `with` in `main`
  * that stays open to the end though only some lines need it, or that nothing further down needs (`W008`). Editors put the block around these lines.
  * that opens all of `Net`, `Fs` or `Proc`, or a whole bundle, though the calls below need a certain part (`W005`).
  * that lists three names or more, the same names as another one, or exactly the members of a bundle in this file (`W009`). One name for them, such as `cap Shop = Fs + Net`, is easier to read.
* **Older code** that passes capabilities on by hand stays valid. `water migrate scope` [takes that out](details.md#capabilities-that-are-only-passed-on).

### Passing

When a capability with the limit H is passed to a parameter with the limit W:

* W has no limit: allowed. The function takes whatever it gets, and H stays in force.
* W is narrower than H, or equal: allowed. The function gets W.
* Otherwise the call is an error, because the function asks for more than the caller has.
* `Ffi.Unsafe` is different: a function without the limit gets no capability with one, because nothing looks at the limit while the program runs.

### Checked when compiling

* passing, as above
* a path, host, variable or program that is written as a constant in a call: `fs.read("/etc/passwd")` with `read: "config/**"` is an error
* that private fields stay private, and that no error is dropped (`E139`): `?`, `else` and `match` handle one, and `let _ = ...` says that it does not matter

### Checked when running

* **Before each operation**, for everything that the program computes. A refusal is `FsError.Denied`, `NetError.Denied`, `EnvError.Denied` or `ProcError.Denied`.
* **Files:** The program goes from folder to open folder, one part of the path at a time and through links by hand, so neither `..` nor a link leaves the folder in front of the first `*`, or the folders that a `*` in the middle stands for. That also holds when somebody swaps a link at that very moment. A link that leads out is `FsError.Denied`. A handler, or a struct that implements `Fs`, gets the path as it is, and no links are checked for it.
* **Network:** host and port are compared before `connect`, `bind` and each `send`. A redirect is a new connection and is checked again.

## Error groups

```water
error FsError:
  path: Str  # every member has this
  Denied
  NotFound
  Other:
    msg: Str  # only this one has it

let text = fs.read(path) else(err):
  return "" if err is FsError.NotFound
  io.eprint("cannot read {err.path}")
  return err
```

* **Form:** A line with a type is a field that every member has. A bare name, or a name with a block of fields, is a member. An `error` with only fields stays what it is. Groups are one level deep, and only a member can be made: `FsError.Denied(path: path)`.
* **Meaning:** Each member is an error type of its own, and `FsError` is the name for all of them. So `?`, `else(err)`, `is` and `match` need no rules of their own: `x is FsError` matches any member, `match` can take single ones and then the rest, and a function may promise less with `-> Str | FsError.NotFound`.
* **In memory** it is the same as any union. The fields that all have stand in the same place, so `err.path` reads them directly.
* A member with one field can be made without its name: `MailError.Transport(err)`.

## Capabilities inside structs

```water
cap Mailer:
  fn send(to: Str, body: Str) -> () | MailError

struct SmtpMailer:
  private net: cap Net.limit(connect: "smtp.postmarkapp.com:587")
  private log: cap Log

  fn new(net: cap Net.limit(connect: "smtp.postmarkapp.com:587"), log: cap Log) -> SmtpMailer:
    SmtpMailer(net: net, log: log)

impl Mailer for SmtpMailer:
  fn send(self, to: Str, body: Str) -> () | MailError:
    self.log.info("sending to {to}")
    smtp.send(self.net, to, body) else(err):
      return MailError.Transport(err)
```

* **`private`** fields can be read, taken apart and set only in the module that declares the struct (`E128`). `[choice]` So other modules need a function such as `new`. `fields_of` is an error there. The code of a macro counts as part of the module that uses the macro. `==` still compares every field, and `str` leaves private ones out: `SmtpMailer(tag: 3, ..)`.
* **`impl CAP for STRUCT:`** gives the operations of a capability. It has to have all of them, and each takes `self` first. Then a value of the struct can be passed where `cap CAP` is wanted, and can be given to `with`. An implementation stands in the module of the struct. There cannot be one for a root capability; `std.test` has stand-ins for tests.
* **A struct that holds a capability is held to the rules of a capability.** It cannot go into a list, a map or a channel, cannot be a `var` or `inout`, and cannot be captured by a function value, except directly in `scope.spawn` and `scope.on_exit`. It can be a `let`, a parameter, a field, a member of a union, and a result. A field cannot hold a `Scope` itself, only the `Cleanup` of `scope.on_exit`, and gets one capability, not a bundle.
* **Returning one:** It may only hold capabilities that came in through the parameters, because these are still there after the return. If it holds a handler from a `with` in the function itself, it is an error (`E105`). A result counts as holding every capability that was passed to its call. The same rule applies to the value of a block or an arm.
* **A struct as a capability** has to last as long as what keeps it. `App(mail: SmtpMailer.new(...))` in a `let` is an error if the mailer would end with the statement; give it a `let` of its own first.
* **Domain limits** are ordinary functions: `fn limit(self, repo: Str) -> RepoCap`.
* **Bundling:** A plain struct with `cap` fields works like any other. `+` stays the short form that also fills in arguments.

## `project.water`

```water
project:
  name: "my_app"
  version: "0.1.0"
  water: "0.7.1"
  main: "src/main.water"

let assets = env("ASSETS_DIR", default: "assets")
cap AppData = Fs.limit(read: "data/**", write: "data/**")

app:
  caps: [Stdio, AppData, Net.limit(connect: "api.stripe.com:443")]

bins:
  worker:
    main: "src/worker.water"
    caps: [Stdio, Net]

libs:
  stripe:
    version: "1.2"
    caps: [Net.limit(connect: "api.stripe.com:443")]
  json:
    version: "2.0"
    caps: []  # strictly pure (default if omitted)
  sqlite:
    version: "0.9"
    caps: [Ffi.Unsafe, AppData]

macros:
  sql_check:
    caps: [Fs.limit(read: "schema/**")]
  embed:
    caps: [Fs.limit(read: "{assets}/**")]

tests:
  timeout: 60.s

fmt:
  indent: 4
```

The file is optional, stands in the project's top folder, and **is data that never runs**. Anything but the above is an error. The compiler looks for it from the main file upwards.

* **`water`:** the version of Water that the project is written for. This one and later ones with the same minor version can compile it: `"0.7.1"` allows all 0.7.x from 0.7.1 on, but not 0.8.0, because a new minor version may break code. With any other, `build`, `run`, `check` and the like stop with an error that names both versions. If yours is newer, [`water migrate`](details.md#code-of-an-older-version) shows what to change; then write the new version here. `water migrate` and `water fmt` work with every version. The line is optional, and `water init` writes it. A library can have one too, which counts in the same way.
* **`app`:** what the program may do. Without it, `main` gets what it asks for. With it, everything `main` asks for has to be in the list, and gets the limits from there.
* **`bins`:** more programs of the project. `water run --bin worker` starts this one, and `build`, `check`, `test` and `ir` take `--bin` too. Each has a `main` and `caps` of its own; without `caps`, those of `app` hold. They belong to the file, so `water run src/worker.water` has them as well. The program gets the name of its entry, which can have `-` in it, as in `shop-worker`. What stands after `--` goes to the program: `water run --bin worker -- --verbose`.
* **`libs`:** A library is a folder `libs/NAME/` with a `project.water` of its own; nothing is downloaded. Its version has to begin with the one that is written here. `import stripe` loads its `main`, and `import stripe.schema` the file `schema.water` next to that. The libraries of a library are in `libs/` of the project too.
* **Ceiling of a library:** No function of it that the program uses may ask for more than `caps`, whatever the caller holds. What it asks for is as narrow as its code, so a function that only calls one address needs only that one. It gets no more than that, also while the program runs. Without `caps` the library is pure. The error names the function, what it asks for and the line to add. Only the project's own file decides, also for a library that a library uses. `std`, and capabilities that programs declare themselves, need no entry.
* **`project.needs.water`** is written by the compiler and belongs into git: what each function of a library that the program calls needs. If an update of a library needs more, the compiler says so and shows the way to the use. That is a note and never an error. Every change of the file gives a note, so on a build server it says that somebody forgot to commit it. `git diff --exit-code project.needs.water` behind the build makes that an error. A project without libraries has no such file. `caps` stays the limit.
* **`c_libs`:** The C libraries of the project, see [c.md](c.md#libraries-of-a-project). Only the project's own file counts here too: what a library in `libs/` needs has to stand in it.
* **`macros`:** A macro asks for a capability at the end of its parameters, `macro sql_check(query, fs: cap Fs):`, and gets it with the limits from here. A macro of a library is `stripe.schema:`. Only `Fs` with `read`, and `Proc` with `exec`, are possible, and no rule can lead out of the project's folder, where its paths start. `std.embed` has macros that put files into the program. `[choice]`
* **`tests`:** `timeout` is how long one test may take, 10 seconds without it. See [tests.md](tests.md#time-limit).
* **`fmt`:** how `water fmt` and editors format the files of the project, see [details.md](details.md#how-water-fmt-formats).
* **`env("NAME", default: "text")`** is read when building, and its value is plain text in a rule. `..` and absolute paths are errors.
* `project.local.water`, which git should ignore, may replace `let` lines. `WATER_DENY="Proc, Fs.write"` takes away for one build. `water config` prints the result as JSON.
* **Without a file name**, `water build`, `run`, `check`, `test` and `ir` take `main` from here, and the program gets the name of the project. `water test` runs the tests of all files, and `water test --bin worker` those in the files that `worker` uses.
* `import project` gives code the `cap` names of the file: `api: cap project.AppData`.

## The sandbox while building

Programs that run **while building** run in a sandbox of the operating system: macros and constants that functions compute. That is Landlock and seccomp on Linux, and the sandbox that `sandbox-exec` uses on macOS.

* A macro can read what its entry says, and has no network. The system knows files and folders, but no patterns. So the sandbox opens the folder in front of the first `*`, and the capability itself checks the rest.
* A program that a macro starts is in the same sandbox. It can also read what programs need to work: `/usr`, `/etc` and the like, and the folders in `PATH`.
* **The environment** is not passed on, because it often holds secrets such as `GITHUB_TOKEN`. A macro and the programs that it starts get only `PATH`, `HOME`, `USER`, `LOGNAME`, `PWD`, `TMPDIR`, `TZ`, the language settings (`LANG`, `LANGUAGE`, `LC_*`), and what C compilers use: `CC`, `CPATH`, `C_INCLUDE_PATH`, `LIBRARY_PATH`, `LD_LIBRARY_PATH`, `PKG_CONFIG_PATH`, `SDKROOT`, `DEVELOPER_DIR`, `MACOSX_DEPLOYMENT_TARGET`. This also holds with `--no-sandbox`.
* **Other processes:** On Linux, they cannot be seen, not even by name. On macOS, a program that a macro starts can ask the system for the arguments and the environment of your other programs, and the sandbox has no rule against that.
* **Opening a project in an editor runs its macros**, as `water check` does. What a macro reads can end up in the code that it writes. So look at `macros:` in the `project.water` of a project that you do not trust.
* **If the system has no sandbox, the build stops** and says so. `--no-sandbox` goes on without one. Nothing else turns it off.
* The C compiler is not in the sandbox when it reads headers and links programs. When it compiles the `sources` of `c_libs`, it is: it reads only that library and
  what the system has, and writes only its result.

## The lockdown of the finished program

The compiler holds Water code to its capabilities. The operating system holds the whole program to them, C code included, with the same means as the sandbox above.

* **Always on**, also for a program in one file and for `water run` and `water test`. The rules are the capabilities that `main` takes, with their limits. `app: caps:` makes them tighter. They apply before `main` starts, but after the constructors of C libraries. For `water test`, they are what all tests of the file take together.
* So C code gets what `main` has: a program that keeps an SQLite file needs `Fs` next to `Ffi.Unsafe`.
* **Programs that it starts** through `Proc` are held to the same rules. So a program that runs `make` needs `Fs` too, and one that runs `curl` needs `Net`. They can always read what the sandbox above lists, and they get the environment of the program, also without `cap Env`. `sudo` works only if `main` takes `Fs`, `Net` and `Proc` without limits: then there is nothing to hold, and no lockdown.
* **Folders, not patterns:** For C code and programs that it starts, a rule opens the whole folder in front of the first `*`: `read: "*.txt"` opens everything in the current folder to them. If that does not exist when the program starts, it opens the nearest folder around it.
* **One file:** `read: "conf/app.conf"` opens only that file, if it exists when the program starts, is not a link, and no `write:` rule covers its folder. Otherwise it opens the folder. Linux holds on to the file itself: if an editor puts a new file in its place, a program with `Ffi.Unsafe` or `Proc` can no longer read it until it starts again. To read it again and again, allow the folder: `read: "conf/*"`. Rules for `write:` always open the folder.
* **Which program** `Proc.limit(exec: "git")` allows is only checked for Water code. C code could start another one, with the same rules. The limit is about the name: the arguments, the folder and the environment of an allowed program are up to the code that starts it.
* The system cannot check the names of hosts. `Net.limit(connect: "api.example.com:443")` binds Water code, and C code only to the port, over TCP. On Linux before 6.7, C code can use all ports. A program with `Net` can also read `/etc`, which the name service needs, and the certificates of the system. With a limit, only sockets for IPv4 and IPv6 can be opened.
* `Env`, `Stdio`, `Clock`, `Rand` and `Sync` bind Water code only.
* **Other processes:** On Linux, C code and started programs cannot see them, unless `main` takes `Fs` for all files. So `ps` and the like do not work, and a started program does not find its own `/proc/self` either. On macOS they can ask the system about them, also for their environment.
* **Inside another sandbox on macOS**, such as `sandbox-exec` or an app that puts a sandbox around what it starts, a program gets none of its own, because macOS does not put one into another. It starts, and prints one line of warning to stderr. Water code is held to its capabilities as always, but C code and programs that it starts can do all that the other sandbox allows. A Water program that another one starts through `Proc` gets none of its own either: the rules of the first one hold it. There is no warning then, and none with `--no-lockdown` or if there is nothing to hold.
* **If the system cannot do it, the program does not start** and says so. `water build --no-lockdown` makes a program without one. Linux needs Landlock, which came with 5.13.
* **Cost:** about 0.1 ms when a program starts (measured on Linux), and nothing if there is nothing to hold.

## `water i`: only what you allow

A file or a session in `water i` gets `Stdio`, `Clock`, `Rand`, `Sync` and the arguments without a word. These cannot read or change anything outside of the program. The rest needs an option:

* **`--allow`** gives one more capability, with limits if you want: `water i --allow 'Fs.limit(read: "data/**")' --allow Net main.water`. If `main` asks for more, nothing runs, and the
  error has the option to add. The lockdown has the same rules.
* **`--allow-all`** gives everything that `main` asks for, as `water run` does.
* The `caps` in `project.water` hold a file as always. They do not count for a session, which is no program of the project.
* A session with C code can read the folder where the compiler keeps its files, because the libraries for that code are there.

## `--no-handrails`: without declaring anything

For small scripts and for trying things. With this option of `build`, `run`, `check`, `test`, `ir`, `lint` and `i`, every function can use `io`, `fs`, `net`, `env`, `proc`, `clock`, `rand`, `sync` and `ffi`
(`Ffi.Unsafe`) without a parameter:

```water
fn load() -> Str:
  fs.read("notes.txt") ?? ""

fn main():
  io.print(load())
```

* **There is no lockdown**, as with `--no-lockdown`.
* **What the code declares still counts.** A parameter `fs: cap Fs.limit(read: "data/**")` takes the place of `fs`, and its limit holds.
* **A declaration or import with one of these names hides the capability** in its file, so after `import std.path as io` a function has to take the terminal as a parameter.
* **Libraries** in `libs/` and the standard library still declare what they use, and `project.water` still says what a library and the program may have.
* **Without the option the same code is an error.** Nothing in a file or in `project.water` can turn it on.
* `with fs = ...` replaces only the parameters of functions that take `fs`, not what others use without one.

## `eval`: code from outside

```water
fn check(rule: Str, cpu: Int, eval: cap Eval) -> Bool | EvalError:
  eval<Bool>(rule, env: {cpu: cpu, stage: "prod"}, caps: [])

fn main(io: cap Stdio, eval: cap Eval):
  io.print(str(check("cpu > 90 and stage == \"prod\"", 95)))  # true
```

* **The code** is a `Str`: an expression, a block whose last line is the result, or a module with a `main`. Such a `main` takes the values of `env` that it needs by their names: `fn main(cpu: Int) -> Bool:`.
* **The type of the result** is a rule for the code, checked before anything runs. It can be left out where it is expected anyway.
* **`env`** gives names to values. The code sees them with the types they have at the call, and nothing else of the caller. Values and result are copied, and must be plain data: numbers, `Bool`, `Str`, and lists, maps, structs and unions of these (`E137`). The code can use the struct types that appear there by name. Structs with private fields cannot be given.
* **`caps: []`** has to be written and has to be empty. The code cannot use C or macros that compute, and `import` finds only `std`.
* **`cap Eval`** is needed for the call and can be left out like any other. So no library can run code unnoticed, and `project.water` can forbid it.

### Limits

`eval<Int>(code, caps: [], arena: Arena.limit(max_bytes: 16.mb), fuel: 1_000_000, timeout: 50.ms)`

| Setting | Without it | Counts |
| --- | --- | --- |
| `fuel` | 1,000,000 | one for each call and each round of a loop, so the same code with the same values always stops at the same point |
| `arena: Arena.limit(max_bytes: N)` | 16 MiB | all memory that the code takes |
| `timeout` | 1 s | time on the clock, for compiling and for running, each on its own |

A limit that is reached gives `EvalError.OutOfFuel`, `OutOfMemory` or `TimedOut`. `Invalid` has `msg` and `line` for code that does not compile or has another type, and `Crashed` a `msg` for a failed assertion, an index out of range and the like.

### How it is kept in

The language gives the code no way to reach anything. Nobody has audited the compiler, so there is a second wall:

* The code is compiled and runs in **another process**, which the operating system locks before it reads anything: no files, no network, no other programs, and no signals to them. On Linux a run can use about 15 system calls.
* Memory is never writable and executable at the same moment, and a run cannot make any executable. Bounds, the depth of calls and fuel are checked in the code.
* The answer is read as untrusted. A broken one is `Crashed`.
* **Without a sandbox `eval` returns `EvalError.NoSandbox`** and runs nothing. `--no-sandbox` and `--no-lockdown` change nothing here.
* Both walls can have holes, and so can the kernel. This is protection, not a proof.

### What it costs

* **A program carries it only if `main` takes `cap Eval`.** Then it is about 6 MB larger, and has the front half of the compiler and Cranelift in it. It needs no compiler, linker or temporary files where it runs.
* **Time:** about 11 ms for the first call, 7 ms for new code after that, and 0.2 ms for code that ran before, also with other values (measured on Linux).
* `eval` blocks the task that calls it. Several tasks can call it at once; there is at most one process for each core. Each run is a copy of its process that ends with it, so no run sees anything of another.

## Tests

* **Pure:** A `test` without `cap` parameters. `water test` runs these, several at once, and the same way each time. Other parameters make it a property test, as before.
* **Fakes** in `std.test` stand in for the roots, in memory: `MemFs`, `FakeNet`, `FakeClock`, `FakeRand`, `FakeEnv`, `FakeStdio`, and `FakeLog` for `std.log`. Each is a handle, like a channel, so `let net = test.FakeNet.new()` and `net.on(...)` work after it has been passed on. They can be passed where the root capability is wanted, limits included. Only `std.test` has such structs; `with fs: Fs:` makes any other stand-in. A test gets a new fake for each root that its code needs and that it neither takes nor binds, see [tests.md](tests.md#without-the-system). `Proc`, `Eval` and `Ffi.Unsafe` have none (`E108`).
* **Live:** A `test` with a `cap` parameter, and with no others. It gets the real one, and fakes for what else its code needs. `water test` counts it as skipped, and `water test --live` runs it, one after the other and after the pure ones. `test "live github"(net: cap Net.limit(connect: "api.github.com:443")):`. It does not have to fit into the `caps` of `app`, because it is not part of the program, but `WATER_DENY` holds for it.
* **Lockdown:** Pure tests run with nothing allowed, and live ones with what the live tests of the file take together.
* **A test that crashes** or ends its process has failed, and the others go on.
* `?` in a test makes it fail with the error. `assert COND` may leave out the parentheses.
* **`water test` without a file** runs the tests of every file of the project, from the folder of `project.water` down. Folders of libraries (`libs/`) and hidden ones are left out. A file in another folder than `main` can import from both.

## What this does not protect against

* **C code:** With `Ffi.Unsafe` it can read and change all memory of the program, and use everything that `main` was given. With [`Ffi.Sandbox`](c.md#c-code-in-a-sandbox) it can do neither.
* **Macros of a library** write code into your functions. They cannot use your capabilities by themselves, but a macro that makes the name of one of
  your variables on purpose, with `Ast.ident`, can. Look at the macros of a library before you use them.
* **Speed as a signal:** Code in `eval` can take longer or shorter, and whoever measures that learns something about its values.
* **Names of hosts:** Whoever controls the DNS of an allowed name decides which machine it is.
* **Mistakes** in the compiler, the runtime or the sandbox. See [SECURITY.md](../SECURITY.md).
