# Library

What is there without an `import`, and what the modules of `std` add. Editors show the same with `water lsp`, and the source in
[std/](../std) has a comment for each function.

## Texts

A `Str` is a row of bytes, usually UTF-8. `s[i]` is a byte, and `s[a..b]` a part of the text without a copy.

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

`str(a, b)` makes a text of any values, with spaces in between, and `"{a}: {b}"` puts them into one.

## Lists

| Function | Result |
| --- | --- |
| `len()`, `is_empty()`, `contains(x)` | |
| `get(i)` | the item, or `None`. `xs[i]` stops the program if there is none |
| `map(f)`, `filter(f)`, `fold(start, f)`, `each(f)` | |
| `any(f)`, `all(f)` | whether `f` is true for one item, or for all |
| `position(f)` | the first place where `f` is true, or `None` |
| `sort()`, `sort_by(before)`, `reverse()` | a new list |
| `join(sep)` | for texts: all in one |
| `text()` | for bytes: the text |
| `push!(x)`, `pop!()`, `swap!(i, j)`, `clear!()` | change the list itself |

```water
fn first_long(names: [Str], n: Int) -> Str?:
  let i = names.position(name => name.len() > n) else:
    return None
  names[i]
```

`Map<K, V>()` is a hash map: `set!(key, value)`, `get(key)`, `has(key)`, `remove!(key)`, `len()`, `keys()`, `values()`, `clear!()`. `min`, `max` and
`replace(&place, new)`, which gives the old value, work with any type. Floats have `sqrt`, `floor`, `ceil`, `trunc` and `abs`.
`Array<T, N>`, `Simd<T, N>` and the functions for bits are in [details.md](details.md#rules-the-syntax-specification-does-not-cover).

## Files: `cap Fs`

Everything here can fail with an `FsError`, except `close`.

| Function | Does |
| --- | --- |
| `read(path)`, `write(path, data)` | a whole file |
| `map(path, in: arena)` | a whole file as a part of the memory, without a copy of it |
| `open(path)`, `create(path)`, `append(path)` | give a `File` for the functions below |
| `read_part(file, max)` | the next bytes. An empty text means the end |
| `read_next(file, &text, keep, max)` | the same, but onto the end of a text that is there already, of which it keeps what follows `keep`. Returns the number of bytes. Quicker for large files |
| `write_part(file, data)`, `close(file)` | |
| `list(path)` | the names in a folder, sorted |
| `entries(path)` | the names and what each one is, in no order. Quicker than `list` and `info` |
| `info(path)` | size, times, and whether it is a file or a folder. `device` and `inode` are equal for two paths to the same file |
| `real_path(path)` | where the path leads, from the root and without links |
| `make_dir(path)`, `remove(path)`, `rename(from, to)` | `remove` takes a file or an empty folder |

```water
fn folders(path: Str, fs: cap Fs) -> [Str] | FsError:
  fs.entries(path)?.filter(e => e.is_dir).map(e => e.name)
```

`map` is quicker than `read` for a large file, because nothing is copied and the system only loads what the program looks at. The text stays until the
arena ends, and without an arena `map` is an error (`E138`). If somebody changes the file in the meantime, the program sees the changes. If somebody
makes it shorter, looking at what is gone stops the program, except on macOS, which can still show the old text. Pipes and other things that are not ordinary files are read as with `read`.

```water
fn count(path: Str, fs: cap Fs) -> Int | FsError:
  arena scratch:
    let text = fs.map(path, in: scratch)?
    text.split("\n", in: scratch).len()
```

## The rest of the system

* **`cap Stdio`:** `print(text)` and `eprint(text)` add a line end, `write(data)` does not. `read_line()` is `None` at the end, and `read(max)` reads
  bytes. `stream(1)` tells whether the output is a terminal, a file or a pipe; 0 is the input, and 2 the errors.
* **`cap Env`:** `args()`, `get(name)`, `program()`, `platform()`, and `cores()`, how many tasks can run at the same moment. In a container with a CPU limit, that is the limit.
* **`cap Clock`:** `now()` since 1970, `monotonic()` for measuring, and `sleep(ns)`. All are nanoseconds, so `clock.sleep(50.ms)` works.
* **`cap Proc`:** `run(command)`, and `capture(command, input)` for the output. `start`, `send`, `receive` and `stop` are for a program that runs next to
  this one. A command is a list such as `["git", "status"]`, and there is no shell in between. `exit(code)` ends this program.
* **`cap Net`:** TCP with `connect`, `listen`, `accept`, `read`, `write` and `close`, and UDP with `open_udp`, `send_to`, `receive` and `close_udp`. `connect_tls` is
  a `connect` that encrypts, see [below](#https).
* **`cap Rand`:** `bits()` gives 64 unpredictable bits.
* **`cap Eval`:** `eval(code, env: {name: value}, caps: [])`, see [permissions.md](permissions.md#eval-code-from-outside).
* **`cap Scope`:** tasks, and `Chan<T>` between them, see [syntax.md](syntax.md) 2.9. `AtomicInt` is a number that tasks share.

```water
fn took(work: fn(), clock: cap Clock) -> Int:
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
| `std.json` | `parse(text)` gives a tree, `write()` and `pretty()` turn it back into text. `Reader` copies nothing, `Stream` reads from a file or connection |
| `std.http` | an HTTP/1.1 client, also for `https:`, and a server without TLS. `get`, `post`, `send` and `serve` |
| `std.log` | a log with levels and named values, for people or as JSON, see [below](#logging) |
| `std.http` | an HTTP/1.1 client and server, without TLS. `get`, `post`, `send` and `serve` |
| `std.html` | `html!:` makes a page and checks it while the program is compiled, see [below](#pages-stdhtml) |
| `std.cli` | a `command` block makes a struct and its `parse` function, with `--help` |
| `std.bytes` | `find`, `rfind`, `count` and `find_any` for single bytes, 16 at a time |
| `std.embed` | `embed("assets/logo.png")` puts a file into the program, `embed_dir("assets")` a folder. `project.water` says which ones they may read |
| `std.random` | a fast generator that can repeat its numbers, and `shuffle`. Not for keys and passwords |
| `std.mem` | `Pool<T>`, for values that refer to each other by keys |
| `std.test` | `MemFs`, `FakeNet`, `FakeClock`, `FakeRand`, `FakeEnv`, `FakeStdio` and `FakeLog`, for tests |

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
`text()` gives the finished page: `http.reply(page(posts, None).text(), "text/html; charset=utf-8")`.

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
  An `if` needs no `else`. After a block, a hole has to end, so write `if a then b else c` or `match` where both cases give something.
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
  values are computed. They hide functions of your own with the same names.
* **Values** are a `Str`, `Int`, `F64`, `Bool` or `None`. Anything else is a compile error. Write `err: "{e}"` for an error, so that no struct gets into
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
