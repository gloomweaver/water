#!/usr/bin/env python3
"""Compares the compiler's reader and parser with check.py on damaged inputs.

Run: python3 tests/syntax/differential.py [count] [seed]
WATER_BIN names the compiler; without it, it is the one that bootstrap.sh made.
"""
import os, pathlib, random, subprocess, sys
sys.dont_write_bytecode = True
import check

BITS = ["", " ", "\n", "\n  ", "\n    ", ":", ":\n", ":\n  ", "(", ")", "[", "]", ",", "<", ">", "$", '"', "'", "x", "1", "0", "_", ".",
        "->", "=>", "=", "|", "&", "-", "!", "!:\n  ", "@", "{", "}", "{x}", "if ", "then ", "else", "match ", "fn", "let ", "cap ", "with ", "comptime", "quote", "#", "\t", "\\", "é"]
count, seed = [int(x) for x in (sys.argv[1:] + ["20000", "1"][len(sys.argv) - 1:])]
rng = random.Random(seed)
pool = [src for _, _, src, _ in check.cases()]
srcs = []
for _ in range(count):
    s = list(rng.choice(pool))
    for _ in range(rng.randint(1, 4)):
        k = rng.randint(0, len(s)); s[k:k + rng.randint(0, 3)] = rng.choice(BITS)
    srcs.append("".join(s))
binary = os.environ.get("WATER_BIN") or pathlib.Path(__file__).parents[2] / "target/bootstrap/water"
bad = 0
for layer, f in (("reader", lambda s: check.read(s).dump()), ("grammar", check.parse)):
    out = subprocess.run([binary, "syntax-outcomes", layer], input="\x1f".join(srcs).encode(), capture_output=True)
    got = out.stdout.decode().split("\n")
    for s, g in zip(srcs, got):
        want = check.outcome(f, s)
        if check.norm(want) != check.norm(g):
            bad += 1
            if bad <= 5: print(f"{layer}: {s!r}\n  check.py {want}\n  compiler {g}")
    if len(got) != len(srcs) + 1: bad += 1; print("compiler stopped early:", out.stderr.decode()[-300:])
print(f"{count} inputs through both layers, {bad} differences")
sys.exit(bad > 0)
