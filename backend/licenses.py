#!/usr/bin/env python3
# Writes licenses.txt: the packages that are in water-cranelift and libwater_jit.a, and their licenses. Run it after a
# change of a Cargo.lock, with the packages downloaded.
import json, os, re, subprocess
os.chdir(os.path.dirname(os.path.abspath(__file__)))
used, found = set(), {}
for name in ("cranelift", "jit"):
    path = f"{name}/Cargo.toml"
    for target in ("aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "aarch64-apple-darwin"):
        tree = ["cargo", "tree", "--locked", "-e", "normal,no-proc-macro", "--prefix", "none", "-f", "{p}", "--target", target, "--manifest-path", path]
        for line in subprocess.run(tree, check=True, capture_output=True, text=True).stdout.splitlines():
            used.add(tuple(line.split()[:2]))
    meta = json.loads(subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--manifest-path", path], check=True, capture_output=True, text=True).stdout)
    for p in meta["packages"]:
        found[p["name"], "v" + p["version"]] = p
CODEGEN = next(k for k in sorted(used) if k[0] == "cranelift-codegen")
texts = {}
for key in sorted(used):
    p = found[key]
    if p["source"] is None:
        continue  # ours
    folder = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(folder) if re.match(r"(?i)(licen[sc]e|copying|unlicense)", f) and os.path.isfile(f"{folder}/{f}"))
    # Where there is a choice, MIT is the one that is taken.
    mit = [f for f in files if "mit" in f.lower()]
    files = mit if mit and re.search(r"MIT", p["license"]) and " AND " not in p["license"] else files
    if not files and p["name"].startswith(("cranelift-", "wasmtime-")) and p["license"] == found[CODEGEN]["license"]:
        folder, files = os.path.dirname(found[CODEGEN]["manifest_path"]), ["LICENSE"]  # another part of Cranelift
    if not files:
        raise SystemExit(f"{key} has no license file: {p['license']}, {p['repository']}")
    text = "\n\n".join(open(f"{folder}/{f}", encoding="utf-8").read().strip() for f in files)
    texts.setdefault(re.sub(r"[ \t]+\n", "\n", text), []).append(f"{key[0]} {key[1][1:]} ({p['license']})")
rust = open("../LICENSE", encoding="utf-8").read().strip().replace("MIT License\n\n", "")
rust = re.sub(r"^Copyright.*", "Copyright (c) The Rust Project Contributors", rust)
texts[rust] = ["The standard library of Rust (MIT OR Apache-2.0)"]
line = "\n\n" + "-" * 80 + "\n\n"
with open("licenses.txt", "w", encoding="utf-8") as f:
    f.write("water-cranelift and libwater_jit.a contain these packages, and so does a program that uses `eval`.")
    for text, names in sorted(texts.items(), key=lambda t: t[1]):
        f.write(line + "\n".join(names) + "\n\n" + text)
    f.write("\n")
print(len(used), "packages,", len(texts), "texts")
