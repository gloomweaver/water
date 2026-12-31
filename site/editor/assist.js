// What the compiler suggests for the name at the cursor, the parameters of the call around it, and what the thing under the mouse is.
// The answers are those of `water lsp`.
const popup = $("#popup"), options = $("#options"), about = $("#about"), call = $("#call");
let found = null; // {key, items}: what fits at the place where the name starts
let rows = [], chosen = 0, moved = false; // the suggestions
let around = null; // {key, one, mark}: the call around the cursor and what is known about it
let dismissed = -1; // the bracket whose call was closed with Escape
let last = ""; // where the cursor was when something was asked
let place = null; // of what the mouse is on

function cursor() {
  const before = input.value.slice(0, input.selectionStart), line = before.slice(before.lastIndexOf("\n") + 1);
  return { row: before.split("\n").length - 1, line, word: /\w*$/.exec(line)[0] };
}
// The suggestions, and what the mouse is on
function close() {
  rows = [];
  place = null;
  moved = false;
  popup.hidden = true;
  remind();
  waiting.delete("complete");
  input.removeAttribute("aria-activedescendant");
}
function shut() {
  close();
  around = null;
  call.hidden = true;
  remind();
  waiting.delete("sign");
}
// The brackets and the strings that are open at the end of a text, or nothing if it ends in a comment
function inside(text) {
  const open = [];
  for (let i = 0; i < text.length; i++) {
    const c = text[i], top = open.at(-1), string = top?.c === '"';
    if (c === "\n") {
      if (string) open.pop();
    } else if (string && c === "\\") i++;
    else if (c === '"') string ? open.pop() : open.push({ c, i });
    else if (string) {
      if (c === "{" && text[i + 1] === "{") i++;
      else if (c === "{") open.push({ c, i });
    } else if (c === "'") i += /^'(?:\\u\{\w+\}|\\?[^\n])'/u.exec(text.slice(i, i + 14))?.[0].length - 1 || 0;
    else if ("([{".includes(c)) open.push({ c, i, n: 0, from: i + 1 });
    else if (")]}".includes(c)) open.pop();
    else if (c === "," && top) [top.n, top.from] = [top.n + 1, i + 1];
    else if (c === "#" && !/\w/.test(text[i + 1] ?? "")) {
      const end = text.indexOf("\n", i);
      if (end < 0) return null;
      i = end - 1;
    }
  }
  return open;
}
const silent = (line) => inside(line)?.at(-1)?.c === '"' || !inside(line);
// The bracket of the call around the cursor, and a name for the argument that is being written there
function bracket() {
  const before = input.value.slice(0, input.selectionStart), begins = Math.max(0, before.search(/(?:^|\n)(?!\)|->)\S(?:[^\n]|\n(?=[\s)]|->|$))*$/));
  const open = inside(before.slice(begins)) ?? [];
  while (open.length && !"({".includes(open.at(-1).c)) open.pop();
  const b = open.at(-1);
  if (b?.c !== "(" || !/[\w>!]$/.test(before.slice(0, begins + b.i))) return null;
  const label = /^\s*(\w+)\s*:/.exec(before.slice(begins + b.from))?.[1] ?? "";
  return { at: begins + b.i, key: [at, begins + b.i, b.n, label].join(" "), empty: !before.slice(begins + b.from).trim() };
}
// Where a new name is made up, there is nothing to suggest.
const NEW = /(?:\b(?:let|var|fn|struct|cap|type|const|error|enum|macro|for|as)\s+|^\s*test\b.*)\w*$/;
const spotted = () => `${at} ${input.selectionStart} ${input.selectionEnd} ${input.value.length}`;

// After a change of the text. With `all`, for the key that asks: everything that fits, also where nothing is written yet.
function suggest(all = false) {
  if (broken) return;
  last = spotted();
  if (all) dismissed = -1;
  const { row, line, word } = cursor(), start = line.slice(0, line.length - word.length), inner = inside(line);
  if (input.selectionStart !== input.selectionEnd || !inner) return shut();
  const b = bracket();
  sign(b);
  const made = NEW.test(line) && !/:/.test(line.slice(line.search(NEW))) && !/\bcap\s+\w*$/.test(line);
  if (inner.at(-1)?.c === '"' || made) return close();
  // A new argument shows by itself only what is its own: names of parameters, and values if there are few.
  const own = !all && !word && line.at(-1) !== "." && !/^import $|\bcap $/.test(line);
  if (own ? !b || !/[(,:]\s*$/.test(line) : word && !/^[A-Za-z_]/.test(word) && !/\b\d+\.\w*$/.test(line)) return close();
  // The rest of the text stays as it is while a name is typed, so one answer is enough for it.
  const rest = input.value.slice(input.selectionStart), key = JSON.stringify([at, row, start, input.value.slice(0, input.selectionStart - line.length), rest]);
  if (found?.key === key) return offer(word, own);
  if (rows.length) close();
  ask("complete", ["complete", String(row), String(line.length)], (r) => {
    const items = r.stopped ? [] : JSON.parse(r.out) ?? [];
    items.sort((a, b) => (a.sortText < b.sortText ? -1 : 1));
    found = { key, items };
    const now = cursor();
    if (now.row === row && now.line.slice(0, now.line.length - now.word.length) === start && document.activeElement === input) offer(now.word, own && !now.word);
  });
}
function offer(word, own) {
  const low = word.toLowerCase(), rank = (i) => (i.label.startsWith(word) ? 0 : i.label.toLowerCase().startsWith(low) ? 1 : i.label.toLowerCase().includes(low) ? 2 : 3);
  const fits = found.items.filter((i) => !own || i.sortText.startsWith("/")).map((i) => [rank(i), i]).filter(([n]) => n < (word.length > 1 ? 3 : 2));
  rows = fits.sort((a, b) => a[0] - b[0]).slice(0, 60).map(([, i]) => i); // the sort keeps the order of equals
  // A name that is there in full needs no help.
  if (!rows.length || (word && rows[0].label === word && !rows[0].detail)) return close();
  moved = false;
  place = null;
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
  about.replaceChildren(...code(r.detail ?? ""), ...text(r.documentation?.value ?? ""));
  spare();
}
// Above the line stands the same already if it is the argument that is marked there.
function spare() {
  const one = around?.one?.parameters[around.mark];
  about.hidden = !about.childNodes.length || (!!one && around.one.label.slice(...one.label) === rows[chosen].detail);
}
function block(name, html) {
  const e = document.createElement("p");
  e.className = name;
  e.innerHTML = html;
  return e;
}
// A declaration, with the characters from `mark[0]` to `mark[1]` set off
function code(s, mark) {
  if (!s) return [];
  if (!mark) return [block("src", water(s)[0])];
  const [a, b] = mark;
  return [block("src", `${water(s.slice(0, a))[0]}<u>${water(s.slice(a, b))[0]}</u>${water(s.slice(b))[0]}`)];
}
// The first paragraph of an explanation, or one line of an error. What stands between backticks is code.
function text(s, name = "") {
  const first = s.split("\n\n")[0].trim();
  return first ? [block(name, first.split(/(`[^`]+`)/).map((t, i) => (i % 2 ? `<code>${esc(t.slice(1, -1))}</code>` : esc(t))).join(""))] : [];
}
const error = (p) => text(p.note ?? p.text, p.warning ? "wrong w" : "wrong");
// Suggestions go below the line and what tells about a call above it, if the window has room there. `back` is how many characters to the left of the
// cursor they begin, and `spot` another place.
function put(back = 0, spot) {
  const css = getComputedStyle(input), high = parseFloat(css.lineHeight), box = $("#editor").getBoundingClientRect(), code = input.getBoundingClientRect();
  const { row, line } = cursor(), y = code.top - box.top + parseFloat(css.paddingTop) + (spot?.row ?? row) * high;
  const x = code.left - box.left + (spot?.col ?? [...line].length - back) * measure();
  const view = window.visualViewport, top = (view?.offsetTop ?? 0) - box.top, bottom = top + (view?.height ?? innerHeight);
  const left = (e) => (e.style.left = `${Math.max(0, Math.min(x - 8, box.width - e.offsetWidth - 2))}px`);
  let up = y - 2, down = y + high + 2;
  const set = (e, above) => {
    e.hidden = false;
    left(e);
    const high = e.offsetHeight;
    above = above ? up - high >= top : down + high > bottom && up - high >= top;
    e.style.top = `${above ? up - high : down}px`;
    if (above) up -= high + 2;
    else down += high + 2;
  };
  if (call.childNodes.length && around) set(call, true);
  else call.hidden = true;
  if (rows.length) set(popup, false);
  else if (spot) set(popup, true);
  remind();
}
function take(i) {
  const { word } = cursor(), end = input.selectionStart, more = /^\w*/.exec(input.value.slice(end))[0].length, r = rows[i];
  // A name whose colon is there already
  const s = /^\w*\s*:/.test(input.value.slice(end)) ? r.label.split(":")[0] : r.insertText ?? r.label;
  input.focus({ preventScroll: true });
  input.setSelectionRange(end - word.length, end + more);
  close();
  type(s);
}
// Shows the call around the cursor, and with `wrong` also the error that the cursor is on.
function sign(b, wrong) {
  if (b?.at !== dismissed) dismissed = -1;
  if (b && b.at === dismissed) b = null;
  const fill = () => {
    const { one, mark } = around ?? {}, doc = one?.parameters[mark]?.documentation?.value ?? "";
    call.replaceChildren(...(wrong ? error(wrong) : []), ...(one ? [...code(one.label, one.parameters[mark]?.label), ...text(doc || one.documentation?.value || "")] : []));
    if (rows.length) spare();
    put(rows.length ? cursor().word.length : 0);
  };
  if (!b || broken) {
    waiting.delete("sign");
    around = wrong ? {} : null;
    return fill();
  }
  if (around?.key === b.key) return fill();
  // Until the answer is there, the old one stays if it is about the same call.
  if (around?.at !== b.at) {
    around = wrong ? {} : null;
    fill();
  }
  const { row, line } = cursor();
  ask("sign", ["sign", String(row), String(line.length)], (r) => {
    const s = r.stopped ? null : JSON.parse(r.out), one = s?.signatures?.[0];
    if (document.activeElement !== input || bracket()?.key !== b.key) return;
    around = one ? { at: b.at, key: b.key, one, mark: s.activeParameter } : wrong ? {} : null;
    fill();
  });
}
// The cursor has moved without a change of the text.
let rests;
function went() {
  if (last === spotted()) return;
  last = spotted();
  close();
  clearTimeout(rests);
  rests = setTimeout(() => {
    if (last !== spotted() || document.activeElement !== input) return;
    if (input.selectionStart !== input.selectionEnd) return shut();
    const { row, line } = cursor(), col = [...line].length, p = wrong(input.value.split("\n")).get(row + 1);
    if (inside(line)) sign(bracket(), p && p.from <= col && col <= p.to ? p : null);
    else shut();
  }, 120);
}
// Gives whether the key was for the suggestions
function keys(e) {
  if (e.isComposing) return false;
  if ((e.ctrlKey || e.metaKey) && (e.code === "Space" || (e.code === "KeyI" && !e.shiftKey && !e.altKey))) {
    e.preventDefault();
    suggest(true);
    return true;
  }
  if (e.key === "Escape" && !(popup.hidden && call.hidden)) {
    dismissed = bracket()?.at ?? -1;
    shut();
    return true;
  }
  if (!rows.length || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false;
  const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 7, PageUp: -7 }[e.key];
  if (step) {
    e.preventDefault();
    choose(Math.abs(step) > 1 ? Math.max(0, Math.min(rows.length - 1, chosen + step)) : (chosen + step + rows.length) % rows.length);
    put(cursor().word.length);
    return (moved = true);
  }
  // Enter stays a new line where nothing was asked for: right after a dot, and behind a name that is there in full.
  const { word } = cursor(), full = rows[chosen].label === word;
  if ((e.key === "Tab" && !full) || (e.key === "Enter" && !full && (word || moved))) {
    e.preventDefault();
    take(chosen);
    return true;
  }
  if (e.key === "Enter" || e.key === "ArrowLeft" || e.key === "ArrowRight" || e.key === "Home" || e.key === "End") close();
  return false;
}
for (const e of [popup, call]) e.addEventListener("mousedown", (e) => e.preventDefault()); // the cursor stays in the text
input.addEventListener("blur", shut);
input.addEventListener("pointerdown", close);
scroll.addEventListener("scroll", () => (place ? close() : put(rows.length ? cursor().word.length : 0)));

// ---- the mouse

let rest;
input.addEventListener("pointermove", (e) => {
  if (e.pointerType !== "mouse") return;
  clearTimeout(rest);
  const css = getComputedStyle(input), box = input.getBoundingClientRect();
  const row = Math.floor((e.clientY - box.top - parseFloat(css.paddingTop)) / parseFloat(css.lineHeight)), col = Math.floor((e.clientX - box.left) / measure());
  if (place && (place.row !== row || col < place.from || col >= place.to)) {
    close();
  }
  if (place || rows.length || broken || e.buttons) return;
  rest = setTimeout(() => {
    const lines = input.value.split("\n"), line = lines[row], p = wrong(lines).get(row + 1), bad = p && p.from <= col && col < p.to ? p : null;
    const show = (from, to, parts) => {
      if (rows.length || !parts.length) return;
      place = { row, col: from, from, to };
      options.hidden = true;
      about.replaceChildren(...parts);
      about.hidden = false;
      put(0, place);
    };
    if (bad) show(bad.from, bad.to, error(bad));
    const word = line && [...line.matchAll(/[@#]?\w+!?/g)].find((m) => m.index <= col && col < m.index + m[0].length);
    if (!word || !ready || silent(line.slice(0, word.index))) return;
    ask("hover", ["hover", String(row), String(col)], (r) => {
      const said = (r.stopped ? null : JSON.parse(r.out))?.contents?.value;
      if (!said) return;
      const m = /^```water\n([^]*?)\n```\s*([^]*)$/.exec(said), parts = [...(m ? code(m[1]) : []), ...text(m ? m[2] : said)];
      show(word.index, word.index + word[0].length, [...(bad ? error(bad) : []), ...parts]);
    });
  }, 300);
});
input.addEventListener("pointerleave", () => {
  clearTimeout(rest);
  waiting.delete("hover");
  if (place) close();
});
