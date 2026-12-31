"""Makes the plain pages in site/public/docs from the README, docs/ and the comments in std/: HTML and a little style, no scripts."""
import html, json, re, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GITHUB = "https://github.com/gloomweaver/water"
SYNTAX, DETAILS, RULES, LIBRARY, README, CODE = "docs/syntax.md", "docs/details.md", "docs/permissions.md", "docs/library.md", "README.md", "editors/vscode/README.md"
GUIDE, TESTS, C = "docs/guide.md", "docs/tests.md", "docs/c.md"

# What the docs next to this file say and the release does not have. After the next release: nothing
# What the site says in another way than the files
ON_THE_SITE = [
    (README, r"\| Program \| Water, `--release` \|.*?without\n`--release`\.\n", "Compiling is quick: hello world takes 13 ms and makes a program of 157 KiB, and the compiler, about 18,000 lines of Water, compiles itself in 0.3 s\nwithout `--release`. How fast programs are is on the [first page](https://water-lang.org/#numbers), and the benchmarks will be published soon.\n"),
]
NOT_YET = [
    (SYNTAX, r"`s\[a\.\.\]` goes to the end\. A part is no copy\. A place outside stops the program\. A range without an end.*?\n", "A part is no copy. A place outside stops the program.\n"),
    (SYNTAX, r" `\(index a \(\.\. i\)\)`,", ""),
    (LIBRARY, r"`s\[a\.\.b\]` a part of the text without a copy, and `s\[a\.\.\]` the part from `a` to the end\.", "and `s[a..b]` a part of the text without a copy."),
    (LIBRARY, r"`get\(i\)`, `last\(\)`", "`get(i)`"),
    (LIBRARY, r"`xs\[a\.\.b\]`, `xs\[a\.\.\]`", "`xs[a..b]`"),
    (LIBRARY, r"\| `repeat\(n\)` \| a new list.*?\n", ""),
    (LIBRARY, r" `append!\(ys\)`,", ""),
    (GUIDE, r"\* `names\[1\.\.\]` is the list from.*?\n", ""),
    ("std/bytes.water", r"text\[i\.\.\]", "text[i..text.len()]"),
    ("std/io.water", r"for each one\.", "for each one, and functions for paths."),
    ("std/cli.water", r"#   command Serve .*?\n(?=\n# The user asked)", "#   command Serve \"serve\" \"Serves a folder over HTTP.\":\n#     arg root \"the folder to serve\": Str\n#     arg extra \"more folders\": [Str]\n#     flag port 'p' \"the port to listen on\": Int = 8080\n#     flag verbose 'v' \"print every request\": Bool\n#     flag log_file \"where to write the log\": Str?\n#\n# This makes `struct Serve` with these fields and `Serve.parse(args: [Str]) -> Serve | Help | UsageErr`.\n#\n# - `arg` is found by its position, `flag` by its name: `--port 80`, `--port=80`, `-p 80` or `-p80`; `-vp80` is `-v -p80`.\n# - The letter, the help text and the default can be left out. The types are `Str`, `Int`, `F64`, `Bool` (flags only),\n#   a list of one of these, or one of these with `?`.\n# - What has no default must be given, except `Bool` (false), a list (empty) and `?` (None).\n# - A list as `arg` takes everything that is left, so it comes last. A list as `flag` can be given several times. For any\n#   other flag that is given several times the last one counts.\n# - After `--` everything is an `arg`. `-h` and `--help` give `Help`.\n"),
    (LIBRARY, r"\n## JSON for structs: `@json`\n.*?(?=\n## |\Z)", ""),
    (LIBRARY, r"\n## Web backends: `std\.web`\n.*?(?=\n## |\Z)", ""),
    (README, r"`python3`, `openssl` and", "`python3` and"),
    (README, r"`water run bench/run\.water` repeats", "`python3 bench/run.py` repeats"),
    ("std/http.water", r"# HTTP/1\.1 over `cap Net`\.\n.*?slow clients\.\n", "# HTTP/1.1 over `cap Net`. There is no TLS, so `https:` addresses are an error. Use this inside a trusted network, or behind\n# a server that handles TLS and slow clients.\n#\n# A client:\n#\n#   let res = http.get(\"http://example.com/\", net)?\n"),
    ("std/http.water", r"# The client uses a new connection for each request\.", "# Every message uses its own connection."),
    (LIBRARY, r", `remove_all`\. `temp_dir` makes a folder that is removed at the end of the scope", ""),
    (RULES, r"A field cannot hold a `Scope` itself, only the `Cleanup` of `scope\.on_exit`, and gets", "A field cannot hold a `Scope`, and gets"),
    (RULES, r"except directly in `scope\.spawn` and `scope\.on_exit`\.", "except directly in `scope.spawn`."),
    (SYNTAX, r"\n#### Cleanups\n.*?(?=\n#### )", ""),
    (SYNTAX, r" \(section 2\.7\), except the one in `scope\.on_exit\(\.\.\.\)`\.", " (section 2.7)."),
    (LIBRARY, r" `connect_tls` is\n  a `connect` that encrypts, see \[below\]\(#https\)\.", " No TLS."),
    (LIBRARY, r"an HTTP/1\.1 client, also for `https:`, and a server without TLS\.", "an HTTP/1.1 client and server, without TLS."),
    (LIBRARY, r"\n## HTTPS\n.*?cannot change to it\.\n", ""),
    (RULES, r", and the certificates of the system\.", "."),
    (README, r"HTTP/1\.1,\n  HTTPS for clients, and command lines", "HTTP/1.1\n  and command lines"),
    (README, r"no TLS for servers", "no TLS"),
    (LIBRARY, r"\| `std\.log` .*?\n", ""),
    (LIBRARY, r", `FakeStdio` and `FakeLog`, for tests", " and `FakeStdio`, for tests"),
    (LIBRARY, r"\n## Logging\n.*?(?=\n## |\Z)", ""),
    (TESTS, r"\| `FakeLog` .*?\n", ""),
    ("std/log.water", r".*?(?=import std\.io)", ""),
    (LIBRARY, r"\| `std\.time` .*?\n", ""),
    (LIBRARY, r" `std\.time` turns them into dates\.", ""),
    (LIBRARY, r"\n## Dates and times: `std\.time`\n.*?(?=\n## |\Z)", ""),
    ("std/time.water", r".*?(?=error TimeError)", ""),
    (LIBRARY, r"\| `std\.encoding` .*?\n", ""),
    (LIBRARY, r"\| `std\.csv` .*?\n", ""),
    (LIBRARY, r"\| `std\.crypto` .*?\n", ""),
    (LIBRARY, r"Not for keys and passwords, which `std\.crypto` is for", "Not for keys and passwords"),
    (LIBRARY, r"\n## Tables: `std\.csv`\n.*?(?=\n## |\Z)", ""),
    (LIBRARY, r"\n## Keys and passwords: `std\.crypto`\n.*?(?=\n## |\Z)", ""),
    ("std/encoding.water", r".*?(?=error EncodingErr)", ""),
    ("std/csv.water", r".*?(?=import std\.bytes)", ""),
    ("std/crypto.water", r".*?(?=import std\.encoding)", ""),
    ("std/random.water", r"need `std\.crypto`\.", "need `cap Rand` itself."),
    (SYNTAX, r"\| 'with' NAME '=' path \['<' \{typearg\} '>'\] BLOCK\(fn\)\n +\| 'with' NAME \[':' path \['<' \{typearg\} '>'\]\] '=' expr", "| 'with' NAME ':' path ['<' {typearg} '>'] (BLOCK(fn) | '=' expr)"),
    (SYNTAX, r"  with out = fs\.limit", "  with out: Fs = fs.limit"),
    (SYNTAX, r"`with NAME = value` binds", "`with NAME: Cap = value` binds"),
    (SYNTAX, r" With a type, `with NAME: Cap = value`, it becomes.*?FakeMailer\.new\(\)`\.", ""),
    (SYNTAX, r"`with clock = svc\.clock`", "`with clock: Clock = svc.clock`"),
    (SYNTAX, r"bundles, `with name = value` and", "bundles, `with name: Cap = value` and"),
    (RULES, r"`with local = net\.limit", "`with local: Net = net.limit"),
    (LIBRARY, r"\| `std\.regex` .*?\n", ""),
    (LIBRARY, r"\n## Regular expressions: `std\.regex`\n.*?(?=\n## |\Z)", ""),
    ("std/regex.water", r".*?(?=import std\.regex_engine)", ""),
    (SYNTAX, r" `\{2,3\}` and `\{2,\}`, with nothing but digits.*?for them\.", ""),
    (SYNTAX, r"`@name`, `@name\(args\)` or `@name\"raw text\"` on a line", "`@name` or `@name(args)` on a line"),
    (SYNTAX, r"arguments, or its raw text as one, then", "arguments, then"),
    (SYNTAX, r"\['\(' \{any\} '\)' \| text\]", "['(' {any} ')']"),
    (LIBRARY, r"\| `std\.gzip` .*?\n", ""),
    (LIBRARY, r"\n## Packed data: `std\.gzip`\n.*?(?=\n## |\Z)", ""),
    ("std/gzip.water", r".*?(?=import std\.io)", ""),
    (LIBRARY, r"\| `std\.html` .*?\n", ""),
    (LIBRARY, r"\n## Pages: `std\.html`\n.*?(?=\n## |\Z)", ""),
    ("std/html.water", r".*?(?=import std\.bytes)", ""),
    (SYNTAX, r"`Scope\.default\(\)` is the usual one\.", "`Scope.default()` is the system's handler."),
    (SYNTAX, r"\* \*\*Threads:\*\* Tasks are light.*?(?=\* \*\*Other handlers:)", ""),
    (SYNTAX, r"A task is a stack of its own that.*?goes first\.", "Each task is an operating system thread. A channel is a ring buffer with a mutex and two condition variables, `not_full` and `not_empty`."),
    (LIBRARY, r" `read\(conn, max\)` gives at most 1 MiB at once\..*?of `max` bytes\.", ""),
    (DETAILS, r"- Tasks: only waits are places where.*?not such waits\.",
     "- Tasks: every `scope.spawn` starts a thread, and the scope joins them all. A panic in a task stops the program. Nothing\n  cancels a task, so a scope that is left while a task waits on an open channel never ends."),
    (DETAILS, r"\n  A `catch` gives back what was taken in it.*?\.\n", "\n"),
    (DETAILS, r"A panic in a callback ends the program, also inside a `catch`\.", "A panic in a callback ends the program."),
    (SYNTAX, r"Leaving a scope waits for its tasks\. `scope\.cancel\(\)` ends them.*?Closing the channel is the other way out\..*?\n(?=\n#### )", '''Nothing cancels a task. A task that waits on a channel goes on when another task uses or closes that channel, and leaving a scope waits for it. So a scope that is left while one of its tasks waits on an open channel **never ends**. Close the channel on every way out:

```water
fn first_line(path: Str) -> Str | ClosedErr | EmptyErr:
  let lines = Chan.new<Str>(1)
  with scope: Scope = Scope.default()
  scope.spawn(fn():
    produce(lines)
  )
  let first = lines.recv()
  lines.close()  # `produce` may be waiting in `send`; it now gets ClosedErr
  let line = first?
  if line.len() == 0:
    return EmptyErr(msg: "no text")
  line

```
'''),
    (SYNTAX, r"\n#### When the System Stops the Program\n.*?(?=\n#### )", ""),
    (SYNTAX, r"\n#### Shared Values \(`cap Sync`\)\n.*?(?=\n#### )", ""),
    (SYNTAX, r"\n#### Snapshots \(`Arc<T>`\)\n.*?(?=\n#### )", ""),
    (SYNTAX, r"Channels and locks are the way to share something \(below\)\.", "A channel is the one exception (below)."),
    (SYNTAX, r", or keep it in a \[`Mutex`\]\(#shared-values-cap-sync\)\.", "."),
    (SYNTAX, r"\| `Sync` .*?\n", ""),
    (RULES, r"\| `Sync` .*?\n", ""),
    (RULES, r"`Clock`, `Rand` and `Sync` bind Water", "`Clock` and `Rand` bind Water"),
    (LIBRARY, r"\* \*\*`cap Sync`:\*\*.*?\(syntax\.md#shared-values-cap-sync\)\.\n", ""),
    (DETAILS, r"There are no other atomic types\. For all other values there are `Mutex` and `RwLock`\.", "There are no other atomic types."),
    (DETAILS, r"function values, channels and locks\.", "function values and channels."),
    (DETAILS, r"\n## How locks work\n.*?(?=\n## )", ""),
    (TESTS, r"Function values, channels and locks cannot", "Function values and channels cannot"),
    (TESTS, r"gets the real one\. This is about all of them but.*?random values, too\.", "gets the real one:"),
    (RULES, r"\* \*\*Inside another sandbox on macOS\*\*.*?\n", "* On macOS a sandbox cannot stand in another one. A program that already runs in one stays in that and gets none of its own.\n"),
    (DETAILS, r"\n## Which thread runs a task\n.*?(?=\n## )", ""),
    (DETAILS, r"\n## How memory works\n.*?(?=\n## )", ""),
    (DETAILS, r"\n## How `catch` works\n.*?(?=\n## )", ""),
    ("docs/c.md", r"ends the program, also inside a `catch`, because the C code below it cannot be left halfway\.", "ends the program."),
    (TESTS, r"\* `assert catch average\(\[\]\) is Crash` says.*?\n", ""),
    (SYNTAX, r"""and      arena    as       break    cap      catch    comptime const    continue
else     false    fn       for      if       import   in       inout    is
let      macro    match    not      or       quote    return   sink     struct
then     true     type     var      while    with
""", """and      arena    as       break    cap      comptime const    continue else
false    fn       for      if       import   in       inout    is       let
macro    match    not      or       quote    return   sink     struct   then
true     type     var      while    with
"""),
    (SYNTAX, r"`-` `~` `&` `catch` \| prefix", "`-` `~` `&` | prefix"),
    (SYNTAX, r" \| macrovalue \| catch\n", " | macrovalue\n"),
    (SYNTAX, r"catch     = 'catch' expr.*?\n", ""),
    (SYNTAX, r"\* \*\*`else` after a `catch` block\*\*.*?\n", ""),
    (SYNTAX, r"\n#### Crashes and `catch`\n.*?(?=\n#### )", "\nA task that fails an assertion or panics stops the whole program.\n"),
    (README, r"the syntax can change\.", "the syntax can change. Every task is a whole thread."),
    (LIBRARY, r"\| `std\.sched` .*?\n", ""),
    (LIBRARY, r"\n## Schedulers: `std\.sched`\n.*?(?=\n## |\Z)", ""),
    ("std/sched.water", r".*?(?=cap Scheduler:)", ""),
    (SYNTAX, r", and in a hole also an `else` \(1\.7\)", ""),
    (SYNTAX, r" After a `Block`, a line that starts with `else` goes on in the same hole.*?\n```water\n.*?\n```\n", "\n"),
    (DETAILS, r" The braces hold one group, .*? takes both\.", ""),
    (LIBRARY, r"\. `@json` is for structs, see \[below\]\(#json-for-structs-json\)", ""),
    (LIBRARY, r"\| `std\.web` .*?\n", ""),
    (DETAILS, r"without TLS in the server, and without redirects\.\n.*?#web-backends-stdweb\)\.", "without TLS, redirects\n  or connections that are used again. Bodies are held in memory. See the start of `std/http.water` and `examples/server.water`."),
    ("std/web.water", r".*?(?=import std\.html)", ""),
    ("std/json.water", r" `@json` before a struct makes functions that turn it into JSON and back\.", ""),
    (C, r"\* `#import` finds a header next to the Water file first\..*?\n(?=\* )", ""),
    (C, r"`test` takes the same options\.\n\n### Libraries of a project\n.*?(?=\n### Your own C code\n)", "`test` takes the same options. `project.water` has no place for them.\n"),
    (C, r"a `Str`, or `ffi\.view\(text\)`, see \[below\]\(#text\) \|", "a `Str` |"),
    (C, r"For a long text, `ffi\.view\(text\)` in the call.*?(?=Text from C is a `CPtr`)", ""),
    (C, r"In a project, `path:` compiles it:\n.*?Without a project, make a library of it first\.", "Water does not compile C files. Make a library of them first."),
    (C, r"\| `` `zstd` is not downloaded; .*?\n", ""),
    (C, r"\| `` no library has the C function .*?\n", '| `undefined reference to ...` | `-l` is missing. It says "This is a bug in the Water compiler", which is wrong here |\n'),
    (C, r"\| `` there is no C library `sqlite3` where the linker looks `` \|", "| `cannot find -lsqlite3` |"),
    (README, r"\| `water fetch` .*?\n", ""),
    (DETAILS, r"\| `water fetch` .*?\n", ""),
    (RULES, r"\* \*\*`c_libs`:\*\* .*?\n(?=\* |\n)", ""),
    (RULES, r"\* The C compiler is not in the sandbox when it reads.*?its result\.\n", "* The C compiler, which reads headers and links programs, is not in the sandbox.\n"),
    (RULES, r", which can have `-` in it, as in `shop-worker`\.", "."),
    (RULES, r"`LOGNAME`, `PWD`,", "`LOGNAME`,"),
    (SYNTAX, r"\* \*\*Depth `\[choice\]`:\*\* .*?\n(?=\* |\n)", ""),
    (SYNTAX, r"\| `R017` .*?\n", ""),
    (README, r"\*\*Profiling\.\*\* .*?\n\n", ""),
    (README, r" And \[apps/wgrep\]\(apps/wgrep\) searches in files, with the flags of ripgrep\.", ""),
    (DETAILS, r"\| `water run --profile .*?\n", ""),
    (DETAILS, r"\| `water profile .*?\n", ""),
    (DETAILS, r"\. With `--no-macros` it starts no other program, for projects that nobody trusts yet \|", " |"),
    (DETAILS, r"### Where the time goes\n.*?### Debugging\n\n", ""),
    (CODE, r"So in a folder that you do\nnot trust, .*?only highlighting\.", "So the extension starts the compiler only in folders\nthat you trust. In others there is only highlighting."),
    (CODE, r"For projects that you do not trust,\nuse `water lsp --no-macros`\. The request", "The request"),
]

# Address, title, what it is about, and what it is made of: files, each with the sections to take, or none for the whole file
PAGES = [
    ("guide", "Guide", "learn the language, up to a small program with tests", [(GUIDE, [])]),
    ("start", "Getting started", "install Water, and run a first program", [(README, ["Install"])]),
    ("tour", "A tour", "the language in short examples", [(README, ["Water", "What is in it"])]),
    ("language", "The language", "declarations, types, statements, expressions and match", [(SYNTAX, ["2.1 ", "2.2", "2.3", "2.4", "2.5", "2.6"]), (DETAILS, ["Rules the"])]),
    ("errors", "Errors and optional values", "<code>None</code>, <code>error</code>, <code>?</code>, <code>??</code> and <code>else</code>", [(SYNTAX, ["Optional Values", "Groups of Errors"])]),
    ("capabilities", "Capabilities", "what a function may touch, and how a test replaces it", [(SYNTAX, ["2.7"])]),
    ("permissions", "Limits and permissions", "<code>project.water</code>, the sandbox, the lockdown, and <code>eval</code>", [(RULES, [])]),
    ("macros", "Macros", "code that makes code, and values computed while compiling", [(SYNTAX, ["2.8"])]),
    ("concurrency", "Concurrency", "scopes, tasks and channels", [(SYNTAX, ["2.9"])]),
    ("tests", "Tests", "tests, random values, and stand-ins for the system", [(TESTS, [])]),
    ("c", "C libraries", "import a header, call it, and what C code can reach", [(C, [])]),
    ("library", "The library", "the capabilities of the system, and the modules of <code>std</code>", [(LIBRARY, [])]),
    ("tools", "Tools and debugging", "commands, options, VS Code and LLDB", [(DETAILS, ["Building and"]), (CODE, ["Water for", "Install", "Debugging", "Safety", "Other editors"])]),
    ("status", "What works, and what does not", "platforms, limits and numbers", [(README, ["What works", "Numbers"]), (DETAILS, ["State"])]),
    ("reader", "From text to a tree", "lines, blocks, names, numbers and text, for whoever writes macros or tools", [(SYNTAX, ["1. ", "2.10"])]),
]
TITLES = {slug: title for slug, title, *_ in PAGES}

STYLE = """:root{color-scheme:light dark}
body{max-width:46rem;margin:2rem auto 5rem;padding:0 1rem;font:1.05rem/1.6 system-ui,sans-serif}
h1{line-height:1.2}h2{margin-top:2.6em}h3{margin-top:2em}h1,h2,h3,h4{text-wrap:balance}
h2>a,h3>a,h4>a{color:inherit;text-decoration:none}h2>a:hover,h3>a:hover,h4>a:hover{text-decoration:underline}
code,pre{font:.9em/1.5 ui-monospace,Menlo,Consolas,monospace}
pre{overflow-x:auto;padding:.8em 1em;color:light-dark(#2f353b,#e3e1dd);background:light-dark(#f3f5f7,#1b1e21)}pre code{font-size:inherit}
pre .k{color:light-dark(#1761ab,#53a9f7)}pre .s{color:light-dark(#76580a,#d3c48f)}pre .c{color:light-dark(#626a72,#979ca1);font-style:italic}pre .f{color:light-dark(#000,#fff);font-weight:600}
:not(pre)>code{background:light-dark(#eef1f4,#23272b);padding:.1em .3em;overflow-wrap:anywhere}
table{display:block;overflow-x:auto;border-collapse:collapse}td,th{border:1px solid light-dark(#ccd2d8,#3a4046);padding:.35em .7em;text-align:left;vertical-align:top}
nav ul{padding-left:1.2em}footer{margin-top:4rem;border-top:1px solid light-dark(#ccd2d8,#3a4046);padding-top:1rem}"""


def slug_of(title):  # as GitHub names a heading
    return re.sub(r"[^\w\- ]", "", title.lower()).replace(" ", "-")


def read(path):
    text = (ROOT / path).read_text()
    for file, old, new in ON_THE_SITE + NOT_YET:
        if file == path:
            text, found = re.subn(old, new, text, count=1, flags=re.S)
            assert found, f"{path} has changed: {old}"
    # 0.4.0 has the older form of `with`.
    text = re.sub(r"\b(with [a-z_]+) = ([A-Z][A-Za-z_.]*(?:<.*?>)?|[a-z]+\.[A-Z][A-Za-z]*):(?=\n|`)", r"\1: \2:", text)
    text = re.sub(r"\b(with [a-z_]+) = (Scope\.|sched\.scope)", r"\1: Scope = \2", text)
    if path == README:  # its short examples become sections, too
        text = re.sub(r"^\*\*([^*\n]+)\.\*\* ", r"### \1\n\n", text, flags=re.M)
    return text


def outline(path):  # the headings of a file: level, title, and the text from there to the next one
    parts = [[0, "", ""]]
    fenced = False
    for line in read(path).split("\n"):
        fenced ^= line.lstrip().startswith("```")
        head = None if fenced else re.match(r"(#+) (.+)", line)
        if head:
            parts.append([len(head[1]), head[2], ""])
        elif fenced or line != "---":
            parts[-1][2] += line + "\n"
    return parts


def sections(path, wanted):
    parts = outline(path)
    if not wanted:
        return [p for p in parts if p[1] or p[2].strip()]
    found = []
    for want in wanted:
        at = next(i for i, p in enumerate(parts) if p[1].startswith(want))
        end = next((i for i in range(at + 1, len(parts)) if parts[i][0] <= parts[at][0]), len(parts))
        if parts[at][0] == 1:  # only what is in front of the first section
            end = at + 1
        others = [w for *_, sources in PAGES for p, ws in sources if p == path for w in ws if w not in wanted]
        inner = None  # a section that has a page of its own
        for p in parts[at:end]:
            if inner and p[0] <= inner:
                inner = None
            if not inner and any(p[1].startswith(o) for o in others):
                inner = p[0]
            if not inner:
                found.append(p)
    return found


def modules():  # the comments at the start of the files in std/, which show how to use them
    text = lambda comment: "\n".join("  " + l if l.startswith("  ") else l for l in (l[2:] for l in comment.strip().split("\n")))
    heads = [(Path(p).stem, re.match(r"(?:# SPDX.*\n|# .*MIT-0.*\n|\n)*((?:#.*\n)+)", read(p))) for p in sorted(str(p.relative_to(ROOT)) for p in (ROOT / "std").glob("*.water")) if p != "std/prelude.water" and "_" not in p]  # `regex_sets` and so on are parts of `std.regex`
    return [[2, f"std.{name}", text(head[1]) + "\n"] for name, head in heads if head]


def made_of(slug, sources):
    more = modules() if slug == "library" else []
    parts = [(path, p) for path, wanted in sources for p in sections(path, wanted)] + [(README, p) for p in more]
    parts = [(path, [p[0] + 1 if path == CODE else p[0], p[1], p[2]]) for path, p in parts if p[1] != TITLES[slug] or p[2].strip()]
    parts = [(path, [1, "", p[2]] if p[1] == TITLES[slug] else p) for path, p in parts]
    # The sections of each file start at level 2. One that is alone says what the title of the page says, so it has no heading: level 1
    tops = {path: min((p[0] for f, p in parts if f == path and p[0] > 1), default=2) for path, _ in parts}
    parts = [(path, [level - tops[path] + 2 if level > 1 else level, name, text]) for path, (level, name, text) in parts]
    if len([1 for _, p in parts if p[0] == 2]) == 1:
        parts = [(path, [max(1, p[0] - 1), p[1], p[2]]) for path, p in parts]
    return parts


# ---- colors for code, the same as on the page: k keywords, s strings and numbers, c comments, f names of functions and macros

ANYWHERE = "fn let var if else then for in while return match with cap arena inout sink quote is or and not true false break continue comptime as impl private".split()
AT_THE_START = "struct error type const macro import test".split()  # of a line, elsewhere they are names
RAW = r"\b(?:html|svg|xml|sql|pixels)!:[ ]*$"  # the block under it is text with holes
WORDS = re.compile(r"""(?P<c>\#(?![A-Za-z_]).*) | (?P<k>\#[A-Za-z]\w*) | (?P<open>") | (?P<s>'(?:\\.[^']*|[^'\\])'|\b\d[\w]*(?:\.\d[\w]*)?)
  | (?P<f>@\w+|\b[A-Za-z_]\w*!(?=[(:])) | (?P<word>[A-Za-z_]\w*) | (?P<brace>[{}])""", re.X)


def span(kind, text):
    return f'<span class="{kind}">{html.escape(text)}</span>' if text else ""


def quoted(text, at, end):  # text with holes, from `at` to a character of `end`, or to the end of the text. Gives where that is, too
    out, start = "", at
    while at < len(text) and not (end and text[at] == end):
        if text[at] == "\\":
            at += 2
        elif text[at:at + 2] in ("{{", "}}"):
            at += 2
        elif text[at] == "{":
            inner, after = water(text, at + 1, True)
            out += (span("s", text[start:at]) if end else html.escape(text[start:at])) + "{" + inner
            start = at = after
        else:
            at += 1
    at = min(at + len(end), len(text))
    return out + (span("s", text[start:at]) if end else html.escape(text[start:at])), at


def water(text, at=0, hole=False):  # to the end, or to the `}` of a hole
    out, deep = [], 0
    while at < len(text):
        m = WORDS.search(text, at)
        if not m:
            break
        out.append(html.escape(text[at:m.start()]))
        at, kind, word = m.end(), m.lastgroup, m[0]
        if kind == "open":
            inner, at = quoted(text, at, '"')
            # The quote belongs to what follows it
            out.append(inner.replace('<span class="s">', '<span class="s">&quot;', 1) if inner.startswith("<span") else span("s", word) + inner)
        elif kind == "brace":
            deep += 1 if word == "{" else -1
            out.append(word)
            if hole and deep < 0:
                return "".join(out), at
        elif kind == "word":
            line = text[text.rfind("\n", 0, m.start()) + 1:m.start()]
            member = line.endswith(".") and not line.endswith("..")
            label = re.match(r":[ ]+\S", text[at:]) and word not in ("true", "false")
            key = not member and not label and (word in ANYWHERE or word in AT_THE_START and not line.strip() and re.match(r"[ ]+[A-Za-z_\"$]", text[at:]))
            name = re.search(r"\bfn[ ]+$|^[ ]*macro[ ]+$", line) or re.match(r"\(|<[\w\[(][^()\s=]*>\(", text[at:])
            out.append(span("k", word) if key else span("f", word) if name else html.escape(word))
        else:
            out.append(span(kind, word))
        first = text[text.rfind("\n", 0, at) + 1:at]
        if kind == "f" and re.search(RAW, (first + text[at:].split("\n", 1)[0])):
            end = text.find("\n", at)
            indent = len(first) - len(first.lstrip())
            if end > 0:
                block = re.match(rf"(?:\n[ ]{{{indent + 1},}}\S.*|\n[ ]*(?=\n))+", text[end:])
                if block:
                    out.append(html.escape(text[at:end]) + quoted(block[0], 0, "")[0])
                    at = end + block.end()
    out.append(html.escape(text[at:]))
    return "".join(out), len(text)


def lightly(text, comment):  # C and commands
    return re.sub(rf"(?P<s>\"(?:[^\"\\\n]|\\.)*\")|(?P<c>{comment})|[^\"/#]+|.", lambda m: span(m.lastgroup, m[0]) if m.lastgroup else html.escape(m[0]), text, flags=re.M)


def colored(page, plain):  # `plain` is the language of blocks that do not name one
    def block(m):
        text, name = html.unescape(m[2]), m[1] or plain
        new = {"water": lambda: water(text)[0], "c": lambda: lightly(text, r"//.*"), "sh": lambda: lightly(text, r"(?<!\S)#.*")}.get(name, lambda: html.escape(text))()
        assert html.unescape(re.sub(r"<[^>]*>", "", new)) == text, text
        return f"<pre><code>{new}</code></pre>"
    return re.sub(r'<pre><code(?: class="language-(\w+)")?>(.*?)</code></pre>', block, page, flags=re.S)


def markdown(texts):
    script = "const {marked}=require('marked');let s='';process.stdin.on('data',d=>s+=d).on('end',()=>console.log(JSON.stringify(JSON.parse(s).map(t=>marked.parse(t)))))"
    r = subprocess.run(["node", "-e", script], input=json.dumps(texts), capture_output=True, text=True, check=True, cwd=ROOT / "target")
    return json.loads(r.stdout)


def write(folder, home, version, end=""):  # `end` is what addresses end with where no server adds it
    folder.mkdir(parents=True, exist_ok=True)
    pages = {slug: made_of(slug, sources) for slug, _, _, sources in PAGES}
    place = {}  # where each heading went
    for slug, parts in pages.items():
        for path, (_, title, _) in parts:
            place.setdefault((path, slug_of(title)), slug)
            if number := re.match(r"\d+\.\d+", title):
                place[number[0]] = slug
    shown = lambda title: {"Rules the syntax specification does not cover": "More rules", "State": "In detail"}.get(title) or re.sub(r"^[\d.]+ | \(.*", "", title)
    whole = {README: "tour", SYNTAX: "language", DETAILS: "status", RULES: "permissions", LIBRARY: "library", CODE: "tools", GUIDE: "guide", TESTS: "tests", C: "c"}

    def link(m, path):
        to, _, part = m[2].partition("#")
        file = str(((ROOT / path).parent / to).resolve().relative_to(ROOT)) if to else path
        if (file, part) in place:
            level, title, _ = next(p for f, p in pages[place[file, part]] if f == file and slug_of(p[1]) == part)
            return f"{m[1]}({place[file, part]}{end}{'#' + slug_of(shown(title)) if level > 1 else ''})"
        return f"{m[1]}({whole[file]}{end})" if file in whole else f"{m[1]}({GITHUB}/blob/v{version}/{file})"

    def prepared(text, path):
        out = []
        for i, piece in enumerate(re.split(r"(^ *```.*?^ *```)", text, flags=re.S | re.M)):
            if i % 2 == 0:
                piece = re.sub(r" `\[choice\]`( marks decisions .*?\.)?", "", piece)
                piece = re.sub(r"\[syntax\.md\]\(syntax\.md\) (\d+\.\d+)|\bsection (\d+\.\d+)|(?<=\()(\d+\.\d+)(?=\))", lambda m: f"[{TITLES[place[m[1] or m[2] or m[3]]]}](@{place[m[1] or m[2] or m[3]]})", piece)
                piece = re.sub(r"(\[[^\]\n]*\])\((?!https?:|@)([^)\s]+)\)", lambda m: link(m, path), piece)
                piece = re.sub(r"\(@(\w+)\)", rf"(\1{end})", piece)
                piece = re.sub(r"\[(syntax|permissions|details|library|guide|tests|c)\.md\]\((\w+)", lambda m: f"[{TITLES[m[2]]}]({m[2]}", piece)
            out.append(piece)
        return "".join(out)

    def page(title, body, about, name):
        text = f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title} - Water</title><meta name="description" content="{re.sub('<[^>]*>', '', about)}"><style>
{STYLE}
</style></head><body>
{body}
<footer><p>Water {version}. Made from the <a href="{GITHUB}/tree/v{version}/docs">docs in the repository</a>.</p></footer>
</body></html>
"""
        (folder / f"{name}.html").write_text(text)

    order = list(pages)
    for slug, title, about, _ in PAGES:
        parts = [(path, level, name, prepared(text, path)) for path, (level, name, text) in pages[slug]]
        done = markdown([p[3] for p in parts])
        body, contents, used = [], [], set()
        for (_, level, name, _), text in zip(parts, done):
            if name and level > 1:
                at = slug_of(shown(name))
                while at in used:
                    at += "-more"
                used.add(at)
                n = min(4, level)
                label = re.sub(r"`(.*?)`", r"<code>\1</code>", html.escape(shown(name)))
                body.append(f'<h{n} id="{at}"><a href="#{at}">{label}</a></h{n}>')
                if n == 2:
                    contents.append(f'<li><a href="#{at}">{label}</a></li>')
            body.append(colored(text.replace(' align="left"', ""), "water" if name.startswith("std.") else ""))
        i = order.index(slug)
        around = " · ".join(f'{word}: <a href="{order[j]}{end}">{TITLES[order[j]]}</a>' for word, j in [("before", i - 1), ("next", i + 1)] if 0 <= j < len(order))
        start = f"index{end}" if end else "./"
        page(title, f"""<nav><a href="{home}">Water</a> / <a href="{start}">docs</a></nav>
<h1>{title}</h1>
<nav aria-label="On this page"><ul>{"".join(contents)}</ul></nav>
<main>
{"".join(body)}</main>
<nav><p>{around}</p></nav>""".replace('<nav aria-label="On this page"><ul></ul></nav>\n', ""), about, slug)
    lines = "\n".join(f'<li><a href="{slug}{end}">{title}</a><br>{about}</li>' for slug, title, about, _ in PAGES)
    page("Docs", f"""<nav><a href="{home}">Water</a></nav>
<h1>Water, the plain version</h1>
<p>A small language that compiles to native programs. No garbage collector, no borrow checker, and no lifetimes to write down. It is an experiment, and nobody has audited it.</p>
<p>These pages describe Water {version}. To see what the compiler says about your own code, <a href="{home}try{end}">write some in the browser</a>.</p>
<main><ul>
{lines}
</ul></main>""", "The docs of the Water programming language", "index")
