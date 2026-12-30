"""Makes public/try.html, an editor whose errors come from the compiler, and public/compiler.wasm, which it loads when somebody reaches for the code."""

import hashlib
import html
import json
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent / "editor"
GITHUB = "https://github.com/gloomweaver/water"
EXAMPLES = [  # file, tab, what to do with it
    ("limit", "file", "this reads a file that `main` did not ask for. add it to the limit, or leave the file alone."),
    ("dropped", "error", "a full disk gets lost here. pass the error on, handle it, or drop it on purpose with `let _ =`."),
    ("arm", "match", "nobody said what rain costs. add an arm for it, or take it off the menu."),
]


def recorded(code):  # what the module says about it, run as the page does
    script = """globalThis.fs = require("fs"); eval(fs.readFileSync(process.argv[1], "utf8"));
const r = runWater(new WebAssembly.Module(fs.readFileSync(process.argv[2])), { env: { HOME: "/" }, files: { "/main.water": fs.readFileSync(0, "utf8") } });
if (r.code) throw new Error(r.err); process.stdout.write(r.out)"""
    return subprocess.run(["node", "-e", script, HERE.parent / "wasm/water.js", recorded.module], input=code, capture_output=True, text=True, check=True).stdout


def write(public, compiler, fonts, icon, address, version):  # `compiler` is the module's bytes, `fonts` the style that has them
    read = lambda name: (HERE / name).read_text()
    recorded.module = public / "compiler.wasm"
    recorded.module.write_bytes(compiler)
    examples = [{"code": read(f"{name}.water").rstrip("\n"), "hint": hint.replace("`", ""), "out": recorded(read(f"{name}.water").rstrip("\n"))} for name, _, hint in EXAMPLES]
    size = subprocess.run(["gzip", "-9c", recorded.module], capture_output=True, check=True).stdout
    body = read("body.html").replace("%%GH%%", GITHUB).replace("%%VERSION%%", version).replace("%%SIZE%%", f"{round(len(size) / 1e4) * 10} KB")
    body = body.replace("%%TABS%%", "".join(f'<button role="tab">{html.escape(tab)}</button>' for _, tab, _ in EXAMPLES))
    js = lambda value: json.dumps(value, ensure_ascii=False).replace("<", "\\u003c")
    about = "Write Water in the browser and see what its compiler says."
    (public / "try.html").write_text(f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Try Water</title>
<meta name="description" content="{about}"><link rel="canonical" href="{address}/try">
<meta property="og:type" content="website"><meta property="og:url" content="{address}/try"><meta property="og:title" content="Try Water"><meta property="og:description" content="{about}">
<meta property="og:image" content="{address}/preview.jpg"><meta name="twitter:card" content="summary_large_image">
<meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="{icon}">
<!-- Fonts: OpenMono (c) Renzhi Li, Ahmed Hatem, Anomaly. Anton (c) The Anton Project Authors. Both under the SIL Open Font License 1.1, https://openfontlicense.org -->
<style>{fonts}
{read("style.css")}</style></head><body>
{body}
<script type="text/plain" id="worker">
{(HERE.parent / "wasm/water.js").read_text()}
{read("worker.js")}
</script>
<script>
const COMPILER = "compiler.wasm?{hashlib.sha256(compiler).hexdigest()[:8]}"; // so that no older copy in a cache is taken for it
const EXAMPLES = {js(examples)};
{read("colors.js")}
{read("editor.js")}
{read("assist.js")}
open(0);
</script></body></html>
""")
