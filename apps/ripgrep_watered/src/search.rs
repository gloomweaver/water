// The search in one file: finds the lines, and those around them, and hands them to the output. `src/search.water`
use crate::args;
use crate::output::{self, Output};
use crate::plan::Plan;
use crate::regex::{self, Work};
use crate::rt::*;
use crate::wstd::bytes;

// What is known at one moment of the search. Positions are in the text at hand, which starts at `base` in the file.
pub struct Search {
    pub base: Int,
    at: Int,
    pub number: Int, // the number of the line at `counted`
    counted: Int,
    seen: Int,   // everything before was printed or passed over
    left: Int,   // how many lines of context are still to come
    shown: bool, // whether anything was
    hole: bool,  // whether lines between `seen` and the start of the text were passed over
    matched: bool,
    count: Int,
    pub quit: bool,    // a zero ends the search
    pub convert: bool, // after a zero, one more match is enough
    pub parts: bool,   // the file is searched as if it was read in parts
    pub zero: Int,
}
impl Search {
    fn full(&self, p: &Plan) -> bool {
        p.a.max_count >= 0 && self.count >= p.a.max_count
    }

    fn count_lines(&mut self, p: &Plan, text: &[u8], to: Int) {
        if p.numbers && self.counted < to {
            self.number += bytes::count(text.cut(self.counted, to), p.term);
            self.counted = to;
        }
    }

    // Looks for a zero in what is about to be printed. True ends the search.
    fn is_binary(&mut self, out: &mut Output, text: &[u8], from: Int, to: Int) -> bool {
        if self.zero >= 0 {
            return self.quit;
        }
        if (self.quit || self.convert) && !self.parts {
            if let Some(i) = bytes::find(text.cut(from, to), 0) {
                self.zero = self.base + from + i;
                out.zero = self.zero;
                return self.quit;
            }
        }
        false
    }

    // These four return whether to go on.
    fn found(
        &mut self,
        p: &Plan,
        w: &mut Work,
        out: &mut Output,
        text: &[u8],
        from: Int,
        to: Int,
    ) -> bool {
        if self.is_binary(out, text, from, to) {
            return false;
        }
        self.gap(p, out, from);
        self.count_lines(p, text, from);
        self.seen = to;
        self.left = p.after;
        self.shown = true;
        match p.mode {
            args::STANDARD | args::JSON if !p.a.quiet => {
                out.count += 1;
                out.find(p, w, text, from, to);
                if p.stats() {
                    out.stats.matches += out.found.n() / 2;
                    out.stats.lines += lines_in(p, text.cut(from, to));
                }
                if p.mode == args::JSON {
                    out.json_line(p, text.cut(from, to), self.base + from, self.number, false);
                    return true;
                }
                if self.convert && out.zero >= 0 {
                    return false;
                }
                out.show(p, text.cut(from, to), self.base + from, self.number, false);
                true
            }
            _ => {
                let mut n = 1;
                if p.multi || p.stats() || p.mode == args::COUNT_MATCHES {
                    out.find(p, w, text, from, to);
                    n = max(1, out.found.n() / 2);
                }
                out.count += if p.multi { n } else { 1 };
                out.stats.matches += n;
                out.stats.lines += if p.stats() {
                    lines_in(p, text.cut(from, to))
                } else {
                    0
                };
                p.stats() || !p.a.quiet && (p.mode == args::COUNT || p.mode == args::COUNT_MATCHES)
            }
        }
    }

    fn around(
        &mut self,
        p: &Plan,
        w: &mut Work,
        out: &mut Output,
        text: &[u8],
        from: Int,
        to: Int,
    ) -> bool {
        if self.is_binary(out, text, from, to) {
            return false;
        }
        self.count_lines(p, text, from);
        self.seen = to;
        self.shown = true;
        if p.a.quiet || p.mode != args::STANDARD && p.mode != args::JSON {
            return true;
        }
        if p.a.invert {
            // Here, the line is all there is.
            let at = w.base;
            p.re.begin(w, 0);
            out.find(p, w, text.cut(from, to), 0, to - from);
            w.base = at;
        } else {
            out.found = vec![];
            out.put = vec![];
        }
        if p.mode == args::JSON {
            out.json_line(p, text.cut(from, to), self.base + from, self.number, true);
            return true;
        }
        if self.convert && out.zero >= 0 {
            return false;
        }
        out.show(p, text.cut(from, to), self.base + from, self.number, true);
        true
    }

    fn gap(&self, p: &Plan, out: &mut Output, from: Int) {
        if p.before == 0 && p.after == 0
            || !self.shown
            || self.seen >= from && !(self.hole && from == 0)
            || p.mode != args::STANDARD
            || p.a.quiet
        {
            return;
        }
        if let Some(separator) = &p.a.separator {
            add!(out.text, separator);
            add!(out.text, p.eol);
        }
    }

    fn lines_before(
        &mut self,
        p: &Plan,
        w: &mut Work,
        out: &mut Output,
        text: &[u8],
        to: Int,
    ) -> bool {
        if p.before == 0 || self.seen >= to {
            return true;
        }
        let mut from = to;
        for _ in 0..p.before {
            if from <= self.seen {
                break;
            }
            let i = bytes::rfind(text.cut(self.seen, from - 1), p.term);
            from = if let Some(i) = i {
                self.seen + i + 1
            } else {
                self.seen
            };
        }
        while from < to {
            let end = output::line_end(p, text, from);
            if self.is_binary(out, text, from, end) {
                return false;
            }
            self.gap(p, out, from);
            if !self.around(p, w, out, text, from, end) {
                return false;
            }
            from = end;
        }
        true
    }
    fn lines_after(
        &mut self,
        p: &Plan,
        w: &mut Work,
        out: &mut Output,
        text: &[u8],
        to: Int,
    ) -> bool {
        if self.left == 0 {
            return true;
        }
        let full = self.full(p);
        let mut from = self.seen;
        while from < to {
            let end = output::line_end(p, text, from);
            let left = self.left;
            if full && p.re.hit(w, text, from, bare(p, text, from, end)) != p.a.invert {
                self.at = end;
                if !self.found(p, w, out, text, from, end) {
                    return false;
                }
            } else if !self.around(p, w, out, text, from, end) {
                return false;
            }
            self.left = left - 1;
            if self.left == 0 {
                break;
            }
            from = end;
        }
        true
    }
    fn lines_other(
        &mut self,
        p: &Plan,
        w: &mut Work,
        out: &mut Output,
        text: &[u8],
        to: Int,
    ) -> bool {
        let mut from = self.seen;
        while from < to {
            let end = output::line_end(p, text, from);
            if !self.around(p, w, out, text, from, end) {
                return false;
            }
            from = end;
        }
        true
    }

    // Line by line
    fn slowly(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8]) -> bool {
        while self.at < text.n() {
            if self.full(p) && !p.a.all_lines && self.left == 0 {
                return false;
            }
            let from = self.at;
            let end = output::line_end(p, text, from);
            let hit = !self.full(p) && p.re.hit(w, text, from, bare(p, text, from, end));
            self.at = end;
            let good = hit != p.a.invert;
            if good {
                self.matched = true;
                self.count += 1;
                if !self.lines_before(p, w, out, text, from) {
                    return false;
                }
                if !self.found(p, w, out, text, from, end) {
                    return false;
                }
            } else if self.left > 0 {
                if !self.around(p, w, out, text, from, end) {
                    return false;
                }
                self.left -= 1;
            } else if p.a.all_lines && !self.around(p, w, out, text, from, end) {
                return false;
            }
            if p.a.stop_on_nonmatch && !good && self.matched {
                return false;
            }
        }
        true
    }

    // Only the number of lines, if nothing else is asked for
    fn tally(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8]) {
        let n = p.re.count(w, text, self.at);
        self.at = text.n();
        self.seen = text.n();
        self.count += n;
        self.matched = self.matched || n > 0;
        out.count += n;
    }

    // From one match to the next. False ends the search.
    fn quickly(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8]) -> bool {
        if p.tally && (!self.quit || self.parts && self.zero < 0) {
            self.tally(p, w, out, text);
            return true;
        }
        while self.at < text.n() {
            if p.a.stop_on_nonmatch && self.matched {
                return self.slowly(p, w, out, text);
            }
            if self.full(p) {
                break;
            }
            let l = p.re.line(w, text, self.at);
            let from = if let Some(l) = l { l.from } else { text.n() };
            let end = if let Some(l) = l {
                min(l.to + 1, text.n())
            } else {
                text.n()
            };
            if p.a.invert {
                let start = self.at;
                self.at = end;
                if start == from {
                    continue;
                }
                self.matched = true;
                // Here, a no does not end the search: `rg` looks at the next part of the file.
                if !self.lines_after(p, w, out, text, start) {
                    break;
                }
                if !self.lines_before(p, w, out, text, start) {
                    break;
                }
                let mut a = start;
                while a < from {
                    let b = output::line_end(p, text, a);
                    self.count += 1;
                    if !self.found(p, w, out, text, a, b) {
                        break;
                    }
                    a = b;
                    if self.full(p) {
                        break;
                    }
                }
                if a < from {
                    break;
                }
            } else {
                if l.is_none() {
                    break;
                }
                self.matched = true;
                self.count += 1;
                if p.before > 0 || p.after > 0 {
                    if !self.lines_after(p, w, out, text, from) {
                        return false;
                    }
                    if !self.lines_before(p, w, out, text, from) {
                        return false;
                    }
                }
                self.at = end;
                if !self.found(p, w, out, text, from, end) {
                    return false;
                }
            }
        }
        if !self.lines_after(p, w, out, text, text.n()) {
            return false;
        }
        if self.full(p) && self.left == 0 {
            return false;
        }
        self.at = text.n();
        true
    }

    // Looks for the first zero in a new part of the file.
    pub fn zero_in(&mut self, out: &mut Output, part: &[u8], from: Int) -> Option<Int> {
        if self.zero >= 0 || !self.quit && !self.convert {
            return None;
        }
        let i = bytes::find(part, 0);
        if let Some(i) = i {
            self.zero = self.base + from + i;
            out.zero = self.zero;
        }
        i
    }
    // Takes up the text for the next step, and returns where that starts: some lines may still be printed before a match.
    pub fn roll(&mut self, p: &Plan, text: &[u8]) -> Int {
        let mut cut = text.n();
        let keep = max(p.before, p.after);
        if keep > 0 {
            for _ in 0..keep {
                if cut <= self.seen {
                    break;
                }
                let i = bytes::rfind(text.cut(self.seen, cut - 1), p.term);
                cut = if let Some(i) = i {
                    self.seen + i + 1
                } else {
                    self.seen
                };
            }
        }
        self.count_lines(p, text, cut);
        self.base += cut;
        self.at = text.n() - cut;
        self.counted = 0;
        self.hole = self.seen < cut || self.hole && self.seen == 0;
        self.seen = 0;
        cut
    }

    // Takes over what another search found in the lines from `from` on.
    pub fn join(&mut self, s: &Search, from: Int) {
        self.at = from + s.at;
        self.seen = self.at;
        self.counted = self.at;
        self.number = s.number;
        self.matched = self.matched || s.matched;
        self.count += s.count;
        self.zero = s.zero;
    }

    // Searches whole lines. Returns whether to go on with the next ones.
    pub fn step(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8]) -> bool {
        p.re.begin(w, min(self.seen, self.at));
        if p.multi {
            self.over_lines(p, w, out, text);
            return true;
        }
        if p.slow {
            self.slowly(p, w, out, text)
        } else {
            self.quickly(p, w, out, text)
        }
    }

    // Matches can go over several lines.
    fn over_lines(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8]) {
        let mut last: Option<regex::Span> = None;
        while self.at < text.n() {
            // As in `rg`, the text begins again after each match, which `^` and `\b` can see.
            let g = if self.full(p) {
                vec![]
            } else {
                p.re.after(w, text, self.at)
            };
            if !g.is_empty() {
                self.count += 1;
            }
            if p.a.invert {
                let mut from = self.at;
                let mut to = text.n();
                if g.is_empty() {
                    self.at = to;
                } else {
                    let l = whole(p, text, g[0], g[1]);
                    to = l.from;
                    self.at = if l.to == l.from && l.to < text.n() {
                        l.to + 1
                    } else {
                        l.to
                    };
                }
                if from >= to {
                    continue;
                }
                if !self.context(p, w, out, text, from) {
                    return;
                }
                while from < to {
                    let b = output::line_end(p, text, from);
                    if !self.found(p, w, out, text, from, b) {
                        return;
                    }
                    from = b;
                }
                continue;
            }
            if g.is_empty() {
                self.at = text.n();
                break;
            }
            self.at = if g[0] == g[1] && g[1] < text.n() {
                g[1] + 1
            } else {
                g[1]
            };
            let l = whole(p, text, g[0], g[1]);
            if let Some(prev) = last {
                if prev.to >= l.from {
                    last = Some(regex::Span {
                        from: prev.from,
                        to: l.to,
                    });
                    continue;
                }
                if !self.context(p, w, out, text, prev.from) {
                    return;
                }
                if prev.from == prev.to || !self.found(p, w, out, text, prev.from, prev.to) {
                    return;
                }
            }
            last = Some(l);
        }
        if let Some(rest) = last {
            if self.context(p, w, out, text, rest.from) && rest.from < rest.to {
                self.found(p, w, out, text, rest.from, rest.to);
            }
        }
        if p.a.all_lines {
            self.lines_other(p, w, out, text, text.n());
        } else {
            self.lines_after(p, w, out, text, text.n());
        }
    }
    fn context(&mut self, p: &Plan, w: &mut Work, out: &mut Output, text: &[u8], to: Int) -> bool {
        if p.a.all_lines {
            return self.lines_other(p, w, out, text, to);
        }
        if !self.lines_after(p, w, out, text, to) {
            return false;
        }
        self.lines_before(p, w, out, text, to)
    }
}

fn whole(p: &Plan, text: &[u8], from: Int, to: Int) -> regex::Span {
    let a = bytes::rfind(text.cut(0, from), p.term);
    let start = if let Some(a) = a { a + 1 } else { 0 };
    regex::Span {
        from: start,
        to: if to > from && text[u(to - 1)] == p.term {
            to
        } else {
            output::line_end(p, text, to)
        },
    }
}
// Where a line ends for the pattern. With `--crlf`, `\n` alone belongs to the line.
fn bare(p: &Plan, text: &[u8], from: Int, to: Int) -> Int {
    if p.a.crlf && (to - from < 2 || text[u(to - 2)] != 13) {
        to
    } else {
        output::trimmed(p, text, from, to)
    }
}
fn lines_in(p: &Plan, text: &[u8]) -> Int {
    bytes::count(text, p.term) + (!text.is_empty() && text[text.len() - 1] != p.term) as Int
}

pub fn start(p: &Plan, named: bool) -> Search {
    let binary = !p.a.as_text && !p.a.null_data;
    let convert = binary && (named || p.a.binary);
    Search {
        base: 0,
        at: 0,
        number: 1,
        counted: 0,
        seen: 0,
        left: 0,
        shown: false,
        hole: false,
        matched: false,
        count: 0,
        quit: binary && !convert,
        convert,
        parts: !p.mapped,
        zero: -1,
    }
}

// Searches a text that is there as a whole. `file` in main.rs does the others.
pub fn all_of(p: &Plan, w: &mut Work, out: &mut Output, text: &[u8], named: bool) -> bool {
    let mut s = start(p, named);
    s.parts = false;
    let zero = s.zero_in(out, text.cut(0, min(PART, text.n())), 0);
    if zero.is_none() || !s.quit {
        s.step(p, w, out, text);
    }
    finish(p, out, &s)
}

// How much `rg` reads at once. Whether something is found before a zero depends on it.
pub const PART: Int = 64 * KB;

pub fn finish(p: &Plan, out: &mut Output, s: &Search) -> bool {
    let standard = p.mode == args::STANDARD && !p.a.quiet;
    if standard && out.zero >= 0 {
        out.binary(p, s.quit);
    }
    if p.stats() {
        out.stats.files = 1;
        out.stats.found = (out.count > 0) as Int;
        out.stats.searched = if !s.parts && s.zero >= 0 && s.zero < s.base + s.at {
            s.zero
        } else {
            s.base + s.at
        };
        out.stats.printed = out.gone + out.text.n() - out.start - out.marks;
    }
    if standard || p.mode == args::JSON && !p.a.quiet {
        return out.count > 0;
    }
    if out.zero >= 0 && s.quit {
        // Nobody knows what else is in the file.
        return p.mode == args::FILES_WITHOUT;
    }
    if !p.a.quiet {
        match p.mode {
            args::COUNT => {
                if out.count > 0 || p.a.include_zero {
                    out.line_for(p, out.count);
                }
            }
            args::COUNT_MATCHES => {
                if out.count > 0 || p.a.include_zero {
                    out.line_for(p, out.stats.matches);
                }
            }
            args::FILES_WITH => {
                if out.count > 0 {
                    out.line_for(p, -1);
                }
            }
            args::FILES_WITHOUT => {
                if out.count == 0 {
                    out.line_for(p, -1);
                }
            }
            _ => (),
        }
    }
    if p.mode == args::FILES_WITHOUT {
        out.count == 0
    } else {
        out.count > 0
    }
}
