// The network of a program in the page. Nothing here is real: a program that listens gets its requests from the client beside the output,
// and one that asks gets its answers from the table of addresses. Neither ever leaves the page.
class WaterNet {
  // `table` has the reply for each address, as text. `tell` gets what happens.
  constructor(table, tell) {
    this.table = table; this.tell = tell;
    this.ends = new Map(); this.listening = new Map(); this.next = 1; this.changed = () => {}; this.history = []; this.played = 0;
  }
  add(o) { this.ends.set(this.next, o); return this.next++; }
  // Whether something can still come from outside
  open() { return this.listening.size > 0 || !!this.screen; }

  connect(host, port, secure) {
    if (port < 1 || port > 65535) return -22;
    if (host === "canvas" && this.screen) {
      if (!("Suspending" in WebAssembly)) throw new Error("this browser cannot let a program wait for the next picture. Chrome can, and Safari from version 27");
      const c = this.end("canvas:1"); c.screen = this.screen; return this.add(c);
    }
    if (/^(localhost|127\.\d+\.\d+\.\d+|::1)$/.test(host)) {
      const l = this.listening.get(port); if (!l || secure) return -111;
      const [a, b] = this.pair(`127.0.0.1:${port}`, "127.0.0.1:50000");
      l.queue.push(b); this.changed(); return this.add(a);
    }
    const at = port === (secure ? 443 : 80) ? host : `${host}:${port}`;
    if (![...this.table.keys()].some((k) => k.split("/")[0] === at)) { this.tell({ asked: `${at}`, status: 0 }); return -2; }
    const c = this.end(`${host}:${port}`); c.answer = at; c.sent = []; return this.add(c);
  }
  end(peer) { return { kind: "conn", peer, inbox: [], over: false, other: null }; }
  pair(a, b) { const x = this.end(a), y = this.end(b); x.other = y; y.other = x; return [x, y]; }
  listen(host, port) {
    if (port < 0 || port > 65535) return -22;
    while (!port || this.listening.has(port)) { if (port) return -98; port = 49152; while (this.listening.has(port)) port++; }
    const l = { kind: "listener", port, queue: [] };
    this.listening.set(port, l); this.tell({ listens: [...this.listening.keys()] }); return this.add(l);
  }
  accept(id) {
    const l = this.ends.get(id); if (l?.kind !== "listener") return 0;
    const c = l.queue.shift(); if (!c) return -11;
    return this.add(c);
  }
  read(id, max) {
    const c = this.ends.get(id); if (c?.kind !== "conn") return -9;
    const b = c.inbox[0]; if (!b) return c.over ? new Uint8Array(0) : -11;
    if (b.length > max) { c.inbox[0] = b.subarray(max); return b.slice(0, max); }
    c.inbox.shift(); return b;
  }
  write(id, bytes) {
    const c = this.ends.get(id); if (c?.kind !== "conn" || c.finished) return -9;
    if (c.screen) { c.screen.write(bytes, (b) => { c.inbox.push(b); this.changed(); }); return 0; }
    if (c.answer) { c.sent.push(bytes); this.reply(c); return 0; }
    if (c.client) { c.size += bytes.length; if (c.size > 1 << 22) return -28; c.client(bytes, false); return 0; }
    if (c.other.gone) return -9;
    c.other.inbox.push(bytes); this.changed(); return 0;
  }
  finish(id) {
    const c = this.ends.get(id); if (c?.kind !== "conn" || c.finished) return 0;
    c.finished = true;
    if (c.client) c.client(new Uint8Array(0), true);
    if (c.other) { c.other.over = true; this.changed(); }
    return 0;
  }
  close(id) {
    const c = this.ends.get(id); if (!c) return 0;
    if (c.kind === "listener") { this.listening.delete(c.port); this.tell({ listens: [...this.listening.keys()] }); } else { this.finish(id); c.gone = true; }
    this.ends.delete(id); this.changed(); return 0;
  }
  port(id) { const c = this.ends.get(id); return c?.port ?? +(c?.peer.split(":").pop() ?? 0); }
  peer(id) { return this.ends.get(id)?.peer ?? ""; }

  // The client in the page asks: `bytes` is the whole request, and `answer(bytes, over)` gets what comes back.
  visit(port, bytes, answer) {
    this.history.push({ port, bytes, answer });
    if ("Suspending" in WebAssembly) { this.visited(); this.changed(); }
  }
  // Gives the program the next request that it has not seen, if there is one
  visited() {
    const v = this.history[this.played]; if (!v) return false;
    this.played++;
    const l = this.listening.get(v.port), c = this.end("127.0.0.1:50000");
    if (!l) { v.answer(new Uint8Array(0), true); return true; }
    c.inbox.push(v.bytes); c.over = true; c.client = v.answer; c.size = 0; l.queue.push(c); return true;
  }
  // The same requests again, for a program that starts from the beginning
  again() { const n = new WaterNet(this.table, this.tell); n.history = this.history; return n; }

  // Answers for an address in the table when the whole request is there
  reply(c) {
    const bytes = joined(c.sent), text = latin(bytes), head = text.indexOf("\r\n\r\n"); if (head < 0) return;
    const length = +(/\r\ncontent-length: *(\d+)/i.exec(text.slice(0, head))?.[1] ?? 0); if (bytes.length < head + 4 + length) return;
    const [method, target] = text.split(" "), at = c.answer + target, has = this.table.get(at) ?? this.table.get(at.split("?")[0]);
    const r = has === undefined ? { status: 404, headers: ["Content-Type: text/plain"], body: `nothing in the table for ${at}\n` } : WaterNet.parse(has);
    const body = new TextEncoder().encode(r.body);
    c.inbox.push(joined([new TextEncoder().encode(`HTTP/1.1 ${r.status} Reply\r\n${r.headers.map((h) => h + "\r\n").join("")}Content-Length: ${body.length}\r\nConnection: close\r\n\r\n`), method === "HEAD" ? new Uint8Array(0) : body]));
    c.over = true; c.sent = [];
    this.tell({ asked: at.split("?")[0], status: r.status });
  }
  // The text of a reply: a status and a type, more headers, an empty line, and the body. Without the first line it is all body.
  static parse(text) {
    const m = /^(\d{3})(?: +([^\n]*))?\n((?:[\w-]+:[^\n]*\n)*)\n?/.exec(text), body = m ? text.slice(m[0].length) : text;
    const type = m?.[2]?.trim() || (/^\s*[[{]/.test(body) ? "application/json" : /^\s*</.test(body) ? "text/html; charset=utf-8" : "text/plain; charset=utf-8");
    return { status: m ? Math.max(200, +m[1]) : 200, headers: [`Content-Type: ${type}`, ...(m ? m[3].split("\n").filter(Boolean) : [])], body };
  }
}
const joined = (all) => { const r = new Uint8Array(all.reduce((n, b) => n + b.length, 0)); let at = 0; for (const b of all) { r.set(b, at); at += b.length; } return r; };
const latin = (bytes) => { let s = ""; for (let i = 0; i < bytes.length; i += 8192) s += String.fromCharCode(...bytes.subarray(i, i + 8192)); return s; };
