// What the editor needs on top of water.js: it runs programs that ../../compiler/wasm.water translated, and those of macros.
(function (global) {
  const { ERR, Exit, enc } = global.waterParts, host = global.waterHost;
  // Puts a program that ../../compiler/wasm.water translated together with `runtime`, the module of alone.c. Gives the exports of the
  // runtime and the function that starts the program.
  function link(runtime, program, h, stuck) {
    const rt = new WebAssembly.Instance(runtime, h.imports).exports;
    h.attach(rt.memory);
    const from = { memory: rt.memory, table: rt.__indirect_function_table, stack: rt.__stack_pointer };
    for (const { name, kind } of WebAssembly.Module.imports(program)) if (kind === "function") from[name] = rt[name] ?? (() => { throw stuck(`\`${name}\` is a function of C, and there is none here`); });
    const own = WebAssembly.Module.customSections(program, "water")[0], [memory, functions] = new Uint32Array(own);
    if (memory > rt.memory.buffer.byteLength) rt.memory.grow((memory - rt.memory.buffer.byteLength + 65535) >> 16);
    if (functions > from.table.length) from.table.grow(functions - from.table.length);
    return { rt, start() {
      const main = new WebAssembly.Instance(program, { rt: from }).exports.water_main;
      rt.heap(memory);
      return main;
    } };
  }
  // Runs such a program. The promise gives {code, stopped, paused}, and `o.write` gets the output while it runs. Tasks take turns if the
  // browser can put a call aside, else they run one after the other.
  //
  // A program that waits for `o.net` goes on after `o.net.changed()`. Where a call cannot be put aside, it ends with `paused` instead.
  // Whoever started it can then run it again with more to give it.
  async function runAlone(runtime, code, o) {
    const h = host(o), program = new WebAssembly.Module(code), net = o.net;
    const uses = (what) => WebAssembly.Module.imports(program).some((i) => what.test(i.name));
    const tasks = uses(/^rt_spawn$/), turns = uses(/^rt_(spawn|net_accept|net_read)$/) && "Suspending" in WebAssembly;
    let rt, live = 1, asleep = 0, waiting = [], stop;
    const end = new Promise((_, no) => { stop = no; });
    end.catch(() => {});
    const stuck = (text) => { rt.flush(); o.write(2, enc.encode(text + "\n")); return new Exit(101); };
    const water = h.imports.water, later = (f) => (turns ? new WebAssembly.Suspending(f) : f);
    water.wake = () => { const all = waiting; waiting = []; for (const go of all) go(); };
    if (net) net.changed = water.wake;
    water.park = later(() => {
      if (net?.open()) {
        if (turns) return new Promise((go) => waiting.push(go));
        if (net.visited()) return;
        rt.flush();
        throw new Paused();
      }
      if (!tasks) throw stuck("this waits for a channel or a connection, and no task is there that could use it");
      if (!turns) throw stuck("two tasks wait for each other in turn here, and this browser cannot switch between them");
      if (waiting.length + 1 === live && !asleep) throw stuck("all tasks wait for each other, so none can go on");
      return new Promise((go) => waiting.push(go));
    });
    water.sleep = later((ns) => {
      const ms = Number(ns) / 1e6;
      if (turns) { asleep++; return new Promise((go) => setTimeout(() => { asleep--; go(); }, ms)); }
      if (o.tape && o.tape.at < o.tape.all.length) return;
      for (const until = performance.now() + ms; performance.now() < until;);
    });
    water.turns = () => +turns;
    water.start = (at) => {
      live++;
      WebAssembly.promising(rt.task)(at).then(() => { live--; }, stop);
    };
    try {
      const it = link(runtime, program, h, stuck);
      rt = it.rt;
      const main = it.start(), code = await (turns ? Promise.race([WebAssembly.promising(main)(), end]) : main());
      rt.flush();
      return { code, stopped: "" };
    } catch (e) {
      if (e instanceof Paused) return { paused: true };
      if (e instanceof Exit) return { code: e.code, stopped: "" };
      try { rt?.flush(); } catch {}
      return { code: 134, stopped: String(e.message ?? e) };
    }
  }
  class Paused {}

  // The programs of macros, which the compiler starts and talks to. A call into WebAssembly cannot wait for the compiler's next message in
  // every browser, so a program runs again from its start with all messages since the last whole answer. It has nothing but these, so it
  // does the same each time.
  class Programs {
    constructor(runtime, files) { this.runtime = runtime; this.files = files; this.made = new Map(); this.all = new Map(); this.next = 1; }
    start(path) {
      const code = this.files.files.get(path); if (!code) return -ERR.NO_FILE;
      if (!this.made.has(path)) this.made.set(path, new WebAssembly.Module(code));
      this.all.set(this.next, { module: this.made.get(path), told: [], ran: -1, out: new Uint8Array(0), at: 0 });
      return this.next++;
    }
    tell(id, bytes) {
      const p = this.all.get(id); if (!p) return -ERR.BAD_FILE;
      // An answer that starts with 2 or 3 asks for something, and the message belongs to the same call. Any other was the end of one.
      if (p.ran >= 0 && !p.asks) { p.told = []; p.out = new Uint8Array(0); p.at = 0; }
      p.told.push(bytes); p.ran = -1; return 0;
    }
    hear(id, max) {
      const p = this.all.get(id); if (!p) return -ERR.BAD_FILE;
      if (p.ran < 0) { p.out = this.run(p); p.ran = p.told.length; }
      const part = p.out.slice(p.at, p.at + max);
      if (part.length >= 8 && p.told.length) p.asks = new DataView(part.buffer).getUint32(4, true) >= 2;
      p.at += part.length; return part;
    }
    halt(id) { this.all.delete(id); return 0; }
    run(p) {
      const answers = [], size = (a) => a.reduce((n, b) => n + b.length, 0), all = (a) => { const r = new Uint8Array(size(a)); let at = 0; for (const b of a) { r.set(b, at); at += b.length; } return r; };
      const h = host({ stdin: all(p.told), write: (fd, b) => { if (fd === 3) answers.push(b.slice()); } });
      Object.assign(h.imports.water, { wake() {}, park() { throw new Exit(101); }, sleep() {}, turns: () => 0, start() {} });
      try { link(this.runtime, p.module, h, () => new Exit(101)).start()(); } catch (e) { if (!(e instanceof Exit) && !(e instanceof WebAssembly.RuntimeError) && !(e instanceof RangeError)) throw e; }
      return all(answers);
    }
  }
  global.runAlone = runAlone; global.WaterPrograms = Programs;
})(globalThis);
