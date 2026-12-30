// Runs one program, in a worker of its own, so that it can be stopped at any time. It reaches the files that came with the message, the
// clock, random numbers, the network of net.js and the canvas of screen.js, and nothing else.
const MOST = 1 << 20, TIMES = 100000; // bytes of output, and in how many pieces
const ROOM = 1 << 22, FILES = 1000, NAME = 1000; // for its folder. Its memory has a limit in alone.c's module
const FULL = -28;
class Watched extends WaterFiles {
  seen = new Map();
  note(p, what, r) { if (typeof r !== "number" || r >= 0) this.seen.set(p, what === "read" ? this.seen.get(p) ?? what : what); return r; }
  full(p) { return p.length > NAME || this.files.size + this.dirs.size > FILES; }
  get(p) { return this.note(p, "read", super.get(p)); }
  put(p, bytes) {
    const others = [...this.files].reduce((n, [q, b]) => n + (q === p ? 0 : b.length), 0);
    return others + bytes.length > ROOM || this.full(p) ? FULL : this.note(p, "written", super.put(p, bytes));
  }
  begin(f) { return this.open.size > FILES ? FULL : super.begin(f); }
  make(p) { return this.full(p) ? FULL : super.make(p); }
  remove(p) { this.seen.delete(p); return super.remove(p); }
  rename(a, b) {
    const long = [...this.files.keys(), ...this.dirs].some((p) => (p === a || p.startsWith(a + "/")) && p.length - a.length + b.length > NAME);
    if (long) return FULL;
    const r = super.rename(a, b);
    if (r >= 0) this.seen.delete(a);
    return r;
  }
}
let net, now, screen; // its network, its files and its canvas
onmessage = ({ data }) => {
  if (data.program) run(data);
  else if (data.table) net.table = data.table;
  else if (data.screen) screen?.hear(data.screen);
  else {
    let got = [], begun = performance.now(), over = false;
    net.visit(data.port, data.bytes, (bytes, end) => {
      if (over) return;
      got.push(bytes);
      over = end;
      if (end) postMessage({ files: now.files, seen: now.seen });
      if (end) postMessage({ answer: data.id, bytes: joined(got), ms: performance.now() - begun });
    });
    more();
  }
};
// Where tasks take turns, a program that waits for a request goes on when it is there. Elsewhere it has ended, and runs again with one more
// request. Until it is as far as before, the clock and the random numbers repeat, and nothing is printed twice.
let more = () => {};
async function run(data) {
  // The first pieces go to the page at once. After that they are collected, so that a program that prints all the time cannot keep the page
  // from hearing a click on Stop.
  let sent = 0, times = 0, last = 0, held = [], skip = 0, written = 0, files;
  const send = () => {
    if (held.length) postMessage({ held });
    held = [];
    last = performance.now();
  };
  const write = (fd, bytes) => {
    if (skip > 0) return void skip--;
    written++;
    if (!bytes.length || sent > MOST || times > TIMES) return;
    sent += bytes.length;
    times++;
    held.push([fd, bytes.slice()]);
    if (times < 100 || performance.now() - last > 50) send();
    if (sent > MOST) throw new Error("it printed more than 1 MB");
    if (times > TIMES) throw new Error("it printed more than 100,000 times");
  };
  const timer = setInterval(send, 50); // for programs that wait
  const begun = performance.now(), tape = { all: [], at: 0 };
  net = new WaterNet(data.table, (what) => postMessage(what));
  if (data.canvas) net.screen = screen = new WaterScreen(data.canvas);
  let r;
  try {
    const runtime = await WebAssembly.compile(Uint8Array.from(atob(data.runtime), (c) => c.charCodeAt(0)));
    for (;;) {
      now = files = new Watched(data.files);
      const waits = new Promise((go) => (more = go));
      r = await runAlone(runtime, data.program, { files, stdin: data.input, write, net, tape: "Suspending" in WebAssembly ? null : tape });
      if (!r.paused) break;
      send();
      if (net.played === net.history.length) await waits;
      tape.at = 0;
      skip = written;
      net = net.again();
    }
  } catch (e) {
    r = { code: 134, stopped: String(e.message ?? e) };
  }
  clearInterval(timer);
  send();
  postMessage({ done: true, code: r.code, stopped: r.stopped, ms: performance.now() - begun, files: files.files, seen: files.seen });
}
