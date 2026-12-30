#!/usr/bin/env python3
"""Makes the page in site/public, from what it puts into target/site. README.md says what it needs."""
import base64, html, json, os, re, shutil, subprocess, sys, textwrap
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import docs
import editor

VERSION = "0.4.0"  # the release that the page is about
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = ROOT / "target/site"
GITHUB = "https://github.com/gloomweaver/water"
ADDRESS = "https://water-lang.org"  # some sites need it to find the picture for a link
ABOUT = "Water is a small programming language that compiles to native programs, without a garbage collector, a borrow checker or lifetimes to write down."
LIVE = "menu search longest tank tank_fixed errs cap".split()  # the programs that run in the page
TEXT = "still waters run deep, and this one is read sixteen bytes at a time."


def sh(*args, **how):
    return subprocess.run([str(a) for a in args], **{"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "text": True, **how})


def must(*args, **how):
    r = sh(*args, **how)
    if r.returncode:
        sys.exit(f"{' '.join(map(str, args))}\n{r.stdout}{r.stderr}")
    return r.stdout


def find_water():
    if "WATER" in os.environ:
        return Path(os.environ["WATER"]).resolve()
    return ROOT / f"target/bootstrap/water-{VERSION}-{must(ROOT / 'platform.sh').strip()}/water"


WATER = find_water()
if not WATER.exists():
    sys.exit(f"no Water {VERSION} at {WATER}: run ./bootstrap.sh, which downloads it, or set WATER")
OPT = os.environ.get("WASM_OPT", "wasm-opt")
CLANG, LD = os.environ.get("CLANG", "clang"), os.environ.get("WASM_LD", "wasm-ld")

# ---- WebAssembly
# `water` gives LLVM text, and clang makes wasm64 of it, because Water's addresses have 64 bits. Binaryen turns that into wasm32.

TARGET = "--target=wasm64-unknown-unknown -mbulk-memory -msimd128 -mnontrapping-fptoint -msign-ext -O2".split()
FEATURES = """--enable-memory64 --enable-bulk-memory --enable-bulk-memory-opt --enable-simd --enable-nontrapping-float-to-int
  --enable-sign-ext --enable-mutable-globals --memory64-lowering""".split()


def wasm(source, runtime, *opt, stack=1):  # `stack` in MB
    d = OUT / "wasm" / source.stem
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    # The native program is not needed, and the one of the pictures cannot be linked. The LLVM text stays in the cache folder.
    # Its panic messages have the path as it is given here, so it is given without a folder.
    log = sh(WATER, "build", "--release", "--backend=llvm", source.name, "-o", d / "native", cwd=source.parent, env={**os.environ, "WATER_KEEP": "1", "XDG_CACHE_HOME": str(d)})
    text = next(d.rglob("out.ll"), None)
    if not text:
        sys.exit(log.stdout + log.stderr)
    must(CLANG, *TARGET, "-ffreestanding", "-Wall", "-Wno-unused-function", "-emit-llvm", "-c", runtime, "-o", d / "rt.bc")
    must(CLANG, *TARGET, "-Wno-override-module", "-Xclang", "-mlink-bitcode-file", "-Xclang", d / "rt.bc", "-c", "-o", d / "p.o", text)
    must(LD, "-mwasm64", "--no-entry", "--gc-sections", "--strip-all", "--fatal-warnings", "--stack-first", "-z", f"stack-size={stack << 20}", "-o", d / "p.wasm", d / "p.o")
    must(OPT, d / "p.wasm", *FEATURES, *opt, "-o", d / "out.wasm")
    return base64.b64encode((d / "out.wasm").read_bytes()).decode()


# The runtime alone, for programs that the compiler in the page makes
def alone():
    d = OUT / "wasm/alone"
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    must(CLANG, *TARGET, "-ffreestanding", "-Wall", "-Wno-unused-function", "-c", HERE / "wasm/alone.c", "-o", d / "a.o")
    given = must("llvm-nm", "--defined-only", "--extern-only", "--format=just-symbols", d / "a.o").split()
    names = [n for n in given if n.startswith(("rt_", "mem"))]
    must(LD, "-mwasm64", "--no-entry", "--gc-sections", "--strip-all", "--fatal-warnings", "--stack-first", "-z", f"stack-size={4 << 20}", f"--max-memory={512 << 20}",
         "--export-table", "--growable-table", "--export=__stack_pointer", *(f"--export={n}" for n in names), "-o", d / "a.wasm", d / "a.o")
    must(OPT, d / "a.wasm", *FEATURES, "-O2", "-o", d / "out.wasm")
    return d / "out.wasm"


BENCH = json.loads((HERE / "bench.json").read_text())  # the numbers of the first section


# ---- what the programs print, from the native ones

def native(name, *options):
    (OUT / "bin").mkdir(parents=True, exist_ok=True)
    must(WATER, "build", "--release", *options, PROGRAMS / f"{name}.water", "-o", OUT / "bin" / name)


# Three programs that want a key, although they may only read notes. The compiler stops the first, the library the second, and
# the system the third, whose C code asks neither of them
def guards():
    must(CLANG, "-c", PROGRAMS / "words.c", "-o", OUT / "words.o")
    (OUT / "libwords.a").unlink(missing_ok=True)
    must("ar", "rcs", OUT / "libwords.a", OUT / "words.o")
    os.environ["LIBRARY_PATH"] = str(OUT)
    native("guard_b")
    native("guard_c", "-lwords")
    files = {"notes/today.txt": "still waters run deep\n", "keys/ssh.txt": "secret\n"}
    said = {"b": run("guard_b", "keys/ssh.txt", files=files), "c": run("guard_c", files=files)}
    assert "FsError.Denied" in said["b"] and re.search("the key: (Permission denied|Operation not permitted)", said["c"]), said
    return {"a": compiler("check", "guard_a", "guard"), **said}


def run(name, *args, files={}):
    d = OUT / "run"
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    for path, text in files.items():
        (d / path).parent.mkdir(exist_ok=True)
        (d / path).write_text(text)
    r = sh(OUT / "bin" / name, *args, cwd=d, stderr=subprocess.STDOUT)  # in the order in which it was printed
    return r.stdout.rstrip("\n").replace(f"{PROGRAMS}/", "")


def record():
    drinks = [["tap", "0"], ["<fizz>", "3"], ["rain & ice", "2"]]
    first = "-1818393969145124894 1 435 -18 508874107201110095".split()  # from the failing test
    lines = ["still waters run deep", "a drop in the ocean", "come hell or high water"]
    return {
        "bench": BENCH,
        "text": TEXT,
        "count": {c: run("search", TEXT, c) for c in sorted(set(TEXT))},
        "trap": {i: run("search", TEXT, "e", str(i)) for i in range(len(TEXT) - 15, len(TEXT) + 1)},
        "menu": {m: run("menu", *[x for i, d in enumerate(drinks) if m >> i & 1 for x in d]) for m in range(8)},
        "tank": {
            "fail": run("tank", *first).split(),
            "min": run("tank", "41", "60").split(),
            "fix": run("tank_fixed", "41", "60").split(),
        },
        "longest": {s: run("longest", s) for s in lines},
        "tasks": run("tasks").split("\n"),
        "errs": {
            "ok": run("errs", files={"name.txt": "Ada\n"}),
            "missing": run("errs"),
            "empty": run("errs", files={"name.txt": "\n"}),
        },
        "save": run("cap"),
        "guards": guards(),
        "shader": shaders(jobs["art"]),
        "captest": compiler("test", "cap"),
    }


def shaders(art):
    webgl, webgpu = map(lines_of, run("waves").split("\n\n"))
    art.result()
    return {"webgpu": webgpu, "webgl": webgl, "cpu": waves()}


# The same two functions as WebAssembly, for the processor. They come from the pictures' LLVM text, but are kept apart from their callers
def waves():
    text = next((OUT / "wasm/art").rglob("out.ll")).read_text()
    text, count = re.subn(r"define internal (double) @w_(wave|runs)_\d+\((.*?)\) #0", r"define \1 @\2(\3) noinline", text)
    assert count == 2
    text = re.sub(r"@w_(wave|runs)_\d+\(", r"@\1(", text)
    d = OUT / "waves"
    d.mkdir(exist_ok=True)
    (d / "waves.ll").write_text(text)
    must(CLANG, *TARGET, "-Wno-override-module", "-c", "-o", d / "waves.o", d / "waves.ll")
    must(LD, "-mwasm64", "--no-entry", "--gc-sections", "--allow-undefined", "--export=wave", "--export=runs", "-o", d / "waves.wasm", d / "waves.o")
    must(OPT, d / "waves.wasm", *FEATURES, "-O3", "-S", "-o", d / "waves.wat")
    module = read_wat((d / "waves.wat").read_text())[0]
    return "\n\n".join(show_wat([x for x in f if x[0] != "type"]) for f in module if f[0] == "func")


def read_wat(text):  # its lists as lists
    stack = [[]]
    for word in re.findall(r'\(|\)|"[^"]*"|[^\s()]+', re.sub(r";;.*", "", text)):
        if word == "(":
            stack.append([])
        elif word == ")":
            done = stack.pop()
            stack[-1].append(done)
        else:
            stack[-1].append(word)
    return stack[0]


def show_wat(func):  # one instruction after another, with what only fetches a number in front of the next one
    lines, now = [], []

    def put(it):
        for x in it[1:]:
            if isinstance(x, list):
                put(x)
        now.append(" ".join([it[0], *(x for x in it[1:] if isinstance(x, str))]))
        if it[0] not in ("local.get", "f64.const"):
            lines.append("  " + "  ".join(now))
            now.clear()

    head = [x for x in func[1:] if isinstance(x, str) or x[0] in ("param", "result")]
    for x in func[1:]:
        if x not in head and x[0] != "local":
            put(x)
    return "func " + " ".join(x if isinstance(x, str) else f"({' '.join(x)})" for x in head) + "\n" + "\n".join(lines)


def lines_of(shader):  # the same text, with a line for each statement
    return re.sub(r"(?<=;) (?=\w)|(?<={) ", "\n  ", shader).replace("; }", ";\n}").replace("}\n", "}\n\n")


# ---- what the compiler says

def compiler(command, name, shown=None):
    r = sh(WATER, command, f"{name}.water", cwd=PROGRAMS)
    text = (r.stdout + r.stderr).rstrip()
    if shown:  # a line number counts from the start of the excerpt on the page
        lines = (PROGRAMS / f"{name}.water").read_text().split("\n")
        skip = next(i for i, l in enumerate(lines) if l.startswith("# @")) + 1
        text = re.sub(re.escape(name) + r"\.water:(\d+)", lambda m: f"{shown}.water:{int(m[1]) - skip}", text)
    return text


def formatted():
    path = OUT / "ugly.water"
    path.write_text(region("ugly", "ugly") + "\n")
    must(WATER, "fmt", path)
    return path.read_text().rstrip()


def messages():
    return {
        "menu_b": compiler("check", "menu_b", "menu"),
        "duck_bad": compiler("check", "duck_bad", "duck"),
        "arena_bad": compiler("check", "arena_bad", "words"),
        "tool0": compiler("run", "hello"),
        "tool1": compiler("check", "hello_bad", "hello"),
        "tool2": compiler("test", "hello"),
        "tool3": compiler("lint", "lint_demo", "depth"),
        "tool4": formatted(),
    }


# ---- the page

def region(name, part):  # the lines between `# @part` and `# @end`, or a shader
    text = (PROGRAMS / (name if "." in name else f"{name}.water")).read_text()
    if shader := re.search(rf"^@shader\nfn {part}\(.*?(?=\n\n)", text, re.S | re.M):
        return shader[0]
    return textwrap.dedent(re.search(rf"^ *(?:#|//) @{part}\n(.*?)^ *(?:#|//) @end", text, re.S | re.M)[1]).rstrip("\n")


def code(m):  # %%code:program:part:id=..|mark=..|note=..%%
    name, part, *rest = m[1].split(":", 2)
    options = dict(x.split("=", 1) for x in rest[0].split("|")) if rest else {}
    attrs = "".join(f' id="{v}"' if k == "id" else f' data-{k}="{html.escape(v)}"' for k, v in options.items())
    return f'<pre class="src" data-code tabindex="0"{attrs}>{html.escape(region(name, part))}</pre>'


# The loop of `count` in search.water, as `--release` makes it on x86-64
ASM = [
    (".loop:",), ("test", "rsi, rsi"), ("js", ".panic"), ("cmp", "rsi, rcx", "bounds check"), ("jg", ".panic"),
    ("movdqu", "xmm1, [r15+rsi]", "16 bytes"), ("pcmpeqb", "xmm1, xmm0", "compared at once"), ("pmovmskb", "eax, xmm1"),
    ("...", "", "17 instructions count the bits in eax"), ("add", "rdi, rax"), ("lea", "rax, [rsi+16]"), ("add", "rsi, 32"),
    ("cmp", "rsi, r14", "loop condition"), ("mov", "rsi, rax"), ("jle", ".loop"),
]


def asm_line(op, args=None, note=None):
    if args is None:
        return op
    return f'  <span class="f">{op:<9}</span>{args}' + (f'<i class="note">{note}</i>' if note else "")


def face(name, file, weight):
    data = base64.b64encode((HERE / "fonts" / file).read_bytes()).decode()
    return f'@font-face{{font-family:"{name}";font-weight:{weight};font-display:swap;src:url(data:font/woff2;base64,{data})format("woff2")}}'


def js(value):
    return json.dumps(value, ensure_ascii=False).replace("<", "\\u003c")


ICON = (
    "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='-9 0 58 58'%3E%3Cpath fill='%232f8fe3' d='M20 1.5C22 1.5 23.2 4 "
    "24.6 6.8 29.6 16.6 40 26.4 40 38.2A20 19.8 0 0 1 0 38.2C0 26.4 10.4 16.6 15.4 6.8 16.8 4 18 1.5 20 1.5Z'/%3E%3C/svg%3E"
)


def page(rec, err, programs):
    read = lambda path: (HERE / path).read_text()
    liquid = read("page/liquid.water")  # its license goes into the page too
    notice = liquid[liquid.index("# MIT License"):liquid.index("\n\n", liquid.index("# MIT License"))].replace("\n# ", "\n").replace("\n#", "\n")[2:]
    body = re.sub(r"%%code:(.*?)%%", code, read("page/body.html"))
    body = body.replace("%%ASM%%", "\n".join(asm_line(*a) for a in ASM)).replace("%%GH%%", GITHUB)
    # The address is there as soon as the program is
    port = f'<a href="{GITHUB}/tree/main/apps/wgrep">wgrep</a>' if (ROOT / "apps/wgrep").exists() else "wgrep"
    tabs = "".join(f'<button role="tab"{"" if i else " aria-selected=\"true\""}>{t["name"]}</button>' for i, t in enumerate(BENCH["tabs"]))
    body = body.replace("%%WGREP%%", port).replace("%%BENCH%%", tabs).replace("%%NOTES%%", "".join(f'<p class="live">{n}</p>' for n in BENCH["notes"])).replace("%%TIME%%", str(BENCH["tabs"][0]["rows"][0][1][0]))
    fonts = "\n".join([
        face("OpenMono Kinky", "openmono-kinky-400.woff2", 400), face("OpenMono Kinky", "openmono-brand-700.woff2", 700),
        face("OpenMono Cond", "openmono-cond-500.woff2", 500), face("Anton", "anton.woff2", 400),
    ])
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Water language</title>
<meta name="description" content="{ABOUT}"><link rel="canonical" href="{ADDRESS}/">
<meta property="og:type" content="website"><meta property="og:url" content="{ADDRESS}/"><meta property="og:title" content="Water language"><meta property="og:description" content="{ABOUT}">
<meta property="og:image" content="{ADDRESS}/preview.jpg">
<meta property="og:image:width" content="1200"><meta property="og:image:height" content="630"><meta name="twitter:card" content="summary_large_image">
<meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="{ICON}">
<!-- Fonts: OpenMono (c) Renzhi Li, Ahmed Hatem, Anomaly. Anton (c) The Anton Project Authors. Both under the SIL Open Font License 1.1, https://openfontlicense.org -->
<!-- The liquid follows a program under this license:
{notice} -->
<style>{fonts}
{read("page/style.css")}</style></head><body>
{body}
<script id="painter">
{read("wasm/water.js")}
{read("page/painter.js")}
</script>
<script>
// What the programs and the compiler print
const REC = {js(rec)};
const ERR = {js(err)};
// Water programs, compiled to WebAssembly
const WASM = {js(programs)};
{read("page/art.js")}
{read("page/page.js")}
</script></body></html>
"""


OUT.mkdir(parents=True, exist_ok=True)
PROGRAMS = OUT / "programs"  # with the library for HTML from the examples next to them
shutil.copytree(HERE / "programs", PROGRAMS, dirs_exist_ok=True)
shutil.copy(ROOT / "examples/html.water", PROGRAMS)
for name in ["liquid", "pixels", "duck", "maths", "shader", "shapes"]:
    shutil.copy(HERE / f"page/{name}.water", PROGRAMS)
# For the editor: the compiler of this repository, which has `std.web`, and the page says so. The C code that it adds to native programs
# stays out: 600 of 2600 KB.
EDITOR = OUT / "editor"
shutil.rmtree(EDITOR, ignore_errors=True)
for name in ["compiler", "std", "runtime"]:
    shutil.copytree(ROOT / name, EDITOR / name)
must(WATER, "run", "compiler/embed.water", cwd=EDITOR)
COMPILER = EDITOR / "compiler"
shutil.copy(HERE / "editor/live.water", COMPILER)
for path in COMPILER.glob("*.water"):  # as in bootstrap.sh
    path.write_text(re.sub(r"(?m)^( *with [a-z_]+) = ([A-Za-z_.]+):$", r"\1: \2:", re.sub(r"(?m)^( *with [a-z_]+) = Scope\.", r"\1: Scope = Scope.", path.read_text())))
(COMPILER / "files.water").write_text(re.sub(r'(?m)^const (RUNTIME|EVAL|TLS|PROBE|UNPACK|LOCKED|LLDB) = ".*"$', r'const \1 = ""', (COMPILER / "files.water").read_text()))
with ThreadPoolExecutor() as pool:
    jobs = {n: pool.submit(wasm, PROGRAMS / f"{n}.water", HERE / "wasm/wasm.c", "-Oz") for n in LIVE}
    asyncify = ["-O3", "--asyncify", "--pass-arg=asyncify-imports@water.next", "-O3"]
    live = pool.submit(wasm, COMPILER / "live.water", HERE / "wasm/wasm.c", "-O2", stack=8)
    jobs["art"] = pool.submit(wasm, HERE / "page/art.water", HERE / "page/art.c", *asyncify)
    list(pool.map(native, [*LIVE, "tasks", "waves"]))
    text = page(record(), messages(), {n: j.result() for n, j in jobs.items()})
PUBLIC = HERE / "public"
shutil.rmtree(PUBLIC, ignore_errors=True)
PUBLIC.mkdir()
(PUBLIC / "index.html").write_text(text)
shutil.copy(HERE / "page/preview.jpg", PUBLIC)
docs.write(PUBLIC / "docs", "/", VERSION)
fonts = "\n".join([face("OpenMono Kinky", "openmono-kinky-400.woff2", 400), face("OpenMono Cond", "openmono-cond-500.woff2", 500), face("Anton", "anton.woff2", 400)])
editor.write(PUBLIC, base64.b64decode(live.result()), alone(), fonts, ICON, ADDRESS, f"from the main branch, after {VERSION}")
print(f"{(PUBLIC / 'index.html').relative_to(ROOT)}: {len(text) // 1024} KB")
