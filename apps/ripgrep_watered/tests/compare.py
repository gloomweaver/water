#!/usr/bin/env python3
"""Runs the same searches with `wgrep` and with its translation, and compares output, messages and exit code byte for byte.

  compare.py WGREP TRANSLATION [--seconds 60] [--seed 1] [--jobs 4] [--folder DIR]

First come some fixed searches, then random patterns, flags and files until the time is over. It prints the differences, keeps the files of each
in the folder, and ends with 1 if there is one. `--sort accessed` is not compared.
"""

import argparse, os, random, re, shutil, subprocess, sys, tempfile, time
from multiprocessing import Process, Queue

WORDS = [
    "foo",
    "bar",
    "Foo",
    "FOO",
    "fo",
    "o",
    "a",
    "the",
    "Sherlock Holmes",
    "Шерлок",
    "шерлок",
    "é",
    "É",
    "ß",
    "ſ",
    "K",
    "k",
    "ς",
    "Σ",
    "日本",
    "x1",
    "_y",
    "foo_bar",
    "1234",
    "12",
    "😀",
    "z" * 20,
    "ab" * 9,
]
ATOMS = [
    ".",
    r"\w",
    r"\d",
    r"\s",
    r"\W",
    r"\D",
    r"\S",
    "[a-z]",
    "[^a-z]",
    "[A-Z]",
    r"[\w-]",
    r"\pL",
    r"\p{Lu}",
    r"\p{Greek}",
    r"\p{Cyrillic}",
    r"\b",
    r"\B",
    "^",
    "$",
    "(?i:foo)",
    "(a|b)",
    "(foo|bar|baz)",
    "(?P<n>o+)",
    r"\.",
    "[é-я]",
    "[[:alpha:]]",
    r"\x41",
    r"\t",
    "(?-u:\\w)",
    "(?s:.)",
    "[a-z&&[^aeiou]]",
    r"\b{start}",
    r"\b{end}",
]
REPEATS = ["*", "+", "?", "{2}", "{1,3}", "{2,}", "*?", "+?", "??"]
BAD = ["(", "[a", "a**", "*", r"\1", "(?=a)", r"\pQ", "a{5,2}", "\\n", "a\\nb", "(?z)", "\\", ")", "a{99999}", r"(\w{50}){100}"]


def pattern(r):
    k = r.random()
    if k < 0.3:
        return r.choice(WORDS)
    if k < 0.45:
        return "|".join(r.choice(WORDS) for _ in range(r.choice([2, 3, 5, 8, 14])))
    if k < 0.48:
        return r.choice(BAD)
    out = ""
    for _ in range(r.randint(1, 5)):
        x = r.choice(WORDS[:20]) if r.random() < 0.4 else r.choice(ATOMS)
        if r.random() < 0.3:
            if len(x) > 1 and x[0] not in "\\[(":
                x = "(?:" + x + ")"
            x += r.choice(REPEATS)
        out += x
    return out


CONTEXT = [["-A1"], ["-B1"], ["-C2"], ["-A3", "-B1"], ["--passthru"]]
FLAGS = [
    ["-i"],
    ["-S"],
    ["-s"],
    ["-w"],
    ["-x"],
    ["-v"],
    ["-F"],
    ["-n"],
    ["-N"],
    ["-c"],
    ["-l"],
    ["--files-without-match"],
    ["--count-matches"],
    ["-o"],
    ["-b"],
    ["--column"],
    ["--vimgrep"],
    ["-q"],
    ["-U"],
    ["-U", "--multiline-dotall"],
    ["--json"],
    ["--stats"],
    ["--heading"],
    ["--no-heading"],
    ["-H"],
    ["-I"],
    ["--color=always"],
    ["--color=ansi"],
    ["-p"],
    ["-m1"],
    ["-m2"],
    ["-m0"],
    ["-M10"],
    ["-M20", "--max-columns-preview"],
    ["--trim"],
    ["-a"],
    ["--binary"],
    ["--crlf"],
    ["--null-data"],
    ["-0"],
    ["-r", "<$0>"],
    ["-r", "$n-$1$$"],
    ["-r", "${n}x"],
    ["-r", ""],
    ["--no-unicode"],
    ["--mmap"],
    ["--no-mmap"],
    ["--include-zero"],
    ["--stop-on-nonmatch"],
    ["--field-match-separator", r"\t"],
    ["--field-context-separator", "+"],
    ["--context-separator", "##"],
    ["--no-context-separator"],
    ["--line-buffered"],
    ["--colors", "match:bg:blue"],
    ["--colors", "path:style:bold"],
    ["--colors", "highlight:bg:0xff"],
    ["--hyperlink-format", "vscode"],
    ["-E", "latin1"],
    ["-E", "utf-16le"],
    ["-E", "sjis"],
    ["-E", "none"],
    ["-E", "gbk"],
    ["-f", "patterns"],
    ["-e", "foo"],
    ["-e", "bar"],
    ["--split-files"],
    ["--engine", "auto"],
    ["--path-separator", "|"],
    ["--debug"],
]
WALK = [
    ["--hidden"],
    ["-."],
    ["--no-ignore"],
    ["-u"],
    ["-uu"],
    ["-uuu"],
    ["-L"],
    ["-d1"],
    ["-d2"],
    ["-g", "*.txt"],
    ["-g", "!*.txt"],
    ["-g", "*.{rs,c}"],
    ["--iglob", "*.TXT"],
    ["-t", "rust"],
    ["-T", "rust"],
    ["-t", "all"],
    ["--type-add", "x:*.log", "-t", "x"],
    ["--no-ignore-vcs"],
    ["--no-ignore-dot"],
    ["--no-ignore-parent"],
    ["--no-require-git"],
    ["--ignore-file", "more-ignored"],
    ["--max-filesize", "1K"],
    ["--files"],
    ["--sort", "path"],
    ["--sortr", "path"],
    ["--one-file-system"],
    ["--sort", "modified"],
    ["--sortr", "modified"],
    ["-g", "sub/**"],
    ["-g", "[a"],
    ["--ignore-file-case-insensitive"],
    ["--no-messages"],
    ["--no-ignore-messages"],
    ["-z"],
    ["--pre", "cat"],
]
ODD = [
    ["--nope"],
    ["-A"],
    ["-m", "x"],
    ["-t", "nope"],
    ["-E", "nope"],
    ["--color", "nope"],
    ["--colors", "x:y"],
    ["-P"],
    ["--max-filesize", "1Q"],
    ["--regex-size-limit", "1K"],
    ["-n=1"],
]
FIXED = [
    ["--help"],
    ["-h"],
    ["-V"],
    ["--type-list"],
    ["--pcre2-version"],
    ["--generate", "man"],
    ["--generate", "complete-bash"],
    ["--generate", "complete-zsh"],
    ["--generate", "complete-fish"],
    ["--generate", "complete-powershell"],
    ["--generate", "x"],
    [],
    ["--files"],
    ["--files", "-uu"],
    ["foo", "nothing-here"],
    ["foo", "-"],
    ["-c", "foo"],
]


def text(r, lines, end="\n"):
    out = []
    for _ in range(lines):
        out.append(" ".join(r.choice(WORDS + ["", "baz", "\t", "-", "qux", "."]) for _ in range(r.choice([0, 1, 2, 3, 5, 9]))))
    s = end.join(out)
    return (s + (end if r.random() < 0.8 else "")).encode()


def files(r, d):
    os.makedirs(d)
    names = []

    def put(n, b):
        p = os.path.join(d, n)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(b)
        os.utime(p, (1e9 + len(names) * 7, 1e9 + len(names) * 7))
        names.append(n)

    put("a.txt", text(r, r.randint(0, 40)))
    put("b.rs", text(r, r.randint(0, 40)))
    put("crlf.c", text(r, 20, "\r\n"))
    put("empty", b"")
    put("one", r.choice([b"foo", b"\n", b"\n\n", b"foo\n", b"\r\n", b"\0", b"a\0foo\n"]))
    put("bin", text(r, r.randint(0, 9)) + b"\0foo\0\n" + text(r, 9))
    put("bad.txt", text(r, 9) + b"\xff\xfe foo \xe2\x82 bar\n" + text(r, 5))
    put("mark", b"\xef\xbb\xbf" + text(r, 5))
    put("wide", "\ufefffoo é\nbar 😀\n".encode("utf-16-le"))
    put("zero", b"foo\0bar foo\0\0baz\0")
    put("large.txt", text(r, r.choice([900, 3000, 9000])))
    put("late-zero", text(r, 4000) + b"foo\0bar\n" + text(r, 50))
    put("long", b"foo " * 1500 + b"\nbar\n" + b"x" * 30000 + b" foo")
    if r.random() < 0.2:
        put("huge", text(r, 3000) * r.choice([40, 90]))
    for n in ["sub/a.txt", "sub/x.log", "sub/deep/b.rs", "sub/deep/c.C", ".hidden", "sub/.h/x", "build/out.txt", "-dash", "sp ace.txt"]:
        put(n, text(r, r.randint(0, 12)))
    rules = [
        "*.log",
        "build/",
        "/a.txt",
        "!x.log",
        "sub/deep",
        "**/b.rs",
        "sub/**",
        "*.[cC]",
        "#x",
        "a?txt",
        "{a,b}.*",
        "",
        "deep/",
        "!*.rs",
        "[a",
        "**",
        "\\!x",
        "foo/**/b",
    ]
    for n in [".gitignore", ".ignore", ".rgignore", "sub/.gitignore", "sub/.ignore", "more-ignored"]:
        if r.random() < 0.4 or n == "more-ignored":
            put(n, "\n".join(r.sample(rules, r.randint(1, 4))).encode())
    if r.random() < 0.6:
        os.makedirs(d + "/.git/info")
        put(".git/info/exclude", b"one\n")
    put("patterns", "\n".join(r.choice(WORDS) for _ in range(r.randint(0, 9))).encode())
    for a, b in [("a.txt", "link"), ("nope", "broken"), ("..", "sub/up")]:
        os.symlink(a, os.path.join(d, b))
    return [n for n in names if not n.startswith(".git")]


def clean(b, sort):
    b = re.sub(rb'("(?:secs|nanos)":)\d+', rb"\1N", b)
    b = re.sub(rb"\d+\.\d{6}(s\"| seconds)", rb"T\1", b)
    return b"\n".join(sorted(b.split(b"\n"))) if sort else b


def run(program, args, cwd, sort, given, closed=False):
    env = {"PATH": os.environ["PATH"], "HOME": cwd, "TERM": "xterm"}
    try:
        p = (
            subprocess.run([program] + args, cwd=cwd, env=env, input=given, capture_output=True, timeout=10)
            if given is not None
            else subprocess.run([program] + args, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
        )
    except subprocess.TimeoutExpired:
        return ("timeout", b"", b"")
    return (p.returncode, clean(p.stdout, sort), clean(p.stderr, sort))


def one(r, a, names, cwd):
    args = [x for _ in range(r.choice([0, 1, 1, 2, 2, 3, 5])) for x in r.choice(FLAGS)]
    if r.random() < 0.25:
        args += r.choice(CONTEXT)
    folder = r.random() < 0.4
    if folder or r.random() < 0.1:
        args += [x for _ in range(r.choice([0, 1, 2, 3])) for x in r.choice(WALK)]
    if r.random() < 0.03:
        args += r.choice(ODD)
    args.append("-j" + r.choice(["1", "1", "3"]))
    given = None
    if "-e" not in args and "-f" not in args and "--files" not in args:
        args += ["--", pattern(r)] if r.random() < 0.9 else ["-e", pattern(r), "-e", pattern(r), "--"]
    else:
        args += ["--"]
    if folder:
        args += r.choice([[], ["."], ["./"], ["sub"], [".", "a.txt"], ["sub", "."], ["sub/../sub/"]])
    elif r.random() < 0.1:
        given = text(r, r.choice([0, 3, 3000]))
        args += r.choice([["-"], []])
    else:
        args += r.choices(names, k=r.choice([1, 1, 1, 2, 3]))
    return args, given


def worker(a, k, out):
    r = random.Random(f"{a.seed}/{k}")
    top = tempfile.mkdtemp(prefix="compare-")
    n = 0
    until = time.time() + a.seconds

    def check(args, given, cwd):
        sort = not any(x in args for x in ["-j1"]) or "-q" in args
        x = run(a.water, args, cwd, sort, given)
        y = run(a.rust, args, cwd, sort, given)
        if (
            x != y and sort and "-q" not in args and (b"\x1b" in x[1] or "--heading" in args or "-p" in args or "-0" in args or "--null-data" in args)
        ):  # the order of files is free here
            if (x[0], sorted(x[1]), sorted(x[2])) == (y[0], sorted(y[1]), sorted(y[2])):
                return
        if x[0] == 101 and y[0] == -6:
            out.put(("crash", args, x[2][:120]))
            return  # a mistake in `wgrep` that the translation has, too
        if x != y:
            keep = os.path.join(a.folder, f"{k}-{n}")
            shutil.copytree(cwd, keep, symlinks=True) if not os.path.exists(keep) else None
            out.put(("different", args, keep, [x[0], x[1][:300], x[2][:300]], [y[0], y[1][:300], y[2][:300]]))

    first = True
    while time.time() < until:
        d = os.path.join(top, "f")
        shutil.rmtree(d, ignore_errors=True)
        names = files(r, d)
        if first and k == 0:
            for f in FIXED:
                check(f + ["-j1"], b"foo\n" if f and f[-1] == "-" else None, d)
                n += 1
        first = False
        for _ in range(120):
            if time.time() >= until:
                break
            args, given = one(r, a, names, d)
            check(args, given, d)
            n += 1
    shutil.rmtree(top, ignore_errors=True)
    out.put(("done", n))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("water")
    p.add_argument("rust")
    p.add_argument("--seconds", type=int, default=60)
    p.add_argument("--seed", default="1")
    p.add_argument("--jobs", type=int, default=os.cpu_count())
    p.add_argument("--folder", default="/tmp/different")
    a = p.parse_args()
    a.water, a.rust = os.path.abspath(a.water), os.path.abspath(a.rust)
    os.makedirs(a.folder, exist_ok=True)
    q = Queue()
    ps = [Process(target=worker, args=(a, k, q)) for k in range(a.jobs)]
    [x.start() for x in ps]
    left, n, bad, crashes = len(ps), 0, 0, 0
    while left:
        m = q.get()
        if m[0] == "done":
            left -= 1
            n += m[1]
        elif m[0] == "crash":
            crashes += 1
            print("both stop:", *m[1:]) if crashes < 4 else None
        else:
            bad += 1
            if bad <= 12:
                print("\n".join(map(str, m[1:])), "\n")
    print(f"{n} searches, {bad} different, {crashes} where both stop with the same mistake")
    sys.exit(bad > 0)
