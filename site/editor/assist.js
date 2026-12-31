// What the compiler suggests for the name at the cursor, the parameters of the call around it, and what the thing under the mouse is.
// The answers are those of `water lsp`.
const popup = $("#popup"), options = $("#options"), about = $("#about");
let found = null; // {key, items}: what fits at the place where the name starts
let rows = [], chosen = 0, moved = false, tip = false; // the suggestions, and whether the popup is about a call
let place = null; // of what the mouse is on

function cursor() {
  const before = input.value.slice(0, input.selectionStart), line = before.slice(before.lastIndexOf("\n") + 1);
  return { row: before.split("\n").length - 1, line, word: /\w*$/.exec(line)[0] };
}
function shut() {
  rows = [];
  place = null;
  tip = moved = false;
  popup.hidden = true;
  waiting.delete("complete");
  waiting.delete("sign");
  input.removeAttribute("aria-activedescendant");
}
// Whether the end of a line is in a comment or in the text of a string
function silent(line) {
  const inside = [];
  for (let i = 0; i < line.length; i++) {
    const c = line[i], string = inside.at(-1) === '"';
    if (string && c === "\\") i++;
    else if (c === '"') string ? inside.pop() : inside.push(c);
    else if (c === "{" && line[i + 1] === "{" && string) i++;
    else if (c === "{") inside.push(c);
    else if (c === "}" && !string) inside.pop();
    else if (c === "#" && !string && !/\w/.test(line[i + 1] ?? "")) return true;
  }
  return inside.at(-1) === '"';
}
// Where a new name is made up, there is nothing to suggest.
const NEW = /(?:\b(?:let|var|fn|struct|cap|type|const|error|enum|macro|for|as)\s+|^\s*test\b.*)\w*$/;

function suggest() {
  if (broken) return;
  const { row, line, word } = cursor(), start = line.slice(0, line.length - word.length), last = line.at(-1);
  if (input.selectionStart !== input.selectionEnd || silent(line) || (NEW.test(line) && !/:/.test(line.slice(line.search(NEW))))) return shut();
  if (last === "(" || (last === "," || (last === " " && line.at(-2) === ",")) || (tip && !word && last !== ".")) {
    if (last === ")") return shut();
    found = null;
    return sign();
  }
  if (!(word ? /^[A-Za-z_]/.test(word) : last === "." || /^import $/.test(line))) return shut();
  // The rest of the text stays as it is while a name is typed, so one answer is enough for it.
  const rest = input.value.slice(input.selectionStart), key = JSON.stringify([at, row, start, input.value.slice(0, input.selectionStart - line.length), rest]);
  if (found?.key === key) return offer(word);
  if (tip || rows.length) shut();
  const col = line.length;
  ask("complete", ["complete", String(row), String(col)], (r) => {
    const items = r.stopped ? [] : JSON.parse(r.out) ?? [];
    items.sort((a, b) => (a.sortText < b.sortText ? -1 : 1));
    found = { key, items };
    const now = cursor();
    if (now.row === row && now.line.slice(0, now.line.length - now.word.length) === start && document.activeElement === input) offer(now.word);
  });
}
function offer(word) {
  const low = word.toLowerCase(), rank = (i) => (i.label.startsWith(word) ? 0 : i.label.toLowerCase().startsWith(low) ? 1 : i.label.toLowerCase().includes(low) ? 2 : 3);
  const fits = found.items.map((i) => [rank(i), i]).filter(([n]) => n < (word.length > 1 ? 3 : 2));
  rows = fits.sort((a, b) => a[0] - b[0]).slice(0, 60).map(([, i]) => i); // the sort keeps the order of equals
  // A name that is there in full needs no help.
  if (!rows.length || (word && rows[0].label === word && !rows[0].detail)) return shut();
  tip = moved = false;
  options.replaceChildren(...rows.map((r, i) => {
    const e = document.createElement("div");
    e.id = `option${i}`;
    e.setAttribute("role", "option");
    e.textContent = r.label;
    e.addEventListener("click", () => take(i));
    return e;
  }));
  options.hidden = false;
  options.scrollTop = 0;
  choose(0);
  put(word.length);
}
function choose(i) {
  options.children[chosen]?.setAttribute("aria-selected", "false");
  chosen = i;
  const e = options.children[i], r = rows[i];
  e.setAttribute("aria-selected", "true");
  input.setAttribute("aria-activedescendant", e.id);
  if (e.offsetTop < options.scrollTop) options.scrollTop = e.offsetTop;
  else if (e.offsetTop + e.offsetHeight > options.scrollTop + options.clientHeight) options.scrollTop = e.offsetTop + e.offsetHeight - options.clientHeight;
  tell(r.detail ?? "", r.documentation?.value ?? "", null);
}
// A declaration, its parameter at `mark` set off, and the first paragraph of what is written about it
function tell(code, text, mark) {
  about.replaceChildren();
  const head = document.createElement("span");
  head.className = "src";
  if (mark) {
    const from = code.indexOf(mark, code.indexOf("("));
    head.innerHTML = water(code.slice(0, from))[0] + `<u>${water(mark)[0]}</u>` + water(code.slice(from + mark.length))[0];
  } else head.innerHTML = water(code)[0];
  if (code) about.append(head);
  const first = text.split("\n\n")[0].trim();
  if (first) about.append(first);
  about.hidden = !about.childNodes.length;
}
// Next to the cursor, `back` characters to the left, or at a place
function put(back, at) {
  popup.hidden = false;
  const css = getComputedStyle(input), high = parseFloat(css.lineHeight), box = $("#editor").getBoundingClientRect(), code = input.getBoundingClientRect();
  const { row, line } = cursor(), y = code.top - box.top + parseFloat(css.paddingTop) + (at?.row ?? row) * high;
  const x = code.left - box.left + (at?.col ?? [...line].length - back) * measure();
  popup.style.left = `${Math.max(0, Math.min(x - 8, box.width - popup.offsetWidth - 2))}px`;
  // Below the line if the window has room there, and what tells about a call always above it
  const above = tip || at || box.top + y + high + popup.offsetHeight > (window.visualViewport?.height ?? innerHeight);
  popup.style.top = `${above && box.top + y - popup.offsetHeight > 0 ? y - popup.offsetHeight - 2 : y + high + 2}px`;
}
function take(i) {
  const { word } = cursor(), end = input.selectionStart, more = /^\w*/.exec(input.value.slice(end))[0].length;
  const label = rows[i].label;
  input.focus({ preventScroll: true });
  input.setSelectionRange(end - word.length, end + more);
  type(label);
  shut();
}
function sign() {
  const { row, line } = cursor();
  ask("sign", ["sign", String(row), String(line.length)], (r) => {
    const s = r.stopped ? null : JSON.parse(r.out), one = s?.signatures?.[0], now = cursor();
    if (!one || now.row !== row || !now.line.startsWith(line) || document.activeElement !== input) return shut();
    rows = [];
    options.hidden = true;
    tip = true;
    tell(one.label, one.documentation?.value ?? "", one.parameters[s.activeParameter]?.label);
    put(0);
  });
}
// Gives whether the key was for the suggestions
function keys(e) {
  if (popup.hidden || e.isComposing) return false;
  if (e.key === "Escape") return shut(), true;
  if (!rows.length || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false;
  const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 7, PageUp: -7 }[e.key];
  if (step) {
    e.preventDefault();
    choose(Math.abs(step) > 1 ? Math.max(0, Math.min(rows.length - 1, chosen + step)) : (chosen + step + rows.length) % rows.length);
    return (moved = true);
  }
  // Enter stays a new line where nothing was asked for: right after a dot, and behind a name that is there in full.
  const { word } = cursor(), full = rows[chosen].label === word;
  if ((e.key === "Tab" && !full) || (e.key === "Enter" && !full && (word || moved))) {
    e.preventDefault();
    take(chosen);
    return true;
  }
  if (e.key === "Enter" || e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") shut();
  return false;
}
popup.addEventListener("mousedown", (e) => e.preventDefault()); // the cursor stays in the text
input.addEventListener("blur", shut);
input.addEventListener("pointerdown", shut);
scroll.addEventListener("scroll", () => (rows.length && !place ? put(cursor().word.length) : tip ? put(0) : shut()));

// ---- the mouse

let rest;
input.addEventListener("pointermove", (e) => {
  if (e.pointerType !== "mouse") return;
  clearTimeout(rest);
  const css = getComputedStyle(input), box = input.getBoundingClientRect();
  const row = Math.floor((e.clientY - box.top - parseFloat(css.paddingTop)) / parseFloat(css.lineHeight)), col = Math.floor((e.clientX - box.left) / measure());
  if (place && (place.row !== row || col < place.from || col >= place.to)) {
    place = null;
    shut();
  }
  if (place || rows.length || tip || broken || e.buttons) return;
  rest = setTimeout(() => {
    const line = input.value.split("\n")[row], word = line && [...line.matchAll(/[@#]?\w+!?/g)].find((m) => m.index <= col && col < m.index + m[0].length);
    if (!word || !ready || silent(line.slice(0, word.index))) return;
    ask("hover", ["hover", String(row), String(col)], (r) => {
      const text = (r.stopped ? null : JSON.parse(r.out))?.contents?.value;
      if (!text || rows.length || tip) return;
      const m = /^```water\n([^]*?)\n```\s*([^]*)$/.exec(text);
      place = { row, col: word.index, from: word.index, to: word.index + word[0].length };
      options.hidden = true;
      tell(m ? m[1] : "", m ? m[2] : text, null);
      put(0, place);
    });
  }, 300);
});
input.addEventListener("pointerleave", () => {
  clearTimeout(rest);
  waiting.delete("hover");
  if (place) shut();
  place = null;
});
