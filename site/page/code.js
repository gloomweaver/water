// Code on the page: a span for each line, with the colors of `water` in ../editor/colors.js. `mark` gets a highlight in the last line that
// has it if `last` is there, or else in the first, and `note` comes behind it.
const picture = (s) => /^\s*[.#o]{9,}$/.test(s);
function colored(text, { mark, note, last } = {}) {
  let end = 0;
  // Kind, start and end of each piece
  const pieces = [...water(text)[0].matchAll(/<i class="(\w)">([^<]*)<\/i>|[^<]+/g)].map(([all, kind, inner]) => [
    kind,
    end,
    (end += (inner ?? all).replace(/&lt;/g, "<").replace(/&amp;/g, "&").length),
  ]);
  const paint = (from, to) => {
    const some = text.slice(from, to);
    if (picture(some)) return some.replace(/#+|o+/g, (m) => `<i class="${m[0] === "o" ? "px bone" : "px"}">${m}</i>`);
    return pieces
      .filter(([, a, b]) => a < to && b > from)
      .map(([kind, a, b]) => {
        const s = text.slice(Math.max(a, from), Math.min(b, to));
        return kind ? span(kind, s) : esc(s);
      })
      .join("");
  };
  const rows = text.split("\n"),
    at = last ? rows.findLastIndex((l) => l.includes(mark)) : -1;
  let done = false,
    from = 0;
  return rows
    .map((l, r) => {
      const a = from,
        b = a + l.length,
        i = mark && !done && (at < 0 || at === r) ? l.lastIndexOf(mark) : -1;
      from = b + 1;
      if (i < 0) return `<span>${paint(a, b)}</span>`;
      done = true;
      const m = a + i + mark.length;
      return `<span>${paint(a, a + i)}<mark>${paint(a + i, m)}</mark>${paint(m, b)}${note ? `<i class="note">${esc(note)}</i>` : ""}</span>`;
    })
    // The rows of a picture get cells as wide as they are high
    .map((s, r) => (picture(rows[r]) && !picture(rows[r - 1] ?? "") ? '<span class="art">' : "") + s + (picture(rows[r]) && !picture(rows[r + 1] ?? "") ? "</span>" : ""))
    .join("\n");
}
