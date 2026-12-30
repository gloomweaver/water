// Runs programs that `water` compiled to WebAssembly. `runWater(module, options)` gives {out, err, code}; it runs to the end in one go.
// A program reaches nothing but what is passed here: args, env, stdin, files (an object of path -> text, which it changes).
(function (global) {
  const ERR = { NO_FILE: 2, BAD_FILE: 9, EXISTS: 17, NOT_DIR: 20, IS_DIR: 21, NOT_EMPTY: 39 };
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

  function host(o) {
    let mem, text = new Uint8Array(0);
    const files = o.files instanceof Files ? o.files : new Files(o.files ?? {}), args = o.args ?? [], env = o.env ?? {};
    let stdin = enc.encode(o.stdin ?? "");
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
        if (how === 0 ? typeof have === "number" : have === -ERR.IS_DIR) return have;
        if (how === 1 || typeof have === "number") { const r = files.put(p, new Uint8Array(0)); if (r < 0) return r; }
        return files.begin({ p, how, at: 0 });
      },
      (a, b, n) => {
        const f = files.open.get(Math.floor(n / 2 ** 24)); if (!f || f.how) return -ERR.BAD_FILE;
        const r = files.get(f.p); if (typeof r === "number") return r;
        const part = r.slice(f.at, f.at + n % 2 ** 24); f.at += part.length; return give(part);
      },
      (a, b, n) => { const f = files.open.get(n); return f && f.how ? files.put(f.p, join(files.files.get(f.p) ?? new Uint8Array(0), a(true))) : -ERR.BAD_FILE; },
      (a, b, n) => files.open.delete(n) ? 0 : -ERR.BAD_FILE,
      a => give(files.list(files.path(a()))),
      (a, b, n) => { const p = files.path(a()); if (n) return files.times.get(p) ?? Date.now(); if (files.dirs.has(p)) return 0; const r = files.get(p); return typeof r === "number" ? r : r.length + 1; },
      a => files.make(files.path(a())),
      a => files.remove(files.path(a())),
      (a, b) => files.rename(files.path(a()), files.path(b())),
      () => args.length,
    ];
    const bits = new BigInt64Array(1), bad = new DataView(new ArrayBuffer(8));
    bad.setBigUint64(0, 0x7ff8000000000001n);
    return {
      attach(m) { mem = m; },
      imports: { water: {
        write: (fd, p, n) => o.write(fd, bytes(p, n)),
        exit: code => { throw new Exit(code); },
        call: (what, a, an, b, bn, n) => BigInt(calls[what](raw => raw ? bytes(a, an) : str(a, an), raw => raw ? bytes(b, bn) : str(b, bn), Number(n))),
        take: p => bytes(p, text.length).set(text),
        clock: mono => mono ? BigInt(Math.round(performance.now() * 1e6)) : BigInt(Math.round((performance.timeOrigin + performance.now()) * 1e3)) * 1000n,
        random: () => crypto.getRandomValues(bits)[0],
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
  // Runs a program that ../../compiler/wasm.water translated. `runtime` is the module of alone.c. The promise gives {code, stopped}, and
  // `o.write` gets the output while it runs. Tasks take turns if the browser can put a call aside, else they run one after the other.
  async function runAlone(runtime, code, o) {
    const h = host(o), program = new WebAssembly.Module(code), needs = WebAssembly.Module.imports(program);
    const tasks = needs.some((i) => i.name === "rt_spawn"), turns = tasks && "Suspending" in WebAssembly;
    let rt, live = 1, asleep = 0, waiting = [], stop;
    const end = new Promise((_, no) => { stop = no; });
    end.catch(() => {});
    const stuck = (text) => { rt.flush(); o.write(2, enc.encode(text + "\n")); return new Exit(101); };
    const water = h.imports.water, later = (f) => (turns ? new WebAssembly.Suspending(f) : f);
    water.wake = () => { const all = waiting; waiting = []; for (const go of all) go(); };
    water.park = later(() => {
      if (!tasks) throw stuck("this waits for a channel, and no task is there that could use it");
      if (!turns) throw stuck("two tasks wait for each other in turn here, and this browser cannot switch between them");
      if (waiting.length + 1 === live && !asleep) throw stuck("all tasks wait for each other, so none can go on");
      return new Promise((go) => waiting.push(go));
    });
    water.sleep = later((ns) => {
      const ms = Number(ns) / 1e6;
      if (turns) { asleep++; return new Promise((go) => setTimeout(() => { asleep--; go(); }, ms)); }
      for (const until = performance.now() + ms; performance.now() < until;);
    });
    water.turns = () => +turns;
    water.start = (at) => {
      live++;
      WebAssembly.promising(rt.task)(at).then(() => { live--; }, stop);
    };
    rt = new WebAssembly.Instance(runtime, h.imports).exports;
    h.attach(rt.memory);
    const from = { memory: rt.memory, table: rt.__indirect_function_table, stack: rt.__stack_pointer };
    for (const { name, kind } of needs) if (kind === "function") from[name] = rt[name] ?? (() => { throw stuck(`\`${name}\` is a function of C, and there is none here`); });
    const own = WebAssembly.Module.customSections(program, "water")[0], [memory, functions] = new Uint32Array(own);
    if (memory > rt.memory.buffer.byteLength) rt.memory.grow((memory - rt.memory.buffer.byteLength + 65535) >> 16);
    if (functions > from.table.length) from.table.grow(functions - from.table.length);
    let result;
    try {
      const main = new WebAssembly.Instance(program, { rt: from }).exports.water_main;
      rt.heap(memory);
      const code = await (turns ? Promise.race([WebAssembly.promising(main)(), end]) : main());
      rt.flush();
      result = { code, stopped: "" };
    } catch (e) {
      if (e instanceof Exit) result = { code: e.code, stopped: "" };
      else { try { rt?.flush(); } catch {} result = { code: 134, stopped: String(e.message ?? e) }; }
    }
    return result;
  }
  global.runAlone = runAlone; global.runWater = runWater; global.waterHost = host; global.WaterFiles = Files;
})(globalThis);
