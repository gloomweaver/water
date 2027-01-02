// Searches for a pattern, with the quickest way that gives the right answer. The pattern itself is the work of `wstd`, whose parts this uses
// because it looks for lines, and not for matches. `src/regex.water`
use crate::pcre;
use crate::rt::*;
use crate::wstd::bytes;
use crate::wstd::regex_engine as engine;
use crate::wstd::regex_needle as needle;
use crate::wstd::regex_syntax as syntax;
use crate::wstd::regex_words as words;

// With more needles than this, one look at each byte is quicker.
const MANY: usize = 12;

const NO: Int = 0;
const YES: Int = 1;
const MAYBE: Int = 2;

#[derive(Clone, Copy)]
pub struct Span {
    pub from: Int,
    pub to: Int,
}

pub struct Work {
    next: Vec<Int>, // where each needle is next in the text that `line` goes through. Empty for a new text.
    crowded: bool,  // The search for all needles at once gave up in this text.
    looks: Int, // how many lines had a needle that is only the start of a letter, and whether those were too many
    dense: bool,
    dfa: engine::Dfa,
    matcher: engine::Matcher,
    // The pattern from its end to its start, for going back from where a match ends. None until there were many matches.
    behind: Option<(engine::Nfa, engine::Dfa)>,
    slow: Int, // how many matches there were before that
    // For PCRE2: where the text begins for it, what it works with, and what went wrong
    pub base: Int,
    room: pcre::Room,
    pub failed: Str,
}

pub struct Regex {
    nfa: engine::Nfa,
    pub crlf: bool,
    pub names: Vec<Str>,
    needle: Vec<needle::Needle>, // a line with a match has one of them
    many: Str, // all of several needles, for `words::find`. Empty if that is not worth it.
    exact: bool, // there is one needle, and it is all there is
    sure: bool, // a needle is always a match
    whole: bool, // there is one needle, which must be a word of its own
    letter: bool, // there is one needle, and it is only the first byte of a letter outside of ASCII
    unicode: bool, // and words can have other letters than those of ASCII
    tree: syntax::Node,
    size: Int,                       // how many states an automaton may have
    pub pcre: Option<pcre::Pattern>, // Then PCRE2 does all of the work, and the rest means nothing.
}

impl Regex {
    pub fn from_tree(
        tree: &syntax::Node,
        names: Vec<Str>,
        size: Int,
    ) -> Result<Regex, engine::TooBig> {
        let n = engine::build(tree, names.n(), size)?;
        let r = needle::required(tree);
        let found: Vec<needle::Needle> = if r.len() <= MANY {
            r.iter().map(|x| needle::Needle::new(x)).collect()
        } else {
            vec![]
        };
        let exact = tree.kind == syntax::TEXT
            || r.len() == 1 && names.len() == 1 && needle::fixed(tree) == r[0];
        let sure = exact
            || tree.kind == syntax::ANY && tree.kids.iter().all(|k| !needle::fixed(k).is_empty());
        let k = &tree.kids;
        let last = k.n() - 1;
        let unicode = last > 1 && k[0].n == syntax::WORD_START_HALF + syntax::UNICODE;
        let edges = last > 1
            && k[0].kind == syntax::LOOK
            && k[u(last)].kind == syntax::LOOK
            && (unicode || k[0].n == syntax::WORD_START_HALF)
            && k[u(last)].n == k[0].n + 1;
        let whole = edges
            && found.len() == 1
            && names.len() == 1
            && needle::fixed(&syntax::all_of(k.cut(1, last).to_vec())) == r[0];
        // Few texts are found sooner one after the other, and one in either case costs about as much as two others. Two bytes alone are in too many places.
        let cost = r.iter().fold(0, |n, x| {
            n + if x.iter().any(|b| b & needle::FOLD != 0) {
                2
            } else {
                1
            }
        });
        let many = if cost > 5 && r.iter().all(|x| x.len() > 2) {
            words::new(&r)
        } else {
            vec![]
        };
        let letter = r.len() == 1 && r[0].len() == 1 && needle::low(r[0][0]) > 127;
        Ok(Regex {
            nfa: n,
            crlf: false,
            names,
            letter,
            needle: found,
            many,
            exact,
            sure,
            whole,
            unicode,
            tree: tree.clone(),
            size,
            pcre: None,
        })
    }
    pub fn work(&self) -> Work {
        Work {
            next: vec![],
            crowded: false,
            looks: 0,
            dense: false,
            dfa: engine::Dfa::new(&self.nfa, false),
            matcher: engine::Matcher::new(&self.nfa),
            behind: None,
            slow: 0,
            base: 0,
            room: if let Some(p) = &self.pcre {
                pcre::work(p)
            } else {
                pcre::Room
            },
            failed: vec![],
        }
    }

    // Has to be called for each new text. Nobody will ask for what is before `from`.
    pub fn begin(&self, w: &mut Work, from: Int) {
        w.next.clear();
        w.crowded = false;
        w.looks = 0;
        w.dense = false;
        w.base = from;
    }
    // Searches from `at` on in the text that begins at `from`. All of the results count from the start of the text.
    fn ask(
        &self,
        w: &mut Work,
        p: &pcre::Pattern,
        text: &[u8],
        from: Int,
        at: Int,
        n: Int,
    ) -> Vec<Int> {
        if !w.failed.is_empty() {
            return vec![];
        }
        match pcre::find(p, &w.room, text.rest(from), at - from, n) {
            Ok(found) => found
                .iter()
                .map(|i| if *i < 0 { *i } else { i + from })
                .collect(),
            Err(e) => {
                w.failed = e.msg;
                vec![]
            }
        }
    }

    // The first line from `from` on, which is the start of a line, that has a match. It has no newline at its end.
    pub fn line(&self, w: &mut Work, text: &[u8], from: Int) -> Option<Span> {
        let mut at = from;
        if self.whole {
            return self.word_line(w, text, from);
        }
        let many = !self.many.is_empty() && !w.crowded;
        if (!self.needle.is_empty() || many) && !w.dense {
            while at < text.n() {
                let i = if self.needle.len() == 1 {
                    self.needle[0].find(text, at)
                } else if many {
                    words::find(&self.many, text, at)
                } else {
                    self.first(w, text, at)
                };
                if i == words::CROWDED {
                    w.crowded = true;
                    return self.line(w, text, at);
                }
                if i < 0 {
                    return None;
                }
                let l = line_around(text, i, at);
                if self.sure {
                    return Some(l);
                }
                if self.letter {
                    // In a text that is full of such letters, one look at each byte is quicker.
                    w.looks += 1;
                    w.dense = w.looks * 256 > l.to - w.base + 16 * KB;
                }
                if self.matches(w, text.cut(l.from, self.bare(text, l))) {
                    return Some(l);
                }
                at = l.to + 1;
                if w.dense {
                    return self.line(w, text, at);
                }
            }
            return None;
        }
        while at < text.n() {
            let mut e = w.dfa.find_line(&self.nfa, text, at);
            if e == engine::NONE {
                return None;
            }
            let sure = e != engine::UNSURE;
            if !sure {
                e = w.dfa.stop;
            }
            // After the last newline there is no line.
            if e == text.n() && text[u(e - 1)] == 10 {
                return None;
            }
            let l = line_around(text, e, at);
            if sure || self.matches(w, text.cut(l.from, self.bare(text, l))) {
                return Some(l);
            }
            at = l.to + 1;
        }
        None
    }

    // How many lines from `from` on, which is the start of a line, have a match
    pub fn count(&self, w: &mut Work, text: &[u8], from: Int) -> Int {
        if self.sure
            && self.needle.len() == 1
            && self.needle[0].bytes.len() == 1
            && self.needle[0].bytes[0] < needle::WIDE
        {
            return lines_with(text.rest(from), self.needle[0].bytes[0]);
        }
        let mut at = from;
        let mut n = 0;
        while at < text.n() {
            let Some(l) = self.line(w, text, at) else {
                break;
            };
            n += 1;
            at = l.to + 1;
        }
        n
    }

    // `line` for a needle that must be a word of its own
    fn word_line(&self, w: &mut Work, text: &[u8], from: Int) -> Option<Span> {
        let mut start = from; // of a line
        let mut at = from;
        while at < text.n() {
            let i = self.needle[0].find(text, at);
            if i < 0 {
                return None;
            }
            let c = self.alone(text, i);
            at = i + 1;
            if c == NO {
                continue;
            }
            let l = line_around(text, i, start);
            if c == YES || self.matches(w, text.cut(l.from, self.bare(text, l))) {
                return Some(l);
            }
            start = l.to + 1;
            at = start;
        }
        None
    }
    // Whether the needle at `i` is a word of its own. Letters outside of ASCII are for others to decide.
    fn alone(&self, text: &[u8], i: Int) -> Int {
        let end = i + self.needle[0].bytes.n();
        let before = if i > 0 { text[u(i - 1)] as Int } else { 10 };
        let after = if end < text.n() {
            text[u(end)] as Int
        } else {
            10
        };
        if engine::is_word(before) || engine::is_word(after) {
            return NO;
        }
        if self.unicode && (before > 127 || after > 127) {
            MAYBE
        } else {
            YES
        }
    }

    // Where a line ends for the pattern: `\r` can belong to its end.
    fn bare(&self, text: &[u8], l: Span) -> Int {
        if self.crlf && l.to > l.from && l.to < text.n() && text[u(l.to - 1)] == 13 {
            l.to - 1
        } else {
            l.to
        }
    }

    // Where the first of several needles is. Each goes through the text only once.
    fn first(&self, w: &mut Work, text: &[u8], from: Int) -> Int {
        let mut best = text.n();
        for k in 0..self.needle.len() {
            if k == w.next.len() {
                w.next.push(-1);
            }
            if w.next[k] < from {
                let i = self.needle[k].find(text, from);
                w.next[k] = if i < 0 { text.n() } else { i };
            }
            best = min(best, w.next[k]);
        }
        if best == text.n() {
            -1
        } else {
            best
        }
    }

    fn matches(&self, w: &mut Work, text: &[u8]) -> bool {
        let e = w.dfa.find(&self.nfa, text, 0, true, false);
        if e != engine::UNSURE {
            return e != engine::NONE;
        }
        !w.matcher
            .find(&self.nfa, text, 0, text.n(), false)
            .is_empty()
    }

    // `matches` for the text between `from` and `to`
    pub fn hit(&self, w: &mut Work, text: &[u8], from: Int, to: Int) -> bool {
        if let Some(p) = &self.pcre {
            if !w.failed.is_empty() {
                return false;
            }
            return match pcre::has_match(p, &w.room, text.cut(from, to)) {
                Ok(found) => found,
                Err(e) => {
                    w.failed = e.msg;
                    false
                }
            };
        }
        self.matches(w, text.cut(from, to))
    }
    // The first match in what comes after `at`, as if the text began there
    pub fn after(&self, w: &mut Work, text: &[u8], at: Int) -> Vec<Int> {
        if let Some(p) = &self.pcre {
            return self.ask(w, p, text, at, at, 1);
        }
        match self.span(w, text.rest(at), 0) {
            Some(m) => vec![m.from + at, m.to + at],
            None => vec![],
        }
    }

    // Where the first match from `from` on and its groups start and end. Empty if there is none.
    pub fn groups(&self, w: &mut Work, text: &[u8], from: Int) -> Vec<Int> {
        if let Some(p) = &self.pcre {
            return self.ask(w, p, text, w.base, from, self.names.n());
        }
        let Some(m) = self.span(w, text, from) else {
            return vec![];
        };
        // The automata only know where the match is. Its groups need the slow way.
        if self.names.n() == 1 {
            vec![m.from, m.to]
        } else {
            w.matcher.find(&self.nfa, text, m.from, m.to, true)
        }
    }
    // Only where it starts and ends
    pub fn span(&self, w: &mut Work, text: &[u8], from: Int) -> Option<Span> {
        if let Some(p) = &self.pcre {
            return span_of(&self.ask(w, p, text, w.base, from, self.names.n()));
        }
        let mut at = from;
        while self.exact || self.whole {
            let i = self.needle[0].find(text, at);
            if i < 0 {
                return None;
            }
            let c = if self.exact { YES } else { self.alone(text, i) };
            if c == YES {
                return Some(Span {
                    from: i,
                    to: i + self.needle[0].bytes.n(),
                });
            }
            if c == MAYBE {
                break;
            }
            at = i + 1;
        }
        // One automaton finds the end, and the other one goes back from there.
        let end = w.dfa.find(&self.nfa, text, from, false, false);
        if end == engine::NONE {
            return None;
        }
        let start = if end >= 0 {
            self.start(w, text, end, from)
        } else {
            engine::UNSURE
        };
        if start >= 0 {
            return Some(Span {
                from: start,
                to: end,
            });
        }
        span_of(&w.matcher.find(&self.nfa, text, from, text.n(), false))
    }

    // Where the match that ends at `end` starts, but not before `least`. UNSURE if only the matcher can tell.
    fn start(&self, w: &mut Work, text: &[u8], end: Int, least: Int) -> Int {
        let Some((back, behind)) = &mut w.behind else {
            // For `\w` and its like the automaton is large, and making it takes as long as the matcher needs for this many matches.
            w.slow += 1;
            if w.slow * 2 >= self.nfa.states.n() {
                let back = engine::build_back(&self.tree, self.size).unwrap_or_default();
                let behind = engine::Dfa::new(&back, true);
                w.behind = Some((back, behind));
                return self.start(w, text, end, least);
            }
            return engine::UNSURE;
        };
        if back.states.is_empty() {
            return engine::UNSURE;
        }
        behind.find_back(back, text, end, least)
    }
}

// The match itself among its groups
pub fn span_of(g: &[Int]) -> Option<Span> {
    if g.is_empty() {
        return None;
    }
    Some(Span {
        from: g[0],
        to: g[1],
    })
}

// The line with position `i`, which starts at `least` or later
fn line_around(text: &[u8], i: Int, least: Int) -> Span {
    let before = bytes::rfind(text.cut(least, i), 10);
    let after = bytes::find(text.rest(i), 10);
    Span {
        from: if let Some(before) = before {
            least + before + 1
        } else {
            least
        },
        to: if let Some(after) = after {
            i + after
        } else {
            text.n()
        },
    }
}

// How many lines have a byte like `b`, which is one unit of a needle, in them. Lines end with `\n`.
fn lines_with(text: &[u8], b: Int) -> Int {
    let want = Simd::splat(needle::low(b) as u8);
    let fold = Simd::splat((b >> 3 & 32) as u8);
    let end = Simd::splat(10);
    let last = text.n() / 64 * 64;
    let rest = text!(text.rest(last), [10u8; 64][..]);
    let mut n = 0;
    let mut first = 1u64; // whether a line starts with the block
    let mut k = 0;
    while k <= last {
        let part = if k < last {
            text.cut(k, k + 64)
        } else {
            rest.cut(0, 64)
        };
        let hits = marks(part, want, fold) as u64;
        let ends = marks(part, end, Simd::splat(0)) as u64;
        let any = hits | ends;
        // A one is added where each line starts. It moves through everything that is neither, and stops at the first hit or end.
        let gaps = any ^ u64::MAX;
        let sum = gaps.wrapping_add(ends << 1 | first);
        n += (sum & hits & any).count_ones() as Int;
        first = ends >> 63 | (sum < gaps) as u64;
        k += 64;
    }
    n
}
// One bit for each of 64 bytes
fn marks(x: &[u8], want: Simd, fold: Simd) -> Int {
    let a = (Simd::load(x, 0) | fold).eq(want).bits();
    let b = (Simd::load(x, 16) | fold).eq(want).bits();
    let c = (Simd::load(x, 32) | fold).eq(want).bits();
    let d = (Simd::load(x, 48) | fold).eq(want).bits();
    a | b << 16 | c << 32 | d << 48
}
