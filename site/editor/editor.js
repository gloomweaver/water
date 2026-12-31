const $ = (q) => document.querySelector(q);
const input = $("#input"), scroll = $("#scroll"), state = $("#state"), list = $("#list"), said = $("#said"), tabs = [...document.querySelectorAll("[role=tab]")];
const LIMIT = 10000; // ms that the compiler gets for one text
let at = 0, mine = EXAMPLES.map((e) => e.code); // what stands in each tab

// ---- the text

let problems = [];
let typing = false, pause; // new messages wait next to the code until the keys rest
let known_notes = new Set(); // those that stand there
function draw() {
  $("#text").innerHTML = water(input.value)[0] + "\n";
  marks();
}
// How much of the line belongs to the thing at a place, as in compiler/lsp.water
function length(line, from) {
  if (line[from] !== '"') return Math.max(line.slice(from).findIndex((c) => !/[A-Za-z0-9_]/.test(c)), line.slice(from).every((c) => /\w/.test(c)) ? line.length - from : 0, 1);
  const end = line.indexOf('"', from + 1);
  return (end < 0 ? line.length : end + 1) - from;
}
// The error or warning that a line shows, and the characters it is about
function wrong(lines) {
  const bad = new Map();
  for (const p of problems) if (!bad.has(p.line) || (bad.get(p.line).warning && !p.warning)) bad.set(p.line, p);
  for (const [n, p] of bad) {
    const line = [...(lines[n - 1] ?? "")], from = Math.min(p.col - 1, line.length); // columns count characters
    bad.set(n, { ...p, from, to: from + length(line, from) });
  }
  return bad;
}
function marks() {
  const lines = input.value.split("\n"), bad = wrong(lines), notes = new Set();
  $("#marks").innerHTML = lines.map((text, i) => {
    const p = bad.get(i + 1), kind = p?.warning ? ' class="w"' : "", said = p && (p.note ?? p.text);
    if (!p) return esc(text);
    const line = [...text], part = (a, b) => esc(line.slice(a, b).join("")), shown = !typing || known_notes.has(said);
    if (shown) notes.add(said);
    return `${part(0, p.from)}<u${kind}>${part(p.from, p.to) || " "}</u>${part(p.to)}` + (shown ? `<i${kind}>${esc(said)}</i>` : "");
  }).join("\n") + "\n";
  known_notes = notes;
  $("#rows").innerHTML = lines.map((_, i) => (bad.has(i + 1) && !bad.get(i + 1).warning ? `<b>${i + 1}</b>` : i + 1)).join("\n") + "\n";
  remind(bad);
}
// Behind a long line the message cannot be seen. Then the first such error has it below the place, if nothing else is there.
function remind(bad = wrong(input.value.split("\n"))) {
  const note = $("#note"), lines = input.value.split("\n"), room = (scroll.clientWidth - $("#rows").offsetWidth) / measure();
  const p = [...bad.values()].find((p) => !p.warning && [...lines[p.line - 1] ?? ""].length + 12 > room), said = p && (p.note ?? p.text);
  const row = input.value.slice(0, input.selectionStart).split("\n").length;
  note.hidden = !p || typing || !$("#popup").hidden || !$("#call").hidden || (row === p.line + 1 && document.activeElement === input);
  if (note.hidden) return;
  const high = parseFloat(getComputedStyle(input).lineHeight), pad = parseFloat(getComputedStyle(input).paddingTop);
  note.replaceChildren(...error(p));
  note.style.top = `${pad + p.line * high + 4}px`;
  note.style.maxWidth = `${(room - 1) * measure()}px`;
  note.style.left = `${Math.max(0, Math.min(p.from * measure(), scroll.scrollLeft + (room - 1) * measure() - note.offsetWidth))}px`;
}

// ---- what the compiler says

const START = /^main\.water:(\d+):(\d+): (error|warning)\[(\w+)\]: /;
function read(out) {
  const found = [];
  for (const line of out.replace(/\n$/, "").split("\n")) {
    const m = START.exec(line);
    if (m) found.push({ line: +m[1], col: +m[2], warning: m[3] === "warning", code: m[4], head: m[0], text: line.slice(m[0].length), rest: [] });
    else if (found.length) found.at(-1).rest.push(line);
  }
  return found;
}
// What a page cannot check: `#import` needs a C compiler, and there is no other file. Errors about names and types may only
// follow from that, so they are left out. Those about how the text is written stay.
function split(found) {
  const outside = found.filter((p) => /there is no C in a page$/.test(p.text) || /^cannot read module `/.test(p.text));
  if (!outside.length) return { shown: found, notes: [] };
  const notes = outside.map((p) => {
    const module = /^cannot read module `([^`]+)`/.exec(p.text);
    const what = module ? `\`${module[1]}\` is another file, and there is only this one here`
      : "this needs a C compiler, and a page has none";
    return { ...p, warning: true, note: what };
  });
  return { shown: found.filter((p) => /^[RG]/.test(p.code)), notes };
}
function show(found) {
  const { shown, notes } = split(found);
  problems = [...shown, ...notes];
  marks();
  list.replaceChildren(...problems.map((p) => {
    const e = document.createElement("button");
    if (p.warning) e.className = "w";
    const head = document.createElement("b");
    head.textContent = p.note ? `line ${p.line}: ` : p.head;
    e.append(head, p.note ?? p.text);
    for (const line of p.note ? [] : p.rest) {
      const s = document.createElement("span");
      s.textContent = line || " ";
      e.append(s);
    }
    e.addEventListener("click", () => go(p));
    return e;
  }));
  said.scrollTop = 0;
  return { errors: shown.filter((p) => !p.warning).length, warnings: shown.filter((p) => p.warning).length, notes: notes.length };
}
function go(p) {
  if (!p.line) return;
  const lines = input.value.split("\n");
  const pos = lines.slice(0, p.line - 1).reduce((n, l) => n + l.length + 1, 0) + [...(lines[p.line - 1] ?? "")].slice(0, p.col - 1).join("").length;
  input.focus({ preventScroll: true });
  input.setSelectionRange(pos, pos);
  see();
}
// Scrolls to the cursor. Only some browsers do that for a field inside of something that scrolls.
function see() {
  const before = input.value.slice(0, input.selectionEnd), row = before.split("\n").length - 1, col = [...before.slice(before.lastIndexOf("\n") + 1)].length;
  const css = getComputedStyle(input), high = parseFloat(css.lineHeight), top = parseFloat(css.paddingTop) + row * high;
  const  wide = measure(), left = col * wide, room = scroll.clientWidth - $("#rows").offsetWidth;
  if (top < scroll.scrollTop + high) scroll.scrollTop = top - high;
  else if (top + 2 * high > scroll.scrollTop + scroll.clientHeight) scroll.scrollTop = top + 2 * high - scroll.clientHeight;
  if (left < scroll.scrollLeft + 2 * wide) scroll.scrollLeft = left - 4 * wide;
  else if (left + 3 * wide > scroll.scrollLeft + room) scroll.scrollLeft = left + 3 * wide - room;
}
let wide = 0, size = "";
function measure() {
  const now = getComputedStyle(input).fontSize;
  if (now !== size || !wide) {
    const s = document.createElement("span");
    s.textContent = "0".repeat(100);
    $("#text").append(s);
    wide = s.getBoundingClientRect().width / 100;
    s.remove();
    size = now;
  }
  return wide;
}
const count = (n, what) => `<b>${n}</b> ${what}${n === 1 ? "" : "s"}`;
function say(n, how) {
  const all = [n.errors && count(n.errors, "error"), n.warnings && count(n.warnings, "warning")].filter(Boolean).join(", ");
  if (n.notes) state.innerHTML = `${all ? all + ". " : ""}not checked further, because of:`;
  else state.innerHTML = `${all || "<b>no errors</b>"}${how}`;
}

// ---- the compiler

const ORDER = ["build", "complete", "sign", "check", "net", "hover"]; // what goes first when several wait
const waiting = new Map(); // the newest question of each kind
let worker, ready = false, broken = false, busy = null, timer;
const made = (name) => new Worker(URL.createObjectURL(new Blob([$("#host").textContent, $(`#${name}`).textContent], { type: "text/javascript" })));
function start() {
  if (worker || broken) return;
  worker = made("compiler");
  worker.onmessage = ({ data }) => {
    if (data.failed) return fail(data.failed);
    if (data.ready) ready = true;
    else {
      clearTimeout(timer);
      const { kind, then } = busy;
      data.ms = Math.max(1, Math.round(performance.now() - busy.begun));
      busy = null;
      if (!waiting.has(kind)) then(data); // otherwise the text has changed since
    }
    send();
  };
  worker.onerror = (e) => fail(e.message);
  worker.postMessage({ from: new URL(COMPILER, location.href).href, runtime: RUNTIME });
}
function ask(kind, args, then) {
  waiting.set(kind, { kind, args, then, text: input.value });
  start();
  send();
}
function send() {
  const kind = ready && !busy && ORDER.find((k) => waiting.has(k));
  if (!kind) return;
  busy = waiting.get(kind);
  waiting.delete(kind);
  busy.begun = performance.now();
  worker.postMessage({ args: busy.args, text: busy.text });
  timer = setTimeout(() => {
    worker.terminate();
    worker = busy = null;
    ready = false;
    waiting.clear();
    empty("the compiler took too long for this text. it starts again with your next change.");
  }, LIMIT);
}
function empty(why) {
  problems = [];
  marks();
  list.replaceChildren();
  state.textContent = why;
  if (stage === "building") quiet();
}
function fail(why) {
  console.warn("The compiler did not load:", why);
  worker?.terminate();
  worker = null;
  broken = true;
  unchecked();
}
function unchecked() {
  const same = input.value === EXAMPLES[at].code;
  say(show(same ? read(EXAMPLES[at].said) : []), "");
  if (!same) state.textContent = "the compiler did not load, so this is not checked.";
  else state.innerHTML += ", recorded. the compiler did not load";
}
const DEEP = "the compiler gave up on this text, perhaps because it goes too deep.";
function checked(r) {
  if (r.stopped) return empty(DEEP);
  const now = JSON.parse(r.out);
  reach(now);
  say(show(read(now.said)), `, checked in ${r.ms} ms`);
}
function check() {
  if (broken) return unchecked();
  waiting.delete("net"); // this one answers it as well
  ask("check", ["check", ...table().keys()], checked);
  if (!ready) state.textContent = "the compiler is loading ...";
}

// ---- tabs and keys

function open(i) {
  at = i;
  tabs.forEach((t, k) => {
    t.setAttribute("aria-selected", k === i);
    t.tabIndex = k === i ? 0 : -1;
  });
  $("#hint").textContent = EXAMPLES[i].hint;
  input.value = mine[i];
  input.setSelectionRange(0, 0);
  scroll.scrollTo(0, 0);
  shut();
  typing = false;
  halt(true);
  draw();
  // Until the compiler is there: what it said about this text when the page was made
  reach(known[i] ?? EXAMPLES[i], true);
  if (worker || broken) check();
  else say(show(read(EXAMPLES[i].said)), "");
}
tabs.forEach((t, i) => {
  t.addEventListener("click", () => open(i));
  t.addEventListener("keydown", (e) => {
    const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const k = (to + tabs.length) % tabs.length;
    tabs[k].focus();
    open(k);
  });
});
$("#again").addEventListener("click", () => {
  mine[at] = EXAMPLES[at].code;
  known[at] = undefined;
  fresh();
  open(at);
});
const changed = () => {
  halt();
  mine[at] = input.value;
  typing = true;
  clearTimeout(pause);
  pause = setTimeout(() => {
    typing = false;
    marks();
  }, 900);
  // The old marks would stand at wrong places in lines that moved
  problems = problems.filter((p) => input.value.split("\n")[p.line - 1] !== undefined);
  draw();
  see();
  suggest();
  check();
};
input.addEventListener("input", changed);
let leave = false; // whether Tab goes on to the next thing, as it does everywhere else
input.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    shut();
    return press();
  }
  if (keys(e)) return;
  if (e.key === "Escape") return void (leave = true);
  if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
  const [a, b, v] = [input.selectionStart, input.selectionEnd, input.value], line = v.slice(v.lastIndexOf("\n", a - 1) + 1, a);
  if (e.key === "Tab" && !leave) {
    e.preventDefault();
    if (e.shiftKey) {
      const from = a - line.length, n = Math.min(2, v.slice(from).match(/^ */)[0].length);
      if (!n) return;
      input.setSelectionRange(from, from + n);
      type("");
      input.setSelectionRange(Math.max(from, a - n), Math.max(from, b - n));
    } else type("  ".slice(line.length % 2));
  } else if (e.key === "Enter") {
    e.preventDefault();
    type("\n" + line.match(/^ */)[0] + (/:\s*$/.test(line) ? "  " : ""));
  }
  if (e.key !== "Shift") leave = false;
});
// As if it had been typed, so that undo knows about it
function type(s) {
  if (document.execCommand(s ? "insertText" : "delete", false, s)) return;
  input.setRangeText(s, input.selectionStart, input.selectionEnd, "end");
  changed();
}
document.addEventListener("selectionchange", () => {
  if (document.activeElement !== input) return;
  see();
  went();
});
input.addEventListener("blur", () => (leave = false));
// Whoever reaches for the code gets the compiler
for (const what of ["pointerenter", "touchstart", "focusin"]) $("#editor").addEventListener(what, start, { once: true, passive: true });
