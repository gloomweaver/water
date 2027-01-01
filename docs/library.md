# Library

What is there without an `import`, and what the modules of `std` add. Editors show the same with `water lsp`, and the source in
[std/](../std) has a comment for each function.

## Texts

A `Str` is a row of bytes, usually UTF-8. `s[i]` is a byte, `s[a..b]` a part of the text without a copy, and `s[a..]` the part from `a` to the end.

| Function | Result |
| --- | --- |
| `len()`, `is_empty()` | the number of bytes, whether there are none |
| `find(part)` | where `part` begins, or `None` |
| `contains(part)`, `starts_with(part)`, `ends_with(part)` | `Bool` |
| `split(sep)`, `lines()` | a list of texts |
| `trim()` | without spaces and line ends around it |
| `replace(part, new)`, `repeat(n)` | a new text |
| `lower()`, `upper()` | changes only the letters A to Z |
| `parse_int()`, `parse_float()` | the number, or `ParseError` |
| `parse_duration()` | the time in `1h 30m` or `250ms`, or `ParseError` |

`str(a, b)` makes a text of any values, with spaces in between, and `"{a}: {b}"` puts them into one.

## Lists

| Function | Result |
| --- | --- |
| `len()`, `is_empty()`, `contains(x)` | |
| `get(i)`, `last()` | the item, or `None`. `xs[i]` stops the program if there is none |
| `xs[a..b]`, `xs[a..]` | a part of the list, without a copy |
| `map(f)`, `filter(f)`, `fold(start, f)`, `each(f)` | |
| `any(f)`, `all(f)` | whether `f` is true for one item, or for all |
| `position(f)` | the first place where `f` is true, or `None` |
| `sort()`, `sort_by(before)`, `reverse()` | a new list |
| `repeat(n)` | a new list, `n` times the same items: `[0].repeat(100)` |
| `join(sep)` | for texts: all in one |
| `text()` | for bytes: the text |
| `[a, ..xs, b]` | a new list with all items of `xs` between two others |
| `push!(x)`, `append!(ys)`, `pop!()`, `swap!(i, j)`, `clear!()` | change the list itself |

```water
fn first_long(names: [Str], n: Int) -> Str?:
  let i = names.position name => name.len() > n else:
    return None
  names[i]
```

`Map<K, V>()` is a hash map: `set!(key, value)`, `get(key)`, `has(key)`, `remove!(key)`, `len()`, `keys()`, `values()`, `clear!()`. `min`, `max` and
`replace(place!, new)`, which gives the old value, work with any type. Floats have `sqrt`, `floor`, `ceil`, `trunc` and `abs`.
`Array<T, N>`, `Simd<T, N>` and the functions for bits are in [details.md](details.md#rules-the-syntax-specification-does-not-cover).

`x.copy()` is the same value with memory of its own, for every type but capabilities. You rarely need it, because Water copies by itself where a value has to
stay, except to take something [out of an arena](#arenas). It costs no more than the copy that Water would make, and says that you [meant it](details.md#copies). Copies of channels, locks and an `Arc` lead to the same value as before.

## Arenas

`with scratch = Arena.new()` makes an arena for the rest of the block. A call with `in: scratch` takes its memory from there, also in all functions that it calls,
and the end of the block frees all of it at once:

```water
fn longest_words(text: Str) -> [Str]:
  with scratch = Arena.new()
  let words = text.split(" ", in: scratch)
  let longest = words.fold(0) (best, word) => max(best, word.len())
  let found = words.filter(word => word.len() == longest, in: scratch)
  found.copy()
```

* **`in:`** works with every call. Calls without it take their memory from the usual place, also after the `with`.
* **Nothing gets out.** `found` in place of `found.copy()` is the error `E103`, and so is storing it in a variable from before the arena. Numbers may leave.
* **What it is for:** many small values that all end together, such as the parts of a text. For a few values it makes no difference. A program that keeps making and
  dropping values should not use one, because an arena never uses memory again before it ends.
* **In a test**, `scratch.blocks()` says how many blocks of memory it has given out, and `scratch.bytes()` how many bytes those are together. A text that grows with
  `+=`, locks and channels have memory of their own and do not count.

## Files: `cap Fs`

Everything here can fail with an `FsError`, except `close`.

| Function | Does |
| --- | --- |
| `read(path)`, `write(path, data)` | a whole file |
| `map(path, in: scratch)` | a whole file as a part of the memory, without a copy of it, until the [arena](#arenas) ends |
| `open(path)`, `create(path)`, `append(path)` | give a `File` for the functions below |
| `open_in(folder, name)` | the same for a file in a folder that `open` gave. Quicker for many files of one folder. `name` is a name and no path, and a link is an error |
| `read_part(file, max)` | the next bytes. An empty text means the end |
| `read_next(file, text!, keep, max)` | the same, but onto the end of a text that is there already, of which it keeps what follows `keep`. Returns the number of bytes. Quicker for large files |
| `read_at(file, text!, at, max)` | replaces the text with the bytes from position `at` on, and returns how many there were. Several tasks can share one file this way. A pipe has no positions, which is an `FsError` |
| `write_part(file, data)`, `close(file)` | |
| `list(path)` | the names in a folder, sorted |
| `entries(path)` | the names and what each one is, in no order. Quicker than `list` and `info` |
| `info(path)` | size, times, and whether it is a file or a folder. `device` and `inode` are equal for two paths to the same file |
| `real_path(path)` | where the path leads, from the root and without links |
| `make_dir(path)`, `remove(path)`, `rename(from, to)` | `remove` takes a file or an empty folder |

```water
fn folders(path: Str, fs: cap Fs) -> [Str] | FsError:
  fs.entries(path)?.filter(e => e.is_dir).map e => e.name
```

`map` is quicker than `read` for a large file, because nothing is copied and the system only loads what the program looks at. The text stays until the
arena ends, and without an arena `map` is an error (`E138`). If somebody changes the file in the meantime, the program sees the changes. If somebody
makes it shorter, looking at what is gone stops the program, except on macOS, which can still show the old text. Pipes and other things that are not ordinary files are read as with `read`.

```water
fn count(path: Str, fs: cap Fs) -> Int | FsError:
  with scratch = Arena.new()
  let text = fs.map(path, in: scratch)?
  text.split("\n", in: scratch).len()
```

## The rest of the system

* **`cap Stdio`:** `print(text)` and `eprint(text)` add a line end, `write(data)` does not. `read_line()` is `None` at the end, and `read(max)` reads
  bytes. `stream(1)` tells whether the output is a terminal, a file or a pipe; 0 is the input, and 2 the errors.
* **`cap Env`:** `args()`, `get(name)`, `program()`, `platform()`, and `cores()`, how many tasks can run at the same moment. In a container with a CPU limit, that is the limit.
* **`cap Clock`:** `now()` since 1970, `monotonic()` for measuring, and `sleep(time)`. All are a [`Duration`](syntax.md#times-duration), as in `clock.sleep(50.ms)`. `std.time` makes dates of them.
* **`cap Proc`:** `run(command)`, and `capture(command, input)` for the output. `start`, `send`, `receive` and `stop` are for a program that runs next to
  this one. A command is a list such as `["git", "status"]`, and there is no shell in between. `exit(code)` ends this program.
  * `output(command)` gives only what the program writes, and is an error if the program fails: `let log = proc.output(["git", "log"])?`. The message of
    `ProcError.Failed` has the command, its code and what it wrote to its error output.
  * `Command(words: ["make", "all"], dir: "lib", env: ["CC=clang"])` is a command with a folder to start in and with more in its environment, and `input` is
    what it reads. `output` takes it in place of a list, and `execute(command)` gives the code and both outputs, as `capture` does.
* **`cap Net`:** TCP with `connect`, `listen`, `accept`, `read`, `write` and `close`, and UDP with `open_udp`, `send_to`, `receive` and `close_udp`. `connect_tls` is
  a `connect` that encrypts, see [below](#https). `read(conn, max)` gives at most 1 MiB at once. A task that waits in it holds no buffer, except for an encrypted
  connection, where it holds one of `max` bytes.
* **`cap Rand`:** `bits()` gives 64 unpredictable bits.
* **`cap Eval`:** `eval(code, env: {name: value}, caps: [])`, see [permissions.md](permissions.md#eval-code-from-outside).
* **`cap Scope`:** tasks, and `Chan<T>` between them, see [syntax.md](syntax.md) 2.9. `AtomicInt` is a number that tasks share.
* **`cap Sync`:** opens a `Mutex<T>` or an `RwLock<T>`, a value that tasks share: `lock(m, f)`, `read(m, f)`, `write(m, f)` and `set(m, value)`, see
  [syntax.md](syntax.md#shared-values-cap-sync).

```water
fn took(work: fn(), clock: cap Clock) -> Duration:
  let start = clock.monotonic()
  work()
  clock.monotonic() - start
```

## Modules

Each needs an `import`, such as `import std.json`.

| Module | Has |
| --- | --- |
| `std.path` | `join`, `name`, `parent`, `ext`, `stem`, `clean`, `walk` for all files below a folder, `make_dirs`, `remove_all`. `temp_dir` makes a folder that is removed at the end of the scope |
| `std.io` | `Reader`, for lines and parts, and `Writer`, which collects small writes. `flush!` it at the end |
| `std.json` | `parse(text)` gives a tree, `write()` and `pretty()` turn it back into text. `Reader` copies nothing, `Stream` reads from a file or connection. `@json` is for structs, see [below](#json-for-structs-json) |
| `std.http` | an HTTP/1.1 client, also for `https:`, and a server without TLS. `get`, `post`, `send` and `serve` |
| `std.log` | a log with levels and named values, for people or as JSON, see [below](#logging) |
| `std.web` | routes, replies, files from a folder and a log for a web backend, see [below](#web-backends-stdweb) |
| `std.html` | `html!:` makes a page and checks it while the program is compiled, see [below](#pages-stdhtml) |
| `std.cli` | a `command` block makes a struct and its `parse` function, with `--help` |
| `std.bytes` | `find`, `rfind`, `count` and `find_any` for single bytes, 16 at a time |
| `std.regex` | regular expressions, which the compiler checks if they stand in the source, see [below](#regular-expressions-stdregex) |
| `std.gzip` | `pack` and `unpack` for gzip, zlib and deflate, `Writer` and `Reader` for data of any size. See [below](#packed-data-stdgzip) |
| `std.embed` | `embed("assets/logo.png")` puts a file into the program, `embed_dir("assets")` a folder. `project.water` says which ones they may read |
| `std.proof` | `@proof` shows that something is true for all inputs, with the solver Z3, see [below](#proofs-stdproof) |
| `std.time` | moments, dates, spans and time zones, and texts of them, see [below](#dates-and-times-stdtime) |
| `std.encoding` | `hex`, `base64` and `base64_url`, and `from_hex` and so on for the way back |
| `std.csv` | `parse(text)` gives a list of rows, `write(rows)` a text. `Reader` reads a large file row by row |
| `std.crypto` | hashes, HMAC, random bytes, passwords and signed values, [see below](#keys-and-passwords-stdcrypto) |
| `std.random` | a fast generator that can repeat its numbers, and `shuffle`. Not for keys and passwords, which `std.crypto` is for |
| `std.sched` | `scope(s, workers)` runs tasks in an order that your own code decides, see [below](#schedulers-stdsched) |
| `std.mem` | `Pool<T>`, for values that refer to each other by keys |
| `std.test` | `MemFs`, `FakeNet`, `FakeClock`, `FakeRand`, `FakeEnv`, `FakeStdio` and `FakeLog`, `mock` and `orders`, for [tests](tests.md#stand-ins-of-the-library) |

```water
import std.json

fn port(text: Str) -> Int | json.JsonErr:
  let config = json.parse(text)?
  let port = config.get("port") else:
    return 80
  port.int() ?? 80
```

A test with files that are only in memory:

```water
import std.test

fn load(fs: cap Fs) -> Str | FsError:
  fs.read("conf/app.txt")

test "loads the settings":
  let fs = test.MemFs.new()
  fs.put("conf/app.txt", "dark mode")
  assert load(fs)? == "dark mode"
```

## HTTPS

```water
import std.http

cap GitHub = Net.limit(connect: "api.github.com:443")

fn zen(net: cap GitHub) -> Str | http.HttpErr | NetError:
  http.get("https://api.github.com/zen", net)?.body
```

* The server has to prove its name with a certificate that the system trusts. If it cannot, the program sends nothing, and the error is `NetError.Untrusted`.
* **On Linux** a program needs OpenSSL 3 or 4 (`libssl3` on Debian and Ubuntu, `openssl-libs` on Fedora) and the certificates (`ca-certificates`) where it runs.
  It looks for them when it opens the first encrypted connection, and without OpenSSL that is an error. Building needs neither.
* **On macOS** both are part of the system. Two things do not work there: an answer without `Content-Length` or chunks that is cut off on the way looks
  complete, where Linux gives `NetError.Closed`, and `net.finish` on an encrypted connection reaches the other side only with `close`.
* `SSL_CERT_FILE=company.pem ./program` trusts the certificates in that file as well, for servers with a certificate of your own.
* Requests name the program as `User-Agent: water`, unless the request has a header of that name. GitHub, for one, refuses requests without it.
* `http.get` does not follow redirects, and does not use a proxy.
* `net.connect_tls(host, port, timeout)` is the same for other protocols. Its `Conn` works like any other. A connection that begins without encryption
  cannot change to it.

## Pages: `std.html`

```water
import std.html

struct Post:
  id: Int
  title: Str
  is_new: Bool

fn card(post: Post) -> html.Html:
  html!:
    <article>
      <a href="/posts/{post.id}">{post.title}</a>
      {if post.is_new then html"<em>new</em>"}
    </article>

fn page(posts: [Post], draft: Str?) -> html.Html:
  html!:
    <main>
      {for post in posts:
        card(post)
      }
      <input name="title" value={draft} disabled={posts.is_empty()}>
    </main>

test "a title stays text":
  assert card(Post(id: 1, title: "<b>", is_new: false)).text().contains("&lt;b&gt;")
```

`import std.html` brings the macro `html` and the type `html.Html`. A `Str` is no `Html`, so a text cannot get into a page without being escaped.
`text()` gives the finished page, and `web.html(page(posts, None))` a response with it.

Tags that do not exist, are closed in the wrong order or not at all, and attributes that are there twice are errors of the compiler, at their place in the file.
Every tag has to be closed, also `<p>` and `<li>`, except those without a content, such as `<br>`. Names with a `-` and everything inside `<svg>` and `<math>` are not checked.

What a `{...}` takes depends on where it stands:

| Place | Takes |
| --- | --- |
| between tags | `Str`, `Int`, `F64`, `Html`, `[Html]`, and `None` for nothing |
| `title="a {x}"` | `Str`, `Int`, `F64` and `None` |
| `title={x}`, without quotes | the same and `Bool`. `false` and `None` leave the attribute out, and `true` gives only its name |
| the start of an address, such as `href="{x}"` or `src={x}` | `Str` and `None`. It becomes `about:invalid` if it starts with a scheme other than `http:`, `https:`, `mailto:` and `tel:` |
| further on in an address: `href="/find?q={x}"` | `Str`, `Int`, `F64` and `None`. All characters with a meaning in addresses are encoded, also `/` |
| `style="width: {x}px"` and `<style>` | `Int` and `F64` |
| `onclick="{x}"`, `<script>`, and attributes with code such as `x-data` | only `html.raw` |

* **Loops and conditions:** `for`, `while`, `if` and `match` give what their blocks give. A block can have other statements before that, and `continue` and `?` work.
  An `if` needs no `else`.
* **Components** are functions that return `Html`. One that has something inside takes it as a parameter of the type `Html`.
* **Scripts:** Escaping does not make a value safe in code. Put it into an attribute, `<main data-posts="{doc.write()}">`, and let the script read that.
* **`html.raw(text)`** is the way around all of this: it goes everywhere, and nothing is encoded or left out. In an attribute, its quotes are still escaped, which the browser
  undoes. Never call it with text from outside.
* `{{` and `}}` stand for braces, also in styles and scripts.
* An address may lead to any server. Check it yourself before it goes into the `src` of a `<script>`.

## Logging

`std.log` writes entries with a level, a message and values that have names. The log is a capability: a function that logs has `cap log.Log` in
its signature, and a library that does not ask for it cannot log.

```water
import std.log
import std.test

fn pay(order: Int, total: F64, log: cap log.Log):
  debug(log, "asking the bank", order: order)
  info(log, "order paid", order: order, total: total)

fn handle(id: Str, log: cap log.Log):
  with log: log.Log = context(log, request: id)
  pay(17, 12.5)

fn main(io: cap Stdio.stderr(), clock: cap Clock):
  with log: log.Log = log.text(log.INFO)
  handle("8f3a")

test "a payment is in the log":
  let kept = test.FakeLog.new()
  pay(17, 12.5, kept)
  assert kept.lines() == ["DEBUG asking the bank order=17", "INFO order paid order=17 total=12.5"]
```

```
2026-12-30T14:43:10.123Z INFO  order paid request=8f3a order=17 total=12.5
```

* **Levels:** `debug`, `info`, `warn` and `error` are macros, and the log comes first. If the log does not want the level, neither the message nor the
  values are computed. A function of your own with the same name hides the macro in that file.
* **Values** are a `Str`, `Int`, `F64`, `Bool`, `Duration` or `None`. Anything else is a compile error. Write `err: "{e}"` for an error, so that no struct gets into
  the log with more than you meant to write. `time`, `level` and `msg` are taken.
* **`context(log, name: value)`** is a log that adds these values to each entry, also in the functions that get it. If an entry has a value with the same
  name, that one counts.

| Function | Result |
| --- | --- |
| `text(min)` | a log for entries of the level `min` or above, on the standard error output. A terminal gets colors |
| `json(min)` | the same with a JSON object in each line: `{"time":"...","level":"INFO","msg":"order paid","order":17}` |
| `text_file(min, file)`, `json_file(min, file)` | the same for an open file, such as one from `fs.append(path)` |
| `at_least(min, log)` | passes on only entries of this level or above, for example to quiet a library |

* **Tasks:** Each entry is written at once and in one piece, so lines do not mix, and nothing waits in memory that a crash could lose. A slow disk or
  terminal holds up the task that logs.
* **What a value cannot do:** Line ends, control characters, bytes that are not UTF-8, and characters that hide or change the direction of text are written as
  `\n`, `\u001b` and the like. In `text`, a value with spaces, quotes or `=` stands in quotes. So a value cannot look like another line or another value.
* **A log that cannot be written** does not stop the program. For a file, `lost()` counts the entries, and once there is room again a line says how many
  are missing. On the standard error output they are lost without a sign, and a closed pipe ends the program, as it does for `io.eprint`.
* **A log of your own** is a handler for `log.Log` with `wants(level)` and `write(entry)`.
* A parameter with the name `log` hides the module in its function, so `log.INFO` does not work there. The macros do.

## JSON for structs: `@json`

```water
import std.json

@json
struct Note:
  id: Int
  text: Str
  tags: [Str] = []
  @key("createdAt")
  created: Int?

fn copy(note: Note) -> Note | json.JsonErr:
  let text = note.to_json()  # {"id":1,"text":"hi","tags":[],"createdAt":null}
  Note.from_json(text)?
```

`@json` adds the functions `to_json()` and `from_json(text)` to the struct. For lists there are `json.list(notes)` and `json.read_list<Note>(text)`.

* **Types:** `Str`, `Bool`, `Int`, `F64`, `Duration` as a text such as `"1h 30m"`, `json.Json` for anything, other structs and `enum`s with `@json`, and `[T]`, `T?` and `Map<Str, T>` of these. A map is an object, and its keys come in the order in which they were added.
* **An `enum`** with `@json` before it is a text with the name, such as `"Auto"` for `When.Auto`. Any other text is an error that lists the names: `expected "Auto", "Never" or "Always"`.
* **A type made with `new`** and `@json` before it is in JSON what is inside: `7` for `UserId(7)`. The error has its name: `` `UserId` must be a whole number``. It cannot have type parameters.
* **Missing keys** give the default of the field, or `None` for a `T?`. Without either, it is an error. Keys that the struct does not have are skipped.
* **Errors** say what is wrong and where: `` `id` must be a whole number`` with `line` and `col`.
* **`@skip`** before a field leaves it out, and so does `private`. If such a field has no default, the struct can only be written, and there is no `from_json`.

## Web backends: `std.web`

```water
import std.http
import std.json
import std.web

@json
struct Note:
  id: Int
  text: Str

@json
struct NewNote:
  text: Str

error NoNote:
  id: Int

cap Notes:
  fn find(id: Int) -> Note | NoNote
  fn add(text: Str) -> Note

cap Static = Fs.limit(read: "static/**")
cap Service = Notes + Static

routes app(req: http.Request, svc: cap Service) -> http.Response | NoNote | http.HttpErr:
  GET "/notes/{id: Int}" -> show(id)
  POST "/notes" -> add(req)
  GET "/static/{path..}" -> web.file("static", path, req, svc.static)

fn show(id: Int, notes: cap Notes) -> http.Response | NoNote:
  notes.find(id)?.to_json() |> web.json

fn add(req: http.Request, notes: cap Notes) -> http.Response | http.HttpErr:
  let new = web.read<NewNote>(req)?
  new.text |> notes.add |> .to_json() |> web.json |> .with_status(201)

fn run(net: cap Net, svc: cap Service) -> () | NetError:
  with site = http.App:
    fn handle(req):
      match app(req):
        res: http.Response -> res
        e: NoNote -> http.HttpErr(msg: "there is no note {e.id}", status: 404)
        e: http.HttpErr -> e
  http.serve(net.listen("127.0.0.1", 8080)?, http.Limits())
```

A `routes` block becomes an ordinary function. So its signature says what the requests may touch, each handler gets the capabilities that it asks for, and a test
calls it with `app(http.Request(url: "/notes/7"))`, without a network. [examples/server.water](../examples/server.water) is a whole server.

* **A line** is `METHOD "path" -> value`, or `METHOD "path":` with a block. `GET` also answers `HEAD`, and `ANY` every method. The first parameter is the request.
* **Holes:** `{name}` is one part of the path between slashes, decoded and not empty. `{id: Int}` fits only whole numbers. `{path..}` is everything that is left.
* **The most specific route is taken**, wherever it stands: `/notes/new` goes before `/notes/{id: Int}`, and that before `/notes/{name}`. Two routes that fit the same
  path are an error of the compiler if neither is more specific.
* **No route** is an `http.HttpErr` with the status 404, or 405 with an `Allow` header if another method would fit. A handler for `http.App` can return it as it is, so without errors of your own, `app(req)` is all that `handle` needs.

| Function | Does |
| --- | --- |
| `web.text(s)`, `web.html(page)`, `web.json(s)` | a response. `json` takes finished JSON: `note.to_json()`, `json.list(notes)` or `doc.write()` |
| `web.redirect(to)` | sends the browser on with a `GET`, for the answer to a form |
| `web.failed(e)` | an `HttpErr` as a plain text with its status and headers, as the server answers one. For an answer of your own, use `match` |
| `web.read<T>(req)` | the body as a struct with `@json`, or an `HttpErr` with the status 400 |
| `web.file(dir, path, req, fs)` | a file from a folder, with its type and an `ETag`, so that a browser loads it only once. Folders give their `index.html`, and names that start with a dot are not found |
| `web.Logged.new(app, log, clock)` | an `http.App` that writes an entry into the [log](#logging) for each request, with its method, path, status and time |

`http.Request` has `query(name)`, `form(name)` and `cookie(name)`, which are decoded, and `http.Response` has `with_status(n)`, `with_header(name, value)` and
`with_cookie(http.Cookie(name: "theme", value: "dark"))`. Cookies are `HttpOnly` and `SameSite=Lax` if you do not say otherwise, and `max_age: 24.h` lets one
stay when the browser closes.

`http.serve(net.listen("127.0.0.1", 8080)?, http.Limits())` runs the server. It gets the handler for `http.App` and `net` from around the call. What should happen around every
request is an `App` around an `App`, as `web.Logged` is.

* **Errors:** `handle` returns a `Response` or an `http.HttpErr`, which the client gets with its status, headers and message. One that comes from a request to another server, by `http.get`, `post` or `send`, is
  a 502 without the message, which can have an address in it that is nobody's business. `web.Logged` writes it into the log as `reason`.

* `http.Limits(body: 1.mb, timeout: 10.s, tasks: 256, finish: 8.s)` limits the size of a body, each wait for a client, how many connections are open at once, and the time for the last answers. There is no limit for
  the time that a handler takes.
* `http.Limits(memory: 16.mb)` limits what the handler may have in memory for one request. Over it, the client gets the status 500, as after any other crash in a handler, and all other requests go on. The
  request itself does not count. Without `memory` there is no limit. See [`catch.limit`](syntax.md#crashes-and-catch) for what counts.
* **Memory:** a connection that waits for its next request takes about 2 KiB. It has no stack and no buffer, and the text of the last request is gone. A task takes over, with a stack
  ([syntax.md](syntax.md#29-structured-concurrency-cap-scope-and-chant)), as soon as something arrives, so memory depends on how many requests are answered at the same time. With a scheduler of
  your own, or in `Scope.threads()`, a waiting connection keeps its stack. While the handler runs, the request is in memory once: its texts are parts of what was read, without copies. What a
  handler keeps of them longer is a copy. A body that arrives in pieces can take half more than its size until it is answered, so with large bodies one and a half times `body` times `tasks` is
  what the server should have room for. The operating system has buffers of its own for each connection, which do not count as memory of the program.
* **Stopping:** With `SIGTERM` or Ctrl-C, `serve` takes no more connections, finishes the answers that are being made, and returns, so that `main` goes on after it. What is not done after `finish`
  is cut off. A container is usually killed 10 seconds after `SIGTERM`, so `finish` should be shorter than that. See [syntax.md](syntax.md#when-the-system-stops-the-program).
  `net.stop(l)` does the same from inside the program, but waits for all answers.
* **A crash in a handler ends only its request**, such as an index out of range or a number that does not fit. The client gets the status 500 without the reason, the reason goes to
  the standard error, and all other requests go on. `web.Logged` writes it into the log instead, as `crash` and `at`. See [syntax.md](syntax.md#crashes-and-catch) for what cannot be
  caught. A handler that crashes while it holds a value from a channel leaves the others waiting for it.
* There is no TLS and nothing against forged requests except the `SameSite` of cookies. Uploads of files (`multipart/form-data`) are not taken apart.

## Dates and times: `std.time`

| Type | Is |
| --- | --- |
| `Moment` | a point in time, the same everywhere. `ns` is the number of nanoseconds since 1970 |
| `Date` | a day in the calendar: `time.Date(year: 2026, month: 12, day: 30)` |
| `DateTime` | what a calendar and a clock on the wall show, without saying where |
| `Zone` | turns a `Moment` into a `DateTime` and back |
| `Duration` | a span: `90.s`, `2.h`, see [syntax.md](syntax.md#times-duration) |

```water
import std.time

fn invite(day: time.Date, zone: time.Zone) -> Str | time.TimeError:
  let start = zone.moment(time.DateTime(date: day, hour: 18, minute: 30))?
  start.format("[weekday], [day plain] [month name], [hour]:[minute]", zone)

fn is_fresh(made: time.Moment, clock: cap Clock) -> Bool:
  time.now().since(made) < 10.m

test "in the evening":
  let berlin = time.rule_zone("CET-1CEST,M3.5.0,M10.5.0/3")?
  assert invite(time.Date(year: 2026, month: 7, day: 3), berlin)? == "Friday, 3 July, 18:30"
```

Only reading the clock needs `cap Clock`: `time.now()` for the moment it is, and `time.start()` for measuring. `watch.elapsed()` gives the span since
`let watch = time.start()`, by the clock that nobody can set back.

**Calculating.** `moment.add(90.s)` and `a.since(b)` work with spans, and dates with days and months: `add_days`, `add_months`, `add_years`, `days_until`. One month after
31 January is the last day of February. A day is no span, because some have 23 or 25 hours. For the same time tomorrow, use `zone.local(moment).add_days(1)`, and
then `zone.moment(...)`. A `Date` also has `weekday()`, `week()` and `day_of_year()`.

**Formats** name the parts in brackets, and `[[` stands for `[`. The same ones work for reading, with `time.parse`, `time.parse_date` and `time.parse_datetime`.

| Names | For 9 March 2026, 07:05:02.25 |
| --- | --- |
| `[year]`, `[year 2]` | `2026`, `26` |
| `[month]`, `[month plain]`, `[month name]`, `[month short]` | `03`, `3`, `March`, `Mar` |
| `[day]`, `[day plain]`, `[weekday]`, `[weekday short]` | `09`, `9`, `Monday`, `Mon` |
| `[hour]`, `[hour plain]`, `[hour 12] [am]` | `07`, `7`, `07 AM` |
| `[minute]`, `[second]`, `[fraction]` | `05`, `02`, `.25`, and nothing at a full second |
| `[ms]`, `[us]`, `[ns]` | `250`, `250000`, `250000000` |
| `[offset]`, `[offset plain]`, `[zone]` | `+04:00` or `Z`, `+0400`, `CET`. `[zone]` cannot be read, because these names are not unique |

* An unknown name in a format stops the program, so do not take formats from outside. A text that does not fit the format is a `TimeError`.
* `time.parse` needs an `[offset]`, because without one a text does not say which moment it is. For such a text, use `zone.moment(time.parse_datetime(text, format)?)`.
* `moment.rfc3339()` writes `2026-12-30T14:42:54Z`, and `time.parse_rfc3339(text)` reads it with any offset. `moment.format(time.RFC3339, zone)` writes it with the one of a zone.
* `moment.http()` and `time.parse_http(text)` are for headers such as `Expires` and `Last-Modified`.

**Zones** by name come from the data of the system, so the signature has to say that:

```water
import std.time

fn shown(at: time.Moment, name: Str, fs: cap Fs.limit(read: "/usr/share/zoneinfo/**")) -> Str | time.TimeError | FsError:
  let zone = time.zone(name)?
  at.format("[day].[month].[year] [hour]:[minute] [zone]", zone)
```

* `time.UTC` is there without that, and so are `time.fixed(4 * 3600)`, always 4 hours ahead, and `time.rule_zone("CET-1CEST,M3.5.0,M10.5.0/3")`, a rule for each year as in the variable `TZ`.
* A system without the folder, such as a small container, has no zones. `time.read_zone(name, data)` takes the content of such a file, which can be a part of
  the program with `std.embed`.
* **When clocks change**, some times do not exist and others come twice. `zone.moment(t)` always finds one: a skipped 02:30 becomes 03:30, and of two it is
  the first. `zone.moments(t)` gives all: none, one or two.
* Each `time.zone` reads a file, so keep the `Zone`. Changes of the data arrive with the next one.

**Limits.** Years go from 0 to 9999, and a `Moment` from 1677 to 2262, which is what 64 bits of nanoseconds have room for. Numbers and texts from outside give a `TimeError` if they do not fit:
`time.date(y, m, d)`, `time.from_unix(seconds)` and everything that reads. Calculating beyond the limits, or with a `Date` that does not exist, stops the program, like an `Int` that does not
fit. Leap seconds are read as the second after them. Dates before 1582 go by today's calendar, not by the one of their time. Names of months and weekdays are English.

## Regular expressions: `std.regex`

```water
import std.regex

@re"(?<hour>\d\d):(?<minute>\d\d)( (?<zone>[A-Z]{3,4}))?"
struct Time:
  hour: Str
  minute: Str
  zone: Str?

fn tidy(text: Str) -> Str:
  re"\s+".replace(text, " ")

fn hide(text: Str) -> Str:
  re"(\w)\w*@(\S+)".replace_with(text, m => "{m.group(1) ?? ""}***@{m.group(2) ?? ""}")

fn count(pattern: Str, text: Str) -> Int | regex.RegexError:
  regex.compile(pattern)?.all(text).len()

test "times and mails":
  assert Time.all("09:30 CET, then 14:05").map(t => t.hour) == ["09", "14"]
  assert hide("mail ann@example.com") == "mail a***@example.com"
  assert count("t[eo]a", "tea toa tia")? == 2
```

* **`re"..."`** is a pattern that is checked while the program is compiled, with errors at their place in it. The table for the search is made then, too. Backslashes
  are not doubled. A value cannot stand in it. With `re!:` a pattern goes over several lines, where spaces do not count and `#` starts a comment.
* **`@re"..."`** before a struct fills its fields with the groups of the same name, and adds `find(text)` and `all(text)`. A group that a match can do without
  needs a `Str?`. A field without a group needs a default.
* **`regex.compile(pattern)`** is for patterns from outside. A `RegexError` has a `msg`, and `at` counts the characters before the mistake. `regex.escape(text)` makes a pattern
  that matches just this text.

| Function of a pattern | Result |
| --- | --- |
| `matches(text)` | whether there is a match somewhere in the text. For the whole text, write `^...$` |
| `find(text)` | the first match, or `None` |
| `all(text)` | a list of all matches, which do not overlap |
| `replace(text, new)`, `replace_with(text, m => ...)` | the text with something else in place of each match. `new` is plain text, without a meaning for `$1` |
| `split(text)` | the parts between the matches |

A `Match` has `text`, and `from` and `to`, its place in bytes. `group("name")` and `group(1)` are a `Str?`. Asking for a group that the pattern does not have stops the program.

* **The syntax** is the usual one: `[a-z]`, `(?:...)`, `(?<name>...)`, `*`, `+?`, `{2,3}`, `^`, `$`, `\b`, `\p{L}`, `\x{1F600}` and so on. Of several ways to match from the same place,
  the first one in the pattern counts. `.` is any character but a new line.
* **Flags** stand in the pattern: `(?i)` ignores case, in all alphabets. With `(?m)`, `^` and `$` stand for each line, with `(?s)` `.` is also a new line, and `(?x)` skips spaces and comments.
  `(?i:...)` is only for a part.
* **`\w`, `\d`, `\s` and `\b` mean ASCII**, so `\w+` finds `n` in `één`. `(?u)` makes them mean all of Unicode, and so does `regex.Options(unicode: true, ignore_case: true).compile(pattern)`.
  `(?-u)` reads single bytes, for data that is not UTF-8.
* **Time and memory have limits**, also if a stranger wrote the pattern: a search takes no longer than the length of the text times the size of the pattern allows. A pattern that would get too large is a `RegexError`.
  Reading a pattern takes longer the longer it is, so limit its length. For this reason there is no `(?=...)`, `(?<!...)` or `\1`.

A program with `regex.compile` contains the tables of Unicode, about 120 KB, whose license asks for its notice. It stands before the tables in
[std/regex_sets.water](../std/regex_sets.water). With only `re"..."` they are not in the program.

## Tables: `std.csv`

```water
import std.csv

fn total(text: Str) -> F64 | csv.CsvErr | ParseError:
  let rows = csv.parse(text)?
  let price = rows[0].position(name => name == "price") ?? 0
  var sum = 0.0
  for row in rows[1..]:
    sum += row[price].parse_float()?
  sum
```

Every row has to have as many cells as the first one, so `row[price]` is always there. `csv.Format(sep: ';', uneven: true)` changes the separator and this
rule, and has the same `parse` and `write`. A cell that starts with `=` is a formula for some programs that open such files, so be careful with cells that
strangers wrote.

## Keys and passwords: `std.crypto`

| Function | Does |
| --- | --- |
| `sha256(data)`, `sha512(data)` | a hash of 32 or 64 bytes. `Sha256.new()`, `add!(part)` and `done()` do it in parts |
| `hmac_sha256(key, data)`, `hmac_sha512(key, data)` | proves that `data` comes from somebody with the key |
| `same(a, b)` | whether two secrets are equal, without showing by the time it takes where they differ. Use it instead of `==` |
| `random(n)`, `token()` | `n` random bytes, or a random text of 43 characters. Both need `cap Rand` |
| `hash_password(password)` | what to store instead of a password. Needs `cap Rand` |
| `check_password(password, stored)` | `Bool`, or `BadHash` if `stored` is damaged |
| `Key.new()`, `Key.from_text(text)`, `key.text()` | a key for signed values, to store as text |
| `key.sign(name, value, lasts)`, `key.open(name, signed)` | a value that others keep but cannot change, such as a cookie. Both need `cap Clock` |

Hashes and random bytes are bytes, so `data |> crypto.sha256 |> encoding.hex` is the way to print one.

```water
import std.crypto

fn sign_up(password: Str, rand: cap Rand) -> Str:
  crypto.hash_password(password)

fn log_in(user: Int, password: Str, stored: Str, key: crypto.Key, clock: cap Clock) -> Str? | crypto.BadHash:
  return None if not crypto.check_password(password, stored)?
  key.sign("session", "{user}", 7 * 24 * 3600.s)

fn user_of(cookie: Str, key: crypto.Key, clock: cap Clock) -> Str | crypto.SignedErr:
  key.open("session", cookie)
```

* **Passwords** are hashed with Argon2id, 19 MB of memory and 2 passes, which takes about 40 ms in a program built with `--release` and five times that
  without. Each call takes that memory, so limit how many run at once. `crypto.Argon2(memory: 64.mb, passes: 3).hash(password)` costs more, and `made(stored)` says
  whether a stored text has these settings. The text is the usual `$argon2id$v=19$m=19456,t=2,p=1$...`, which other languages read, too.
* **Signed values** can be read by everybody; they are not encrypted. `open` gives `SignedErr.Forged` or `SignedErr.Expired` if something is wrong, also if the value was
  signed under another name. A key has 32 bytes at least. A value counts until its time is over: to end a session early, the program has to remember that itself. To
  change keys, sign with the new one and try both for a while: `new.open("session", cookie) ?? old.open("session", cookie)?`.
* **Randomness** comes from the system through `cap Rand`. No limit and no setting makes it predictable. Only a stand-in in a test does, and that has to be passed on purpose.

**What this does not protect against**

* Nobody has audited it. It is written in Water and gives the same results as the official examples of each algorithm.
* The code compares, signs and encodes without branches or places in memory that depend on a secret, but the compiler does not promise to keep it so. As the algorithm wants it, the second half of
  Argon2id reads places that depend on the password, which another program on the same processor may notice through the cache.
* Secrets stay in memory after their use, until something else is written there. A `Str` with a key can also be printed, unlike a `Key`, whose text is `Key(..)`.
* If a login answers sooner for a name that does not exist, it shows which names do. Check the password against some stored text in that case, too.
* There is no encryption, SHA-1 or MD5.

## Packed data: `std.gzip`

`pack(text)` makes a text shorter, in the format of `.gz` files, and `unpack(data)` is the way back:

```water
import std.gzip

fn both(page: Str) -> Str | gzip.GzipError:
  let small = gzip.pack(page)
  gzip.unpack(small)
```

`Writer` and `Reader` do the same step by step. Their fields are the options, also for a whole text:

| Option | Values |
| --- | --- |
| `Writer(level:)` | `Level.Fast`, `Level.Normal` or `Level.Small`. `Normal` if it is left out |
| `Writer(format:)`, `Reader(format:)` | `Format.Gzip`, `Format.Zlib`, which HTTP calls `deflate`, or `Format.Deflate` for the packed data alone. `Gzip` if it is left out |
| `Reader(max:)` | the longest result in bytes, 64 MB if it is left out |

```water
import std.gzip

fn options(page: Str) -> Str | gzip.GzipError:
  let small = gzip.Writer(level: gzip.Level.Small, format: gzip.Format.Zlib).pack(page)
  gzip.Reader(max: 1.gb, format: gzip.Format.Zlib).unpack(small)
```

1 KB from outside can become 1 MB, so `max` counts everywhere, and more is `GzipError.TooLarge`. Data that was changed or cut off is `GzipError.Damaged`.
Several gzip files in a row are one text, as `gzip` itself has it.

A file of any size, with only a small part of it in memory:

```water
import std.gzip
import std.io

fn pack_file(from: Str, to: Str, fs: cap Fs) -> () | FsError | IoError:
  let a = fs.open(from)?
  let b = fs.create(to)?
  with out: io.Sink = io.FileSink(file: b, fs: fs)
  var z = gzip.Writer()
  while true:
    let part = fs.read_part(a, 64.kb)?
    break if part == ""
    z.write!(part, out)?
  z.finish!(out)?
  fs.close(a)
  fs.close(b)
```

Without `finish!` the end is missing. `flush!` sends what is there so far, so that the other side can unpack it at once. For reading, `z.read!(most, from)` gives the
next bytes and an empty text at the end. `gzip.source(gzip.Reader(), packed)` is an `io.Source` for everything that reads from one, such as `io.Reader` for the
lines of a packed log. What it gives before an error comes from data whose checksum was not compared yet.

## Schedulers: `std.sched`

`Scope.default()` decides by itself which task runs next. `sched.scope(s, workers)` asks `s` instead, which is anything that implements `sched.Scheduler`:

```water
import std.sched

# The task that has been ready for the longest time runs next.
struct RoundRobin:
  private waiting: Chan<sched.Task>

  fn new() -> RoundRobin:
    RoundRobin(waiting: Chan.new<sched.Task>(10_000))
impl sched.Scheduler for RoundRobin:
  fn ready(self, task: sched.Task):
    let _ = self.waiting.send(task)
  fn next(self, worker: Int) -> sched.Task?:
    match self.waiting.try_recv():
      t: sched.Task -> t
      _ -> None

fn main(io: cap Stdio):
  with scope = sched.scope(RoundRobin.new(), 1)
  for name in ["a", "b", "c"]:
    scope.spawn io.print(name)
```

* **`ready(task)`:** the task can go on. This is called when it starts, and each time when what it waited for is there.
* **`next(worker)`:** what the worker with this number runs now, or `None`. After `None` it is asked again when there is something new. The task runs until it
  waits, so nothing takes a worker away from a task that computes.
* **Workers:** each has a thread of its own. With one worker, only one task runs at a time, and the order is the one that `next` gives. With several,
  both functions are called at the same time from different threads. Channels and `AtomicInt` are made for that.
* **`sched.Task`** has a number, `id`, and is good for one run. A scheduler that gives a task twice, or one that is not ready, stops the program. A task that it
  never gives never ends, and neither does the block of the scope.
* **Blocking:** a task that waits for a file or for C code holds its worker. With `Scope.default()` another thread takes over.

### Finding the order that goes wrong

`sched.Random.new(seed)` is a scheduler for tests. Any task that is ready goes next, and the same seed gives the same order again. Tasks change where one of them waits, and before each
use of a [lock](syntax.md#shared-values-cap-sync). So a test can go through many orders and find a mistake that hardly ever shows otherwise:

```water
import std.sched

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

fn run(seed: Int, stock: Mutex<Int>, sold: Mutex<Int>, sync: cap Sync):
  with scope = sched.scope(sched.Random.new(seed), 1)
  scope.spawn two_buyers(stock, sold)

test "the last one is sold once" (seed: Int, sync: cap Sync):
  let stock = Mutex.new(1)
  let sold = Mutex.new(0)
  run(seed, stock, sold)
  assert sync.lock(sold, n => n) == 1
```

```
FAIL  the last one is sold once  (after 5 inputs, shrunk to:)
      seed = 0
      shop.water:26:3: assertion failed: 2 == 1
0 passed, 1 failed
```

* **One worker, and one task that starts the others**, as `two_buyers` does here. What is started from outside comes in while the worker already runs, so its order can differ.
* **What waits for the time or the network** is ready when those say so, in whatever order that is. The other fakes of `std.test` do not wait. A `FakeClock` waits in such tasks until no other can go on, see [tests.md](tests.md#time).
* **`orders 100:` from `std.test` does all of this**, and shows what ran when an order fails: see [tests.md](tests.md#tasks).
* **It tries orders, not all of them.** A mistake that needs a rare order can stay hidden.

## Proofs: `std.proof`

A test tries some inputs. A proof is about all of them:

```water
import std.proof

fn search(xs: [Int], x: Int) -> Int?:
  var low = 0
  var high = xs.len()
  while low < high:
    invariant:
      0 <= low <= high <= xs.len()
      all i in 0..low: xs[i] < x
      all i in high..xs.len(): xs[i] > x
    let mid = low + (high - low) / 2
    if xs[mid] == x:
      return mid
    if xs[mid] < x:
      low = mid + 1
    else:
      high = mid
  None

fn is_sorted(xs: [Int]) -> Bool:
  all i in 0..xs.len(), j in i..xs.len(): xs[i] <= xs[j]

@proof(search)
fn search_is_right(xs: [Int], x: Int):
  assume(is_sorted(xs))
  match search(xs, x):
    i: Int:
      assert xs[i] == x
    None:
      assert not xs.contains(x)
```

`@proof(search)` says which function the proof is about.

The compiler turns the function and all that it calls into questions for [Z3](https://github.com/Z3Prover/z3), a program that you install yourself. `project.water` has to
allow it:

```water
macros:
  proof:
    caps: [Proc.limit(exec: "z3")]
```

`build`, `run`, `check` and `test` then stop if a proof fails, and mostly say for which values:

```water
fn middle(a: Int, b: Int) -> Int:
  (a + b) / 2

@proof(middle)
fn middle_is_between(a: Int, b: Int):
  assume(0 <= a <= b)
  let m = middle(a, b)
  assert a <= m <= b
```

```
main.water:4:6: error[E094]: the result can be too large or too small for `Int` in a call from `middle_is_between`, for example with a = 1, b = 9223372036854775807
```

With `a + (b - a) / 2` it holds.

* **`@proof(search, other.find, Range.size)`** names functions, also those of other modules and of structs. Each has to exist, and the proof has to call it, itself or through
  others. An editor then shows the proof above the function, if both are in the same file. `@proof` alone works too.
* **What is shown:** each `assert` in the proof and in the functions that it calls, and that nothing there stops the program: no result that does not fit into its
  type, no index outside of a list, no division by zero, no `expect` without a value and no `panic`.
* **`assume(x)`** leaves out all inputs for which `x` is false or stops the program. If none are left, that is an error, because everything would be true then.
* **With a block**, `invariant:` and `assume:` take one condition in each line, and all of them have to be true. An error names the line. `invariant(x)` is short for a single one.
* **[`all i in 0..n: ...`](syntax.md#all-and-any)** says that something is true for each number, or each item of a list, and `any` that it is for one of them. `xs.all(...)`,
  `xs.any(...)` and `xs.contains(x)` say it about a list, and `proof.all(0, n, i => ...)` and `proof.any` about numbers.
* **All pairs or only neighbors:** `is_sorted` above compares every pair. The solver often needs that: with `all i in 0..xs.len() - 1: xs[i] <= xs[i + 1]` it would first have to find
  out that this goes on from neighbor to neighbor, and gives up. Code that runs is the other way round: all pairs take long for a long list. That
  counts in an `assert`, and in `assume` and `invariant` only in tests.
* **Loops:** a proof knows about a loop only what each `invariant` at the start of its body says. Each has to be true when the loop starts, and still be true
  after a step if it was before. In a `for i in a..b`, that is so with `i = a` first and with the next `i` after each step, so it can say `out.len() == i`. A `for` that
  counts over at most 33 numbers which stand in the source needs no `invariant`, because all its steps are looked at.
* **That a loop ends is not shown.** Neither is how long something takes or how much memory it needs.
* **In the program, nothing is left.** A proof is not a part of it, and `invariant` and `assume` do not run. Checks such as those of an index stay.
* **`water test` checks each `invariant`,** also without Z3 and without a proof: before every step, and once more after the last one. In a `while`, that is each time before
  its condition runs. A wrong one makes the test fail with its line and both sides of a comparison, such as `main.water:8:7: invariant failed: 5 <= 4`. After `break` and
  `return` it is not checked. An `invariant` with `all` looks at the whole range in every step. With 10,000 items that takes 0.1 s, and with 50,000 already 1.4 s, so
  give such a loop short lists in tests, or let Z3 [prove the test](#a-test-that-is-also-a-proof).
* **What a proof can use:** `Bool`, integers, `Char`, texts, lists, structs, `enum`s, types made with `new`, unions, `None` and errors, `match`, and functions without capabilities that do not call themselves. Not yet:
  floats, maps, arrays of a fixed size, groups of errors, `&`, `|`, `^` and shifts, functions as values that are not written in the call, and functions that another macro changes. The error says what it is.
* **Texts** are bytes for a proof, as they are for the program: `s.len()` counts bytes, and `s` can have some that are no characters. In the values of an error, such a byte looks like `<ff>`.
  A proof knows `+`, `"{x}"`, `str(...)`, `s[i]`, `s[a..b]`, `==`, `len`, `is_empty`, `starts_with`, `ends_with`, `contains`, `find`, `trim`, `lower`, `upper`, `repeat`, `split`, `parse_int` and
  `text()` of a list of bytes. Others, such as `replace`, `join` and `<`, not yet. `split`, `parse_int` and several texts that are put together are the hardest for the solver, so
  give each of them its own proof. Z3 4.8.12, 4.13.3 and 5.5 are tested, and a newer one decides more questions about texts.
* **Time:** Z3 thinks about each question for up to 5 seconds. `proof.timeout(seconds: 30)` as the first line of a proof changes that. The time limit for macros holds for
  the whole proof, so `--macro-timeout=60` may be needed as well. If Z3 cannot decide, the proof fails. An `assert` for a step on the way often helps, because what
  has been shown once counts for the lines after it.
* **Again and again:** a proof that held is not repeated until it, something that it uses, or Z3 changes. `--no-proofs` leaves all of them out. Proofs in a library count
  only when you work on the library itself.

### Proofs in an editor

The language server runs proofs by itself, those in front of functions and those in front of tests:

* **When:** about 0.3 seconds after the last change, one after the other. Only those run whose code has changed, or something that they use. If you type on, Z3 stops at once, and completion and
  errors do not wait for it.
* **Above each proof**, and above each function that it names, an editor shows `proving ...`, `proven`, `wrong`, `not proven` if Z3 could not decide it, or `not provable yet` if the
  proof uses something that proofs cannot.
* **A wrong proof** is an error at its place in the code, with values. One that is undecided is a warning. A test that cannot be a proof still runs, so that is only a note.
* **Without Z3**, one note at the first proof of the file says so.
* **Off:** `water.proofs.background` in the settings of VS Code. Another editor sends `{"proofs": {"background": false}}` as `initializationOptions`, or in `water` with
  `workspace/didChangeConfiguration`. In a folder that is not trusted, and with `water lsp --no-macros`, no proof runs.

### A test that is also a proof

`@proof` can stand in front of a [test with random values](tests.md#random-values), too:

```water
import std.proof

fn middle(a: Int, b: Int) -> Int:
  (a + b) / 2

@proof(middle)
test "the middle is between" (a: Int, b: Int):
  assume(0 <= a <= b)
  assert a <= middle(a, b) <= b
```

```
FAIL  the middle is between  (with values from the proof:)
      a = 1
      b = 9223372036854775807
      main.water:4:6: 1 + 9223372036854775807 does not fit in `Int`
0 passed, 1 failed, 1 not proven
```

With `a + (b - a) / 2`:

```
ok    the middle is between  (proven)
1 passed, 0 failed, 1 proven
```

* **`water test` asks Z3.** `build`, `run` and `check` do not, and so need no Z3 for such tests. They only look whether the names in front of the test exist.
* **If Z3 finds values for which the test is false**, the test runs with exactly these, and you see what the program really does.
* **It can pass with these values**, and then the report says why. A proof knows about a loop only what its `invariant` lines say, so it may think of steps that never happen. And
  it looks at all numbers of an `all` or `any`, which stop at the first answer when they run.
* **Without a proof, the test runs as any other,** with 200 random inputs, and the report says why it is not proven: Z3 is not installed, `project.water` does not allow it, a loop
  needs an `invariant`, or the test uses something that a proof cannot, such as floats.
* **A test that passes often needs more to be proven.** Where Z3 gives up, an `assert` for each step of a calculation helps, or an `invariant` in a loop.
* **`water test --require-proofs`** makes such a test fail if it is not proven. That is for the place where a proof has to be there, such as the tests before a release.
* **A proven test runs too.** That costs little, and shows what a proof leaves out, such as a loop that never ends. If it fails, the report says that the mistake may be in
  `std.proof`. An `invariant` at the start of a loop is not checked again if it can take long, because it has `all`, `any` or a call. This is only for the proven test: another
  one that calls the same function checks it, since a proof counts only for the inputs that its `assume` lets through.
* **`?`** makes a test fail on an error, so the proof has to show that there is none.
