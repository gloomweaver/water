// Runs programs that `water` compiled to WebAssembly. `runWater(module, options)` gives {out, err, code}; it runs to the end in one go.
// A program reaches nothing but what is passed here: args, env, stdin, files (an object of path -> text, which it changes).
(function (global) {
  const ERR = { NO_FILE: 2, BAD_FILE: 9, EXISTS: 17, NOT_DIR: 20, IS_DIR: 21, MISSING: 38, NOT_EMPTY: 39 };
  const enc = new TextEncoder(), dec = new TextDecoder("utf-8", { ignoreBOM: true });
  class Exit { constructor(code) { this.code = code; } }

  // Files in memory. Folders are there if something is in them, or if they were made.
  class Files {
    constructor(texts) {
      this.files = new Map(); this.times = new Map(); this.dirs = new Set(["/"]); this.open = new Map(); this.next = 1;
      for (const [p, t] of Object.entries(texts)) { const at = this.path(p); this.files.set(at, typeof t === "string" ? enc.encode(t) : t); this.times.set(at, Date.now()); this.parents(at); }
    }
    path(p) { const out = []; for (const s of p.split("/")) if (s === "..") out.pop(); else if (s && s !== ".") out.push(s); return "/" + out.join("/"); }
    parent(p) { return p.slice(0, p.lastIndexOf("/")) || "/"; }
    parents(p) { while (p !== "/") this.dirs.add(p = this.parent(p)); }
    begin(f) { this.open.set(this.next, f); return this.next++; }
    make(p) {
      if (this.dirs.has(p) || this.files.has(p)) return -ERR.EXISTS;
      if (!this.dirs.has(this.parent(p))) return -ERR.NO_FILE;
      this.dirs.add(p); return 0;
    }
    put(p, bytes) {
      if (this.dirs.has(p)) return -ERR.IS_DIR;
      if (!this.dirs.has(this.parent(p))) return this.files.has(this.parent(p)) ? -ERR.NOT_DIR : -ERR.NO_FILE;
      this.files.set(p, bytes); this.times.set(p, Date.now()); return 0;
    }
    get(p) { return this.files.get(p) ?? (this.dirs.has(p) ? -ERR.IS_DIR : -ERR.NO_FILE); }
    list(p) {
      if (!this.dirs.has(p)) return this.files.has(p) ? -ERR.NOT_DIR : -ERR.NO_FILE;
      const names = [...this.dirs, ...this.files.keys()].filter(x => x !== "/" && this.parent(x) === p).map(x => x.slice(x.lastIndexOf("/") + 1) + "\0");
      return enc.encode(names.join(""));
    }
    remove(p) {
      this.times.delete(p);
      if (this.files.delete(p)) return 0;
      if (!this.dirs.has(p)) return -ERR.NO_FILE;
      if (this.list(p).length) return -ERR.NOT_EMPTY;
      this.dirs.delete(p); return 0;
    }
    rename(a, b) {
      if (this.dirs.has(a)) {
        if (this.files.has(b)) return -ERR.NOT_DIR;
        for (const s of [this.dirs, this.files]) for (const k of [...s.keys()]) if (k === a || k.startsWith(a + "/")) {
          const to = b + k.slice(a.length); if (s === this.files) s.set(to, s.get(k)); else s.add(to); s.delete(k);
        }
        return 0;
      }
      const f = this.files.get(a); if (!f) return -ERR.NO_FILE;
      const r = this.put(b, f); if (!r && a !== b) { this.files.delete(a); this.times.delete(a); } return r;
    }
  }

  const NOTHING = new Proxy({}, { get: () => () => -ERR.MISSING });
  function host(o) {
    let mem, text = new Uint8Array(0);
    const net = o.net ?? NOTHING, files = o.files instanceof Files ? o.files : new Files(o.files ?? {}), args = o.args ?? [], env = o.env ?? {};
    let stdin = typeof o.stdin === "object" ? o.stdin : enc.encode(o.stdin ?? "");
    const bytes = (p, n) => new Uint8Array(mem.buffer, p, n), str = (p, n) => dec.decode(bytes(p, n));
    const give = t => { if (typeof t === "number") return t; text = typeof t === "string" ? enc.encode(t) : t; return text.length; };
    const join = (a, b) => { const r = new Uint8Array(a.length + b.length); r.set(a); r.set(b, a.length); return r; };
    // In the order of the list in runtime/wasm.c
    const calls = [
      (a, b, n) => give(args[n]),
      a => Object.hasOwn(env, a()) ? give(env[a()]) : -ERR.NO_FILE,
      (a, b, n) => { const i = stdin.indexOf(10), k = n || (i < 0 ? stdin.length : i + 1), r = stdin.slice(0, k); stdin = stdin.subarray(r.length); return give(r); },
      a => give(files.get(files.path(a()))),
      (a, b) => files.put(files.path(a()), b(true).slice()),
      (a, b, how) => {  // 0 read, 1 create, 2 append
        const p = files.path(a()), have = files.get(p);
        if (how === 0 ? typeof have === "number" && have !== -ERR.IS_DIR : have === -ERR.IS_DIR) return have;
        if (how === 1 || how === 2 && typeof have === "number") { const r = files.put(p, new Uint8Array(0)); if (r < 0) return r; }
        return files.begin({ p, how, at: 0 });
      },
      (a, b, n) => {
        const f = files.open.get(Math.floor(n / 2 ** 24)); if (!f || f.how) return -ERR.BAD_FILE;
        const r = files.get(f.p); if (typeof r === "number") return r;
        const at = a(), from = at ? Number(at) : f.at, part = r.slice(from, from + n % 2 ** 24); if (!at) f.at += part.length; return give(part);
      },
      (a, b, n) => { const f = files.open.get(n); return f && f.how ? files.put(f.p, join(files.files.get(f.p) ?? new Uint8Array(0), a(true))) : -ERR.BAD_FILE; },
      (a, b, n) => files.open.delete(n) ? 0 : -ERR.BAD_FILE,
      a => give(files.list(files.path(a()))),
      (a, b, n) => { const p = files.path(a()); if (n) return files.times.get(p) ?? Date.now(); if (files.dirs.has(p)) return 0; const r = files.get(p); return typeof r === "number" ? r : r.length + 1; },
      a => files.make(files.path(a())),
      a => files.remove(files.path(a())),
      (a, b) => files.rename(files.path(a()), files.path(b())),
      () => args.length,
      // A network, in the order of CONNECT and what follows it. `net` is not real either: ../editor/net.js is one.
      (a, b, n) => net.connect(a(), Number(n), false),
      (a, b, n) => net.connect(a(), Number(n), true),
      (a, b, n) => net.listen(a(), Number(n)),
      (a, b, n) => net.accept(n),
      (a, b, n) => give(net.read(Math.floor(n / 2 ** 24), n % 2 ** 24)),
      (a, b, n) => net.write(n, a(true).slice()),
      (a, b, n) => net.finish(n),
      (a, b, n) => net.close(n),
      (a, b, n) => net.port(n),
      (a, b, n) => give(net.peer(n)),
      // Other programs, for the compiler
      (a) => o.programs?.start(files.path(a().split("\0")[0])) ?? -ERR.MISSING,
      (a, b, n) => o.programs?.tell(n, a(true).slice()) ?? -ERR.MISSING,
      (a, b, n) => give(o.programs?.hear(Math.floor(n / 2 ** 24), n % 2 ** 24) ?? -ERR.MISSING),
      (a, b, n) => o.programs?.halt(n) ?? -ERR.MISSING,
    ];
    // `tape` has what the clock and the random numbers gave when the same program ran before, so that it does the same again.
    const tape = o.tape, once = f => { if (!tape) return f(); if (tape.at === tape.all.length) tape.all.push(f()); return tape.all[tape.at++]; };
    const bits = new BigInt64Array(1), bad = new DataView(new ArrayBuffer(8));
    bad.setBigUint64(0, 0x7ff8000000000001n);
    return {
      attach(m) { mem = m; },
      imports: { water: {
        write: (fd, p, n) => o.write(fd, bytes(p, n)),
        exit: code => { throw new Exit(code); },
        call: (what, a, an, b, bn, n) => BigInt(calls[what](raw => raw ? bytes(a, an) : str(a, an), raw => raw ? bytes(b, bn) : str(b, bn), Number(n))),
        take: p => bytes(p, text.length).set(text),
        clock: mono => once(() => mono ? BigInt(Math.round(performance.now() * 1e6)) : BigInt(Math.round((performance.timeOrigin + performance.now()) * 1e3)) * 1000n),
        random: () => once(() => crypto.getRandomValues(bits)[0]),
        digits: (v, k, p) => { const s = v.toExponential(k); bytes(p, s.length).set(enc.encode(s)); return s.length; },
        // What `strtod` of C reads, apart from hexadecimal numbers
        parse: (p, n) => {
          const s = str(p, n), m = /^\s*([+-]?)(?:(\d+\.?\d*(?:e[+-]?\d+)?|\.\d+(?:e[+-]?\d+)?)|(inf(?:inity)?)|(nan))$/i.exec(s);
          if (!m) return bad.getFloat64(0);
          const v = m[2] ? Number(m[2]) : m[3] ? Infinity : NaN; return m[1] === "-" ? -v : v;
        },
      } },
    };
  }

  function runWater(module, o = {}) {
    const parts = { 1: [], 2: [] };
    const h = host({ ...o, write: (fd, b) => parts[fd].push(b.slice()) });
    let code = 0;
    const i = new WebAssembly.Instance(module, h.imports);
    h.attach(i.exports.memory);
    try { code = i.exports.main(); } catch (e) {
      if (e instanceof Exit) code = e.code;
      else { code = 134; parts[2].push(enc.encode("the program was stopped: " + e.message + "\n")); }
    }
    const all = fd => { const n = parts[fd].reduce((n, p) => n + p.length, 0), r = new Uint8Array(n); let at = 0; for (const p of parts[fd]) { r.set(p, at); at += p.length; } return dec.decode(r); };
    return { out: all(1), err: all(2), code, ok: code === 0 };
  }
  global.runWater = runWater; global.waterHost = host; global.WaterFiles = Files; global.waterParts = { ERR, Exit, enc };
})(globalThis);
