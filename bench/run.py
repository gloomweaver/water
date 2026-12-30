#!/usr/bin/env python3
"""Measures the compiler and compiled programs: python3 bench/run.py [path of the compiler]
Needs `./bootstrap.sh` first. Every time is the best of several runs, because other work only makes a run slower."""
import os, shutil, subprocess, sys, tempfile, time, http.client

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WATER = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else f"{ROOT}/target/bootstrap/water"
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
BACKENDS = ["qbe", "cranelift"]
CLIF = os.path.join(os.path.dirname(WATER), "water-cranelift")
print("\nms             lines   to IR   qbe+as  cranelift  link   build: qbe  cranelift   compiler MiB   KiB: qbe  cranelift")
with open(f"{TMP}/hello.water", "w") as f: f.write('fn main(io: cap Stdio):\n  io.print("hello")\n')
RT = [f"{TMP}/rt.o", f"{TMP}/tls.o"]
for o in RT: subprocess.run(["cc", "-O2", "-c", "-o", o, "runtime/" + os.path.basename(o)[:-1] + "c"], check=True, cwd=ROOT)
exe = {}
for name, src, flags in [("hello", f"{TMP}/hello.water", []), ("sqlite", "examples/sqlite.water", ["-lsqlite3"]), ("server", "examples/server.water", []), ("json test", "tests/run/json.water", [])]:
    x = f"{TMP}/x"
    whole, sizes = [], []
    for b in BACKENDS:
        e = exe[name] = f"{TMP}/{name.replace(' ', '_')}-{b}"
        cmd = [WATER, "build", f"--backend={b}", *flags, src, "-o", e]
        once(cmd)  # fills the cache with the runtime
        whole.append(best(cmd, 15)[0]); sizes.append(size(e)[0])
    front = best([WATER, "ir", *flags, src], 15)
    ir = output([WATER, "ir", *flags, src]).decode()
    open(f"{x}.ir", "w").write(ir)
    # What QBE gets: a stand-in keeps a copy.
    os.makedirs(f"{TMP}/bin", exist_ok=True)
    with open(f"{TMP}/bin/qbe", "w") as f: f.write(f'#!/bin/sh\nfor a in "$@"; do last="$a"; done\ncp "$last" {x}.ssa\nexec {shutil.which("qbe")} "$@"\n')
    os.chmod(f"{TMP}/bin/qbe", 0o755)
    subprocess.run([WATER, "build", "--backend=qbe", *flags, src, "-o", x], check=True, cwd=ROOT, env={**os.environ, "PATH": f"{TMP}/bin:" + os.environ["PATH"]})
    q = best(["qbe", "-o", f"{x}.s", f"{x}.ssa"], 15)[0] + best(["as", "-o", f"{x}.q.o", f"{x}.s"], 15)[0]
    c = best([CLIF, f"{x}.ir", f"{x}.o"], 15)[0]
    l = best(["cc", "-o", x, f"{x}.o", *RT, *flags, "-lpthread", "-lm"], 15)[0]
    n = sum(1 for _ in open(os.path.join(ROOT, src)))
    print(f"{name:12} {n:7} {front[0]*1000:7.1f} {q*1000:8.1f} {c*1000:10.1f} {l*1000:5.1f} {whole[0]*1000:12.1f} {whole[1]*1000:10.1f} {front[1]:14.1f} {sizes[0]:10.0f} {sizes[1]:10.0f}")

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
        c = http.client.HTTPConnection("127.0.0.1", 8080, timeout=5); c.request("GET", "/greet/Ada"); r = c.getresponse(); assert r.status == 200; r.read(); c.close()
    if sys.platform == "linux": print(f"server, 2000 requests{rss():6.1f}")
finally: p.kill(); p.wait()

print("\nseconds, MiB    Water, QBE     Cranelift       LLVM           C -O0          C -O2          clang -O2")
for name in ["fib", "sieve", "nbody", "words"]:
    cmds = []
    for b in [*BACKENDS, "llvm"]: cmds.append([f"{TMP}/{name}-{b}"]); once([WATER, "build", f"--backend={b}", f"bench/{name}.water", "-o", cmds[-1][0]])
    for o in ("-O0", "-O2"): cmds.append([f"{TMP}/{name}{o}"]); subprocess.run(["cc", o, "-o", cmds[-1][0], f"bench/{name}.c"], check=True, cwd=ROOT)
    cmds.append([f"{TMP}/{name}-clang"]); subprocess.run(["clang", "-O2", "-o", cmds[-1][0], f"bench/{name}.c"], check=True, cwd=ROOT)
    if len({output(c) for c in cmds}) != 1: sys.exit(f"{name}: the programs do not agree")
    print(f"{name:10}" + "".join(f"{t:9.3f} {m:5.1f}M" for t, m in (best(c, 7) for c in cmds)))
shutil.rmtree(TMP)
