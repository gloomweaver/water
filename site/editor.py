"""Makes public/try.html, an editor whose errors come from the compiler, and public/compiler.wasm, which it loads when somebody reaches for the code."""

import base64
import hashlib
import html
import json
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent / "editor"
GITHUB = "https://github.com/gloomweaver/water"
EXAMPLES = [  # file, tab, what to do with it
    ("caps", "caps", "run it. then take a cap away from `main`, or ask for `Net`."),
    ("limit", "limit", "only notes/ is open. with `**`, the secret comes out."),
    ("tasks", "tasks", "tasks take turns here. at home, each one has a thread."),
    ("serve", "server", "run it, sign the wall, and look at what it wrote into its folder."),
    ("ask", "client", "the limit refuses one address. allow it, or change what the other one answers."),
    ("rain", "canvas", "run it and move the pointer. then change the rain."),
    ("overflow", "overflow", "run it and see where it stops. `*%` lets the number wrap."),
    ("dropped", "error", "a full disk gets lost. pass it on with `?`, or drop it with `let _ =`."),
    ("arm", "match", "nobody said what rain costs. add an arm, or take it off the menu."),
]


# What the page and its workers may load: only `compiler.wasm`. Programs of visitors reach nothing but the functions in ../wasm/water.js, and
# this holds even if that has a mistake.
POLICY = "default-src 'none'; connect-src 'self'; worker-src blob:; script-src 'unsafe-inline' 'wasm-unsafe-eval' blob:; style-src 'unsafe-inline'; font-src data:; img-src 'self' data:; base-uri 'none'; form-action 'none'"


def compiling():  # the script that runs the compiler, with the files next to `main.water`
    files = {f"/{p.name}": p.read_text() for p in [*sorted((HERE / "modules").glob("*.water")), HERE / "screen.water"]}
    return f"const MODULES = {js(files)};\n" + (HERE / "compile.js").read_text()


def js(value):
    return json.dumps(value, ensure_ascii=False).replace("<", "\\u003c")


def recorded(code):  # what the module says about it, run as the page does
    script = """globalThis.fs = require("fs"); for (const at of [1, 2]) eval(fs.readFileSync(process.argv[at], "utf8"));
eval(process.argv[3] + "; globalThis.compile = compile");
const module = (at) => new WebAssembly.Module(fs.readFileSync(process.argv[at]));
const r = compile(module(4), module(5), fs.readFileSync(0, "utf8"), ["check", ...process.argv.slice(6)], new Map());
if (r.stopped) throw new Error(r.stopped); process.stdout.write(r.out)"""
    return subprocess.run(["node", "-e", script, HERE.parent / "wasm/water.js", HERE.parent / "wasm/alone.js", compiling(), recorded.module, recorded.runtime, *json.loads((HERE / "table.json").read_text())], input=code, capture_output=True, text=True, check=True).stdout


def write(public, compiler, runtime, fonts, icon, address, version):  # `compiler` is a module, `runtime` the file of one, `fonts` the style that has them
    read = lambda name: (HERE / name).read_text()
    recorded.module = public / "compiler.wasm"
    recorded.module.write_bytes(compiler)
    recorded.runtime = runtime
    examples = []
    for name, _, hint in EXAMPLES:
        code = read(f"{name}.water").rstrip("\n")
        examples.append({"code": code, "hint": hint.replace("`", ""), **json.loads(recorded(code))})
    size = subprocess.run(["gzip", "-9c", recorded.module], capture_output=True, check=True).stdout
    body = read("body.html").replace("%%GH%%", GITHUB).replace("%%VERSION%%", version).replace("%%SIZE%%", f"{round(len(size) / 1e4) * 10} KB")
    body = body.replace("%%TABS%%", "".join(f'<button role="tab">{html.escape(tab)}</button>' for _, tab, _ in EXAMPLES))
    about = "Write and run Water in the browser, with the real compiler."
    (public / "try.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Try Water</title>
<meta name="description" content="{about}"><link rel="canonical" href="{address}/try">
<meta property="og:type" content="website"><meta property="og:url" content="{address}/try"><meta property="og:title" content="Try Water"><meta property="og:description" content="{about}">
<meta property="og:image" content="{address}/preview.jpg"><meta name="twitter:card" content="summary_large_image">
<meta http-equiv="content-security-policy" content="{POLICY}">
<meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="{icon}">
<!-- Fonts: OpenMono (c) Renzhi Li, Ahmed Hatem, Anomaly. Anton (c) The Anton Project Authors. Both under the SIL Open Font License 1.1, https://openfontlicense.org -->
<style>{fonts}
{read("style.css")}</style></head><body>
{body}
<script type="text/plain" id="host">
{(HERE.parent / "wasm/water.js").read_text()}{(HERE.parent / "wasm/alone.js").read_text()}
</script>
<script type="text/plain" id="compiler">
{compiling()}{read("worker.js")}
</script>
<script type="text/plain" id="runner">
{read("net.js")}{read("screen.js")}{read("runner.js")}
</script>
<script>
const COMPILER = "compiler.wasm?{hashlib.sha256(compiler).hexdigest()[:8]}"; // so that no older copy in a cache is taken for it
const RUNTIME = "{base64.b64encode(runtime.read_bytes()).decode()}";
const EXAMPLES = {js(examples)};
const TABLE = {js(json.loads(read("table.json")))}; // what the made-up addresses answer at first
{read("colors.js")}
{read("editor.js")}
{read("assist.js")}
{read("run.js")}
{read("network.js")}
{read("canvas.js")}
to("");
fresh();
open(0);
</script></body></html>
""")
