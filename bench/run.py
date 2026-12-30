#!/usr/bin/env python3
"""Measures the compiler and compiled programs: python3 bench/run.py [path of the compiler]
Needs `cargo build --release` first. Every time is the best of several runs, because other work only makes a run slower."""
import os, shutil, subprocess, sys, tempfile, time, http.client

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WATER = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else f"{ROOT}/target/release/water"
TMP = tempfile.mkdtemp(prefix="water-bench-")

subprocess.run(["cc", "-O2", "-o", f"{TMP}/measure", f"{ROOT}/bench/measure.c"], check=True)
def once(cmd):
    """Seconds and the largest resident memory in MiB, of the program or of one that it started."""
    p = subprocess.run([f"{TMP}/measure", *cmd], stderr=subprocess.PIPE, cwd=ROOT, text=True)
    if p.returncode: sys.exit(f"failed: {cmd}\n{p.stderr}")
    t, m = p.stderr.splitlines()[-1].split()
    return float(t), int(m) / 1024
def best(cmd, runs):
    r = [once(cmd) for _ in range(runs)]
    return min(x[0] for x in r), min(x[1] for x in r)
def output(cmd): return subprocess.run(cmd, stdout=subprocess.PIPE, cwd=ROOT, check=True).stdout
def size(path):
    s = f"{TMP}/stripped"
    subprocess.run(["strip", "-o", s, path], check=True)
    return os.path.getsize(path) / 1024, os.path.getsize(s) / 1024

print(f"compiler                {size(WATER)[0]:8.0f} KiB, stripped {size(WATER)[1]:.0f} KiB")
print("\nprogram        lines   to IR   qbe  cc+link  whole build   memory: water  qbe  link   size KiB  stripped")
with open(f"{TMP}/hello.water", "w") as f: f.write('fn main(io: cap Io):\n  io.print("hello")\n')
exe = {}
for name, src, flags in [("hello", f"{TMP}/hello.water", []), ("sqlite", "examples/sqlite.water", ["-lsqlite3"]), ("server", "examples/server.water", []), ("json test", "tests/run/json.water", [])]:
    e = exe[name] = f"{TMP}/{name.replace(' ', '_')}"
    once([WATER, "build", *flags, src, "-o", e])  # fills the cache with the runtime
    whole = best([WATER, "build", *flags, src, "-o", e], 15)
    front = best([WATER, "ir", *flags, src], 15)
    open(f"{TMP}/x.ssa", "wb").write(output([WATER, "ir", *flags, src]))
    q = best(["qbe", "-o", f"{TMP}/x.s", f"{TMP}/x.ssa"], 15)
    subprocess.run(["cc", "-O2", "-c", "-o", f"{TMP}/rt.o", "runtime/rt.c"], check=True, cwd=ROOT)
    c = best(["cc", "-o", f"{TMP}/x", f"{TMP}/x.s", f"{TMP}/rt.o", *flags, "-lpthread", "-lm"], 15)
    n = sum(1 for _ in open(os.path.join(ROOT, src)))
    a, b = size(e)
    print(f"{name:12} {n:7} {front[0]*1000:5.1f}ms {q[0]*1000:4.1f}ms {c[0]*1000:5.1f}ms {whole[0]*1000:9.1f}ms {front[1]:13.1f}M {q[1]:4.1f}M {c[1]:4.1f}M {a:9.0f} {b:9.0f}")

print("\nrunning              memory MiB")
print(f"hello                {best([exe['hello']], 10)[1]:6.1f}")
print(f"sqlite               {best([exe['sqlite']], 10)[1]:6.1f}")
p = subprocess.Popen([exe["server"]], stdout=subprocess.DEVNULL)
try:
    for _ in range(100):
        try: http.client.HTTPConnection("127.0.0.1", 8080, timeout=5).connect(); break
        except OSError: time.sleep(0.05)
    def rss(): return int(next(l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")).split()[1]) / 1024
    if sys.platform == "linux": print(f"server, idle         {rss():6.1f}")
    for _ in range(2000):
        c = http.client.HTTPConnection("127.0.0.1", 8080, timeout=5); c.request("GET", "/greet?name=Ada"); r = c.getresponse(); assert r.status == 200; r.read(); c.close()
    if sys.platform == "linux": print(f"server, 2000 requests{rss():6.1f}")
finally: p.kill(); p.wait()

print("\nseconds, MiB        Water          C -O0          C -O2     Water / -O0  Water / -O2")
for name in ["fib", "sieve", "nbody", "words"]:
    cmds = [[f"{TMP}/{name}"], [f"{TMP}/{name}0"], [f"{TMP}/{name}2"]]
    once([WATER, "build", f"bench/{name}.water", "-o", cmds[0][0]])
    for k, o in ((1, "-O0"), (2, "-O2")): subprocess.run(["cc", o, "-o", cmds[k][0], f"bench/{name}.c"], check=True, cwd=ROOT)
    if len({output(c) for c in cmds}) != 1: sys.exit(f"{name}: the programs do not agree")
    r = [best(c, 7) for c in cmds]
    print(f"{name:12}" + "".join(f"{t:8.3f} {m:5.1f}M" for t, m in r) + f"{r[0][0]/r[1][0]:12.2f}x{r[0][0]/r[2][0]:12.2f}x")
shutil.rmtree(TMP)
