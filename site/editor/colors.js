// Colors for Water code, as `water` in ../code.water gives them: k keywords, s strings, n numbers, c comments, f names of functions and
// macros. Punctuation is p.
const ANYWHERE = new Set("fn let var if else then for in while return match with cap catch inout sink quote is or and not true false break continue comptime as impl private".split(" "));
const AT_THE_START = new Set("struct error enum type const macro import routes test mock orders".split(" ")); // of a line, elsewhere they are names
const EACH = /^[ ]+[A-Za-z_]\w*[ ]+in\b/; // behind `all` and `any`, which are names elsewhere
const RAW = /\b[A-Za-z_]\w*!:[ ]*$/; // the block under it is text with holes
const WORDS = /(?<c>#(?![A-Za-z_]).*)|(?<k>#[A-Za-z]\w*)|(?<open>")|(?<s>'(?:\\.[^'\n]*|[^'\\\n])')|(?<n>\b\d\w*(?:\.\d\w*)?)|(?<f>@\w+|\b[A-Za-z_]\w*!(?=[(:]))|(?<word>[A-Za-z_]\w*)|(?<brace>[{}])/g;
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const span = (kind, s) => (s ? `<i class="${kind}">${esc(s)}</i>` : "");
const between = (s) => esc(s).replace(/(?:&(?:amp|lt);|[^\s\w&])+/g, '<i class="p">$&</i>');

// Text with holes, from `at` to `end`, or to the end of the line or the text. Gives where that is, too
function quoted(text, at, end) {
  const say = (s) => (end ? span("s", s) : esc(s));
  let out = "", start = end ? at - 1 : at;
  while (at < text.length && !(end && (text[at] === end || text[at] === "\n"))) {
    const two = text.slice(at, at + 2);
    if (text[at] === "\\" || two === "{{" || two === "}}") at += 2;
    else if (text[at] === "{") {
      const [inner, after] = water(text, at + 1, true);
      out += say(text.slice(start, at)) + '<i class="p">{</i>' + inner;
      start = at = after;
    } else at++;
  }
  at = Math.min(at + (text[at] === end ? 1 : 0), text.length);
  return [out + say(text.slice(start, at)), at];
}
// To the end, or to the `}` of a hole
function water(text, at = 0, hole = false) {
  const out = [];
  let deep = 0;
  while (at < text.length) {
    WORDS.lastIndex = at;
    const m = WORDS.exec(text);
    // A hole that is not closed ends with its line
    const stop = hole ? text.indexOf("\n", at) : -1;
    if (stop >= 0 && (!m || m.index > stop) && !/\{\s*(?:for|if|match)\b[^\n]*$/.test(text.slice(text.lastIndexOf("\n", at - 1) + 1, stop))) return [out.join("") + between(text.slice(at, stop)), stop];
    if (!m) break;
    out.push(between(text.slice(at, m.index)));
    const g = m.groups, word = m[0];
    at = m.index + word.length;
    if (g.open) {
      const [inner, after] = quoted(text, at, '"');
      out.push(inner);
      at = after;
    } else if (g.brace) {
      deep += word === "{" ? 1 : -1;
      out.push(between(word));
      if (hole && deep < 0) return [out.join(""), at];
    } else if (g.word) {
      const line = text.slice(text.lastIndexOf("\n", m.index - 1) + 1, m.index), rest = text.slice(at, at + 200);
      const member = line.endsWith(".") && !line.endsWith("..");
      const label = /^:[ ]+\S/.test(rest) && word !== "true" && word !== "false";
      const key = !member && !label && (ANYWHERE.has(word) || (AT_THE_START.has(word) && !line.trim() && /^[ ]+[A-Za-z0-9_"$]/.test(rest)) || (/^a(?:ll|ny)$/.test(word) && EACH.test(rest)));
      const name = /\bfn[ ]+$|^[ ]*macro[ ]+$/.test(line) || /^\(|^<[\w[(][^()\s=]*>\(/.test(rest);
      out.push(key ? span("k", word) : name ? span("f", word) : word);
    } else out.push(span(g.c ? "c" : g.k ? "k" : g.s ? "s" : g.n ? "n" : "f", word));
    if (g.f) {
      const from = text.lastIndexOf("\n", at - 1) + 1, to = text.indexOf("\n", at);
      if (to > 0 && RAW.test(text.slice(from, to))) {
        const indent = text.slice(from).match(/^ */)[0].length;
        const block = text.slice(to).match(new RegExp(`^(?:\\n {${indent + 1},}\\S.*|\\n *(?=\\n))+`));
        if (block) {
          out.push(between(text.slice(at, to)) + quoted(block[0], 0, "")[0]);
          at = to + block[0].length;
        }
      }
    }
  }
  out.push(between(text.slice(at)));
  return [out.join(""), text.length];
}
