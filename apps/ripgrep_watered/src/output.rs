// What is printed for the lines that were found. One `Output` belongs to one task, and holds the text for some files. `src/output.water`
use crate::args;
use crate::plan::Plan;
use crate::regex::{self, Work};
use crate::rt::*;
use crate::wstd::bytes;

#[derive(Clone, Default)]
pub struct Stats {
    pub matches: Int,
    pub lines: Int,
    pub found: Int, // files with a match
    pub files: Int,
    pub printed: Int,
    pub searched: Int,
    pub time: Int, // in nanoseconds
}
impl Stats {
    pub fn add(&mut self, o: &Stats) {
        self.matches += o.matches;
        self.lines += o.lines;
        self.found += o.found;
        self.files += o.files;
        self.printed += o.printed;
        self.searched += o.searched;
        self.time += o.time;
    }
}

pub struct Output {
    pub alone: bool, // whether files come one after the other
    pub leads: bool, // whether something has to stand between this text and an earlier one
    pub text: Str,
    pub start: Int,  // where the text for this file starts
    pub fresh: bool, // nothing was printed for this file
    pub gone: Int,   // how much of its text was printed already
    pub path: Str,
    pub url: Str,   // the path in links, or nothing if there are none
    pub marks: Int, // how many bytes of the text are only for colors and links
    pub count: Int,
    pub zero: Int,    // where a zero was found that makes this a binary file
    pub begun: bool,  // JSON
    pub stats: Stats, // of this file
    // The matches in the current line, each with where it starts and ends
    pub found: Vec<Int>,
    // With `--replace`: the line afterwards, and what was put in
    new: Str,
    pub put: Vec<Int>,
}

impl Output {
    pub fn new(alone: bool) -> Output {
        Output {
            alone,
            leads: false,
            text: vec![],
            start: 0,
            fresh: true,
            gone: 0,
            path: vec![],
            url: vec![],
            marks: 0,
            count: 0,
            zero: -1,
            begun: false,
            stats: Stats::default(),
            found: vec![],
            new: vec![],
            put: vec![],
        }
    }
    pub fn begin(&mut self, path: Str, url: Str) {
        self.start = self.text.n();
        self.fresh = true;
        self.gone = 0;
        self.path = path;
        self.url = url;
        self.count = 0;
        self.marks = 0;
        self.zero = -1;
        self.begun = false;
        self.stats = Stats::default();
    }

    // Adds what was found in a later part of the same file.
    pub fn join(&mut self, p: &Plan, o: &Output) {
        if !o.text.is_empty() {
            if p.mode == args::JSON {
                self.json_begin();
            } else {
                self.first(p);
            }
        }
        add!(self.text, o.text);
        self.marks += o.marks;
        self.count += o.count;
        self.zero = o.zero;
        self.stats.add(&o.stats);
    }

    // ---- matches

    // Finds the matches that start between `from` and `to`. They are remembered from `from` on.
    pub fn find(&mut self, p: &Plan, w: &mut Work, text: &[u8], from: Int, to: Int) {
        self.found.clear(); // which keeps the memory for the next line
        self.new = vec![];
        self.put.clear();
        if !p.spans {
            return;
        }
        let end = if p.multi {
            min(text.n(), to + 128)
        } else {
            trimmed(p, text, from, to)
        };
        let with_groups = p.a.replace.is_some();
        let mut at = from;
        let mut last = -1; // where the last match ended
        let mut copied = from;
        while at <= end {
            let g = if with_groups {
                p.re.groups(w, text.cut(0, end), at)
            } else {
                vec![]
            };
            let Some(m) = (if with_groups {
                regex::span_of(&g)
            } else {
                p.re.span(w, text.cut(0, end), at)
            }) else {
                break;
            };
            if m.from >= to && !(m.from == from && from == to) {
                break;
            }
            at = if m.from == m.to { m.to + 1 } else { m.to };
            if m.from == m.to && m.to == last {
                continue;
            }
            last = m.to;
            self.found.push(m.from - from);
            self.found.push(m.to - from);
            if with_groups {
                add!(self.new, text.cut(copied, m.from));
                let a = self.new.n();
                self.replace(p, text, &g);
                self.put.push(a);
                self.put.push(self.new.n());
                copied = m.to;
            }
        }
        if with_groups && !self.found.is_empty() {
            let rest = if copied > to { end } else { min(end, to) };
            if rest > copied {
                add!(self.new, text.cut(copied, rest));
            }
            if !p.multi {
                add!(self.new, text.cut(end, to));
            }
        }
    }

    // `$1`, `${name}` and `$$` in the replacement
    fn replace(&mut self, p: &Plan, text: &[u8], g: &[Int]) {
        let r: &[u8] = p.a.replace.as_deref().unwrap_or(b"");
        let mut i = 0;
        while i < r.n() {
            let c = r[u(i)];
            if c != b'$' || i + 1 >= r.n() {
                add!(self.new, r.cut(i, i + 1));
                i += 1;
                continue;
            }
            if r[u(i + 1)] == b'$' {
                add!(self.new, "$");
                i += 2;
                continue;
            }
            let mut a = i + 1;
            let mut b = a;
            let next;
            if r[u(a)] == b'{' {
                a += 1;
                let close = r.rest(a).find(b"}");
                b = if let Some(close) = close {
                    a + close
                } else {
                    a
                };
                next = b + 1;
            } else {
                while b < r.n() && is_name(r[u(b)]) {
                    b += 1;
                }
                next = b;
            }
            if b == a {
                add!(self.new, "$");
                i += 1;
                continue;
            }
            let n = group_number(&p.re.names, r.cut(a, b));
            if n >= 0 && n * 2 + 1 < g.n() && g[u(n * 2)] >= 0 {
                add!(self.new, text.cut(g[u(n * 2)], g[u(n * 2 + 1)]));
            }
            i = next;
        }
    }

    // ---- lines

    // What comes before the first line of a file
    fn first(&mut self, p: &Plan) {
        if !self.fresh {
            return;
        }
        self.fresh = false;
        self.apart(p);
        if p.heading && p.names {
            self.link(1, 1);
            self.name(p);
            self.unlink();
            add!(self.text, if p.a.null { "\0" } else { p.eol });
        }
    }

    // What stands between two files. In front of the first one in `text`, only `flush` knows if there is another one before it.
    fn apart(&mut self, p: &Plan) {
        if self.start == 0 {
            self.leads = true;
        } else if let Some(between) = &p.between {
            add!(self.text, between);
            add!(self.text, p.eol);
            if !self.alone {
                self.marks += self.text.n() - self.start;
            }
        }
    }

    // `line` is a whole line, or several if matches can be that long. `offset` is where it starts and `n` its number.
    pub fn show(&mut self, p: &Plan, line: &[u8], offset: Int, n: Int, context: bool) {
        self.first(p);
        if p.simple {
            let sep = if context {
                &p.a.field_context
            } else {
                &p.a.field_match
            };
            if !p.names || p.heading {
                if p.numbers {
                    add!(self.text, n, sep, line);
                } else {
                    add!(self.text, line);
                }
            } else if p.numbers {
                add!(self.text, self.path, sep, n, sep, line);
            } else {
                add!(self.text, self.path, sep, line);
            }
            if line.is_empty() || line[line.len() - 1] != p.term {
                add!(self.text, p.eol);
            }
            return;
        }
        if self.found.is_empty() {
            if p.multi && !context {
                return self.several(p, line, offset, n);
            }
            self.before(p, offset, n, -1, context);
            return self.plain(p, line, &[], context);
        }
        // Without a replacement these are the line and its matches again. As in Water, they are copies, because `self` changes meanwhile.
        let new = !self.put.is_empty();
        let copy = if new { self.new.clone() } else { vec![] };
        let text = if new { &copy } else { line };
        let ms = if new {
            self.put.clone()
        } else {
            self.found.clone()
        };
        if p.multi && !context {
            return self.several_found(p, text, &ms, offset, n);
        }
        if p.a.only_matching {
            // What stands before the first match of a line also stands before the others, unless it says where they are.
            let same = !(p.color || p.column || p.a.byte_offset || !self.url.is_empty());
            let mut head = vec![];
            for k in 0..ms.n() / 2 {
                let (a, b) = (ms[u(k * 2)], ms[u(k * 2 + 1)]);
                if k > 0 && same {
                    add!(self.text, head);
                } else {
                    let from = self.text.len();
                    self.before(p, offset + a, n, a + 1, context);
                    if same {
                        head = self.text[from..].to_vec();
                    }
                }
                self.marked(p, text.cut(a, b), &[0, b - a], context);
            }
        } else if p.a.vimgrep {
            for k in 0..ms.n() / 2 {
                let (a, b) = (ms[u(k * 2)], ms[u(k * 2 + 1)]);
                self.before(p, offset + a, n, a + 1, context);
                self.marked(p, text, &[a, b], context);
            }
        } else {
            self.before(p, offset, n, ms[0] + 1, context);
            self.marked(p, text, &ms, context);
        }
    }

    // The path, the number of the line, the column and the offset
    fn before(&mut self, p: &Plan, offset: Int, n: Int, column: Int, context: bool) {
        let linked = !self.url.is_empty()
            && (p.link_line || !p.heading)
            && (p.names && !p.heading || p.numbers || p.column || p.a.byte_offset);
        if linked {
            self.link(n, column);
        }
        let mut sep = 0; // 1: a separator is due, 2: a zero
        if p.names && !p.heading {
            self.name(p);
            sep = if p.a.null { 2 } else { 1 };
        }
        if p.numbers {
            self.due(p, sep, context);
            self.field(p.color, &p.line_color, n);
            sep = 1;
        }
        if p.column && column >= 0 {
            self.due(p, sep, context);
            self.field(p.color, &p.column_color, column);
            sep = 1;
        }
        if p.a.byte_offset {
            self.due(p, sep, context);
            self.field(p.color, &p.column_color, offset);
            sep = 1;
        }
        if linked {
            self.unlink();
        }
        self.due(p, sep, context);
    }
    fn due(&mut self, p: &Plan, sep: Int, context: bool) {
        if sep == 1 {
            add!(
                self.text,
                if context {
                    &p.a.field_context
                } else {
                    &p.a.field_match
                }
            );
        } else if sep == 2 {
            add!(self.text, "\0");
        }
    }
    fn field(&mut self, color: bool, code: &[u8], n: Int) {
        if color {
            self.painted_text(code, &str(n));
        } else {
            add!(self.text, str(n));
        }
    }

    // What only changes how the text looks
    fn mark(&mut self, s: &[u8]) {
        add!(self.text, s);
        self.marks += s.n();
    }
    fn painted_text(&mut self, code: &[u8], s: &[u8]) {
        self.mark(if code.is_empty() { RESET } else { code });
        add!(self.text, s);
        self.mark(RESET);
    }
    fn name(&mut self, p: &Plan) {
        if p.color {
            let path = self.path.clone();
            self.painted_text(&p.path_color, &path);
        } else {
            add!(self.text, self.path);
        }
    }

    fn link(&mut self, n: Int, column: Int) {
        if self.url.is_empty() {
            return;
        }
        let url = self
            .url
            .replaced(b"{line}", &str(max(n, 1)))
            .replaced(b"{column}", &str(max(column, 1)));
        self.mark(&text!("\x1b]8;;", url, "\x1b\\"));
    }
    fn unlink(&mut self) {
        if !self.url.is_empty() {
            self.mark(b"\x1b]8;;\x1b\\");
        }
    }

    fn plain(&mut self, p: &Plan, line: &[u8], ms: &[Int], context: bool) {
        let a = indent(p, line, 0);
        if p.a.max_columns > 0 && line.n() - a > p.a.max_columns {
            return self.long(p, line, a, line.n(), ms, context);
        }
        add!(self.text, line.rest(a));
        if line.n() == a || line[line.len() - 1] != p.term {
            add!(self.text, p.eol);
        }
    }
    fn marked(&mut self, p: &Plan, line: &[u8], ms: &[Int], context: bool) {
        if p.match_color.is_empty() {
            return self.plain(p, line, ms, context);
        }
        let a = indent(p, line, 0);
        if p.a.max_columns > 0 && line.n() > p.a.max_columns {
            return self.long(p, line, a, line.n(), ms, context);
        }
        self.painted(p, line, a, line.n(), ms, context);
        add!(self.text, p.eol);
    }
    // A part of a line with its matches in color
    fn painted(&mut self, p: &Plan, line: &[u8], from: Int, to: Int, ms: &[Int], context: bool) {
        let to = trimmed(p, line, from, to);
        let high = !p.highlight.is_empty() && !context;
        if p.match_color.is_empty() || ms.is_empty() {
            add!(self.text, line.cut(from, max(from, to)));
            return;
        }
        if high {
            self.mark(&p.highlight);
        }
        let mut at = from;
        let mut on = false;
        let mut k = 0;
        while at < to {
            while k < ms.n() && ms[u(k + 1)] <= at {
                k += 2;
            }
            let inside = k < ms.n() && ms[u(k)] <= at;
            let end = if inside {
                min(to, ms[u(k + 1)])
            } else if k < ms.n() {
                min(to, ms[u(k)])
            } else {
                to
            };
            if inside != on {
                self.mark(if inside {
                    &p.match_color
                } else if high {
                    &p.highlight
                } else {
                    RESET
                });
                on = inside;
            }
            add!(self.text, line.cut(at, end));
            at = end;
        }
        if on {
            self.mark(if high { &p.highlight } else { RESET });
        }
        if high {
            self.mark(RESET);
        }
    }

    // A line that is longer than `--max-columns`
    fn long(&mut self, p: &Plan, line: &[u8], from: Int, to: Int, ms: &[Int], context: bool) {
        let to = trimmed(p, line, from, to);
        if p.a.max_columns_preview {
            let mut end = from;
            let mut n = 0;
            while end < to && n < p.a.max_columns {
                end += 1;
                while end < to && line[u(end)] >= 128 && line[u(end)] < 192 {
                    end += 1;
                }
                n += 1;
            }
            self.painted(p, line, from, end, ms, context);
            if ms.is_empty() {
                add!(self.text, " [... omitted end of long line]");
            } else {
                // With `--vimgrep`, `ms` is only one of them.
                let all: &[Int] = if !p.a.vimgrep {
                    ms
                } else if !self.put.is_empty() {
                    &self.put
                } else {
                    &self.found
                };
                let mut more = 0;
                for k in 0..all.n() / 2 {
                    more += (all[u(k * 2)] >= end && all[u(k * 2)] < to) as Int;
                }
                add!(
                    self.text,
                    " [... ",
                    more,
                    " more ",
                    if more == 1 { "match" } else { "matches" },
                    "]"
                );
            }
        } else if self.found.is_empty() || p.a.only_matching {
            add!(
                self.text,
                if context {
                    "[Omitted long context line]"
                } else {
                    "[Omitted long matching line]"
                }
            );
        } else {
            add!(
                self.text,
                "[Omitted long line with ",
                self.found.n() / 2,
                " matches]"
            );
        }
        add!(self.text, p.eol);
    }

    // ---- matches over several lines

    fn several(&mut self, p: &Plan, text: &[u8], offset: Int, n: Int) {
        let mut a = 0;
        let mut i = 0;
        while a < text.n() {
            let b = line_end(p, text, a);
            self.before(p, offset + a, n + i, -1, false);
            self.plain(p, text.cut(a, b), &[], false);
            a = b;
            i += 1;
        }
    }
    fn several_found(&mut self, p: &Plan, text: &[u8], ms: &[Int], offset: Int, n: Int) {
        let mut a = 0;
        let mut i = 0;
        if p.a.only_matching {
            let mut k = 0;
            while a < text.n() {
                let next = line_end(p, text, a);
                let b = trimmed(p, text, a, next);
                let mut at = indent(p, text.cut(0, b), a);
                while at < b {
                    while k + 2 < ms.n() && ms[u(k + 1)] <= at {
                        k += 2;
                    }
                    if ms[u(k + 1)] <= at {
                        break;
                    }
                    if at < ms[u(k)] {
                        at = min(b, ms[u(k)]);
                    } else {
                        let to = min(b, ms[u(k + 1)]);
                        self.before(p, offset + ms[u(k)], n + i, ms[u(k)] + 1, false);
                        if p.a.max_columns > 0 && to - at > p.a.max_columns {
                            self.long(p, text, at, to, ms, false);
                        } else {
                            if p.color {
                                self.painted_text(&p.match_color, text.cut(at, to));
                            } else {
                                add!(self.text, text.cut(at, to));
                            }
                            add!(self.text, p.eol);
                        }
                        at = to;
                    }
                }
                a = next;
                i += 1;
            }
        } else if p.a.vimgrep {
            for k in 0..ms.n() / 2 {
                let one = [ms[u(k * 2)], ms[u(k * 2 + 1)]];
                a = 0;
                i = 0;
                while a < text.n() && a < one[1] {
                    let b = line_end(p, text, a);
                    if b <= one[0] {
                        a = b;
                        i += 1;
                        continue;
                    }
                    self.before(p, offset + a, n + i, max(0, one[0] - a) + 1, false);
                    let from = indent(p, text.cut(0, b), a);
                    let to = trimmed(p, text, a, b);
                    if p.a.max_columns > 0 && to - from > p.a.max_columns {
                        self.long(p, text, from, to, &one, false);
                    } else {
                        self.painted(p, text, from, to, &one, false);
                        add!(self.text, p.eol);
                    }
                    break;
                }
            }
        } else {
            while a < text.n() {
                let b = line_end(p, text, a);
                self.before(p, offset + a, n + i, ms[0] + 1, false);
                let from = indent(p, text.cut(0, b), a);
                if p.a.max_columns > 0 && b - from > p.a.max_columns {
                    self.long(p, text, from, b, ms, false);
                } else {
                    self.painted(p, text, from, b, ms, false);
                    add!(self.text, p.eol);
                }
                a = b;
                i += 1;
            }
        }
    }

    // ---- the end of a file, and files as a whole

    pub fn binary(&mut self, p: &Plan, quit: bool) {
        if self.count == 0 {
            return;
        }
        if self.fresh && !self.alone {
            self.apart(p);
        }
        if p.names {
            self.link(1, 1);
            self.name(p);
            self.unlink();
            add!(self.text, ": ");
        }
        add!(
            self.text,
            if quit {
                "WARNING: stopped searching binary file after match"
            } else {
                "binary file matches"
            },
            " (found \"\\0\" byte around offset ",
            self.zero,
            ")\n"
        );
    }
    // The path and, unless it is negative, a number
    pub fn line_for(&mut self, p: &Plan, n: Int) {
        if p.names || n < 0 {
            self.link(1, 1);
            self.name(p);
            self.unlink();
            add!(
                self.text,
                if p.a.null {
                    "\0"
                } else if n < 0 {
                    p.eol
                } else {
                    ":"
                }
            );
        }
        if n >= 0 {
            add!(self.text, str(n));
            add!(self.text, p.eol);
        }
    }

    // ---- JSON

    fn json_begin(&mut self) {
        if self.begun {
            return;
        }
        self.begun = true;
        add!(
            self.text,
            "{\"type\":\"begin\",\"data\":{\"path\":",
            data(&self.path),
            "}}\n"
        );
    }
    pub fn json_line(&mut self, p: &Plan, line: &[u8], offset: Int, n: Int, context: bool) {
        self.json_begin();
        add!(
            self.text,
            "{\"type\":\"",
            if context { "context" } else { "match" },
            "\",\"data\":{\"path\":",
            data(&self.path),
            ",\"lines\":",
            data(line),
            ",\"line_number\":"
        );
        add!(
            self.text,
            if p.numbers { str(n) } else { b"null".to_vec() },
            ",\"absolute_offset\":",
            offset,
            ",\"submatches\":["
        );
        for k in 0..self.found.n() / 2 {
            if k > 0 {
                add!(self.text, ",");
            }
            let a = self.found[u(k * 2)];
            let b = self.found[u(k * 2 + 1)];
            add!(
                self.text,
                "{\"match\":",
                data(line.cut(a, min(b, line.n())))
            );
            if !self.put.is_empty() {
                add!(
                    self.text,
                    ",\"replacement\":",
                    data(self.new.cut(self.put[u(k * 2)], self.put[u(k * 2 + 1)]))
                );
            }
            add!(self.text, ",\"start\":", a, ",\"end\":", b, "}");
        }
        add!(self.text, "]}}\n");
    }
    pub fn json_end(&mut self, zero: Int) {
        if !self.begun {
            return;
        }
        let s = &self.stats;
        add!(
            self.text,
            "{\"type\":\"end\",\"data\":{\"path\":",
            data(&self.path),
            ",\"binary_offset\":",
            if zero < 0 {
                b"null".to_vec()
            } else {
                str(zero)
            }
        );
        add!(
            self.text,
            ",\"stats\":{\"elapsed\":{\"secs\":",
            s.time / SECOND,
            ",\"nanos\":",
            s.time % SECOND,
            ",\"human\":\"",
            seconds(s.time),
            "s\"},\"searches\":",
            s.files
        );
        add!(
            self.text,
            ",\"searches_with_match\":",
            s.found,
            ",\"bytes_searched\":",
            s.searched,
            ",\"bytes_printed\":",
            s.printed
        );
        add!(
            self.text,
            ",\"matched_lines\":",
            s.lines,
            ",\"matches\":",
            s.matches,
            "}}}\n"
        );
    }
}

const RESET: &[u8] = b"\x1b[0m";
pub const SECOND: Int = 1_000_000_000;

pub fn is_name(c: u8) -> bool {
    c >= b'0' && c <= b'9' || c == b'_' || (c | 32) >= b'a' && (c | 32) <= b'z'
}
fn group_number(names: &[Str], name: &[u8]) -> Int {
    if let Some(n) = name.parse_int() {
        return n;
    }
    names
        .iter()
        .position(|x| x == name)
        .map_or(-1, |i| i as Int)
}

// Where a line ends without what ends it
pub fn trimmed(p: &Plan, text: &[u8], from: Int, to: Int) -> Int {
    if to <= from || text[u(to - 1)] != p.term {
        return to;
    }
    if p.a.crlf && to - 1 > from && text[u(to - 2)] == 13 {
        to - 2
    } else {
        to - 1
    }
}
pub fn line_end(p: &Plan, text: &[u8], from: Int) -> Int {
    match bytes::find(text.rest(from), p.term) {
        Some(i) => from + i + 1,
        None => text.n(),
    }
}
fn indent(p: &Plan, text: &[u8], from: Int) -> Int {
    if !p.a.trim {
        return from;
    }
    let mut a = from;
    while a < text.n()
        && (text[u(a)] == 32 || text[u(a)] >= 9 && text[u(a)] <= 13)
        && text[u(a)] != p.term
        && !(p.a.crlf && text[u(a)] == 13)
    {
        a += 1;
    }
    a
}

// Six digits after the point
pub fn seconds(t: Int) -> Str {
    let us = (t + 500) / 1000;
    let part = str(us % 1000000);
    text!(us / 1000000, ".", "0".repeat(6 - part.len()), part)
}

fn is_text(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.n() {
        let c = s[u(i)] as Int;
        if c < 128 {
            i += 1;
            continue;
        }
        let n = if c >= 0xc2 && c < 0xe0 {
            1
        } else if c >= 0xe0 && c < 0xf0 {
            2
        } else if c >= 0xf0 && c < 0xf5 {
            3
        } else {
            0
        };
        if n == 0 || i + n >= s.n() {
            return false;
        }
        let d = s[u(i + 1)] as Int;
        if c == 0xe0 && d < 0xa0
            || c == 0xed && d >= 0xa0
            || c == 0xf0 && d < 0x90
            || c == 0xf4 && d >= 0x90
        {
            return false;
        }
        for k in 1..n + 1 {
            if s[u(i + k)] & 0xc0 != 0x80 {
                return false;
            }
        }
        i += n + 1;
    }
    true
}
fn data(s: &[u8]) -> Str {
    if !is_text(s) {
        return text!("{\"bytes\":\"", base64(s), "\"}");
    }
    let mut out = text!("{\"text\":\"");
    let mut a = 0;
    for i in 0..s.n() {
        let c = s[u(i)];
        if c >= 32 && c != 34 && c != 92 {
            continue;
        }
        add!(out, s.cut(a, i));
        a = i + 1;
        match c {
            34 => add!(out, "\\\""),
            92 => add!(out, "\\\\"),
            10 => add!(out, "\\n"),
            13 => add!(out, "\\r"),
            9 => add!(out, "\\t"),
            8 => add!(out, "\\b"),
            12 => add!(out, "\\f"),
            _ => add!(
                out,
                "\\u00",
                [HEX[c as usize / 16], HEX[c as usize % 16]][..]
            ),
        }
    }
    add!(out, s.rest(a));
    add!(out, "\"}");
    out
}
const HEX: &[u8] = b"0123456789abcdef";
const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn base64(s: &[u8]) -> Str {
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
        let left = s.n() - i;
        let n = (s[u(i)] as Int) << 16
            | (if left > 1 {
                (s[u(i + 1)] as Int) << 8
            } else {
                0
            })
            | (if left > 2 { s[u(i + 2)] as Int } else { 0 });
        out.push(BASE64[u(n >> 18)]);
        out.push(BASE64[u(n >> 12 & 63)]);
        out.push(if left > 1 {
            BASE64[u(n >> 6 & 63)]
        } else {
            b'='
        });
        out.push(if left > 2 { BASE64[u(n & 63)] } else { b'=' });
        i += 3;
    }
    out
}
