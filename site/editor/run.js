// ---- running the program

const run = $("#run"), out = $("#out"), files = $("#files"), file = $("#file"), dec = new TextDecoder(), enc = new TextEncoder();
let stage = "", runner, clock; // "", "building" or "running"
function to(s) {
  stage = s;
  run.dataset.on = s ? "stop" : "run";
  clearInterval(clock);
}
// Before a new text or example: what ran for the old one is over
function halt(clear) {
  if (stage === "building") waiting.delete("build");
  if (stage) quiet();
  out.classList.toggle("old", !clear);
  if (clear) out.replaceChildren();
  marked = new Map();
  tidy();
}
function quiet() {
  runner?.terminate();
  runner = null;
  closed();
  to("");
}
function press() {
  if (stage) {
    const ran = stage === "running";
    if (!ran) waiting.delete("build");
    quiet();
    state.innerHTML = ran ? "<b>stopped</b> by you" : "";
    return;
  }
  if (broken) return void (state.textContent = "the compiler did not load, so nothing can run.");
  halt(true);
  to("building");
  waiting.delete("check"); // building checks as well
  waiting.delete("net");
  ask("build", ["build", ...table().keys()], built);
  state.textContent = ready ? "building ..." : "the compiler is loading ...";
}
run.addEventListener("click", press);
document.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.defaultPrevented) press();
});
function built(r) {
  if (stage !== "building") return checked(r);
  if (r.stopped) return empty(DEEP);
  checked(r);
  const none = caps.filter(([, type]) => HERE[kind(type)]?.[2] === false).map(([, type]) => `\`${kind(type)}\``);
  if (!r.program || none.length) {
    quiet();
    if (none.length && r.program) state.innerHTML = `<b>not run:</b> \`main\` asks for ${none.join(" and ")}, and a page has nothing to give for that`;
    else state.innerHTML += ", so there is nothing to run";
    return;
  }
  to("running");
  const mine = (runner = made("runner")), begun = performance.now();
  state.innerHTML = `built in ${r.ms} ms, <b>running</b>`;
  clock = setInterval(() => (state.innerHTML = `<b>running</b> for ${((performance.now() - begun) / 1000).toFixed(0)} s`), 1000);
  mine.onmessage = ({ data }) => {
    if (mine !== runner) return;
    if (data.done) return ended(data);
    if (data.held) return print(data.held);
    if (data.files) return left(data);
    happened(data);
  };
  mine.onerror = (e) => mine === runner && ended({ code: 134, stopped: e.message, ms: 0 });
  const canvas = has("Canvas") ? stretched() : null;
  mine.postMessage({ runtime: RUNTIME, program: r.program, files: Object.fromEntries(folder), input: input_text, table: table(), canvas }, canvas ? [canvas.canvas] : []);
}
function print(pieces) {
  const down = said.scrollTop + said.clientHeight > said.scrollHeight - 8;
  for (let i = 0; i < pieces.length; ) {
    const fd = pieces[i][0];
    let text = "";
    for (; i < pieces.length && pieces[i][0] === fd; i++) text += dec.decode(pieces[i][1]);
    const last = out.lastChild;
    if (last && (fd === 2) === (last.nodeName === "B")) last.append(text);
    else out.append(Object.assign(document.createElement(fd === 2 ? "b" : "span"), { textContent: text }));
  }
  if (down) said.scrollTop = said.scrollHeight;
}
// The files as the program left them
function left(r) {
  folder = new Map([...r.files].map(([p, b]) => [p.slice(1), b]));
  marked = new Map([...r.seen].map(([p, what]) => [p.slice(1), what]));
  tidy();
}
const PANIC = /^main\.water:(\d+):(\d+): panic: (.*)$/m;
function ended(r) {
  quiet();
  const time = r.ms < 10 ? r.ms.toFixed(1) : Math.round(r.ms), last = out.lastChild;
  if (r.files) left(r);
  const m = last?.nodeName === "B" && PANIC.exec(last.textContent);
  if (m) {
    // Shown at its line, like what the compiler finds
    const text = input.value.split("\n")[m[1] - 1] ?? "";
    show([...problems, { line: +m[1], col: +m[2], code: "", head: `main.water:${m[1]}:${m[2]}: panic: `, text: m[3], rest: [text, " ".repeat(m[2] - 1) + "^"] }]);
    last.textContent = last.textContent.replace(m[0] + "\n", "").replace(m[0], "");
  }
  if (/call stack|recursion/i.test(r.stopped)) r.stopped = "it called itself too often, and the stack is full";
  state.innerHTML = m ? `<b>it stopped at line ${m[1]}</b> after ${time} ms` : r.stopped ? `<b>it was stopped:</b> ${esc(r.stopped)}` : r.code ? `<b>it ended with code ${r.code}</b> after ${time} ms` : `<b>done</b> in ${time} ms`;
}

// ---- what `main` may reach

// Each capability: what it stands for here, the same in short, and whether there is something
const HERE = {
  Stdio: ["prints here, reads the input below", "prints here", true],
  Fs: ["the folder below, nothing of your disk", "the folder below", true],
  Clock: ["the clock of your machine", "your machine", true],
  Rand: ["random numbers from your browser", "your browser", true],
  Env: ["empty: no arguments, no variables", "empty", true],
  Net: ["the made-up network below, nothing real", "made up, below", true],
  Canvas: ["the canvas below, its pointer and its keys", "the canvas below", true],
  Proc: ["a page cannot start programs", "none in a page", false],
  Eval: ["needs a compiler of its own", "none in a page", false],
  Ffi: ["there is no C here", "none in a page", false],
};
const ALWAYS = ["Stdio", "Fs", "Clock", "Rand", "Env", "Net", "Proc"];
let caps = [];
const kind = (type) => /^cap (\w+)/.exec(type)[1];
let known = []; // for each tab, what the compiler said last about `main`
const has = (what) => caps.some(([, type]) => kind(type) === what);
const first_view = () => (has("Canvas") ? "#canvas" : has("Net") ? "#network" : "#folder");
function reach(r, turned) {
  if (!r.caps) return; // the text has errors and does not say it
  const had = first_view(), heard = listens;
  ({ caps, listens } = known[at] = r);
  refused = new Set(r.refused);
  $("#caps dl").innerHTML = [...new Set([...ALWAYS, ...caps.map(([, type]) => kind(type)).filter((k) => HERE[k])])].map((k) => {
    const mine = caps.filter(([, type]) => kind(type) === k);
    const types = [...new Set(mine.map(([, type]) => type.slice(4)))];
    const [long, short, there] = mine.length ? HERE[k] : ["not asked for", "", true];
    return `<div class="${mine.length ? (there ? "on" : "no") : ""}"><dt title="${esc(types.join(", ")).replace(/"/g, "&quot;")}">${k}</dt><dd>${long}</dd><dd class="short">${short}</dd></div>`;
  }).join("");
  for (const [name, what] of [["Fs", "#folder"], ["Net", "#network"]]) {
    const all = caps.filter(([, type]) => kind(type) === name).map(([, type]) => type.slice(5 + name.length - 1));
    limits[what] = !all.length ? "main did not ask for it" : all.map((l) => (l ? water(l.slice(1))[0] : "without a limit")).join(", ");
  }
  $("#to-canvas").hidden = !has("Canvas");
  view(turned || had !== first_view() ? first_view() : "#" + $("#around").dataset.view);
  if (turned || listens !== heard) picked = listens ? CLIENT : replies[0];
  names();
}

// ---- the files

const FOLDER = { "notes/today.md": "still waters run deep\n", "notes/pond.md": "# pond\n\n3 frogs, 1 heron\n", "keys/ssh.txt": "this one is a secret\n" };
const LONG = 100000; // bytes of a file that are shown
const INPUT = "input"; // stands for what `io.read_line` gets
let folder, marked = new Map(), shown = "notes/today.md", input_text = "one\ntwo\n";
function fresh() {
  folder = new Map(Object.entries(FOLDER).map(([p, t]) => [p, enc.encode(t)]));
  marked = new Map();
  input_text = "one\ntwo\n";
  shown = "notes/today.md";
  tidy();
  forget();
}
function tidy() {
  if (shown !== INPUT && !folder.has(shown)) shown = INPUT;
  const all = [...folder.keys()].sort((a, b) => (a < b ? -1 : 1));
  files.replaceChildren(...[...all, INPUT].map((p) => {
    const e = document.createElement("button");
    if (p === INPUT) e.className = "in";
    e.setAttribute("aria-pressed", p === shown);
    e.append(p === INPUT ? "standard input" : p);
    if (marked.has(p)) e.append(Object.assign(document.createElement("i"), { textContent: marked.get(p) }));
    e.addEventListener("click", () => {
      shown = p;
      tidy();
    });
    return e;
  }));
  const bytes = shown === INPUT ? null : folder.get(shown);
  file.value = bytes ? dec.decode(bytes.subarray(0, LONG)) : input_text;
  file.readOnly = !!bytes && (bytes.length > LONG || bytes.some((b) => b < 9));
}
file.addEventListener("input", () => {
  if (shown === INPUT) input_text = file.value;
  else folder.set(shown, enc.encode(file.value));
});
