// What the search runs on: a pattern's tree becomes an automaton that reads bytes (`Nfa`). `Dfa` finds where a match ends or
// starts with one table lookup for each byte, and `Matcher` finds its groups. `std/regex_engine.water`
use super::bytes;
use super::regex_sets::{self as ranges, Range};
use super::regex_syntax::{self as syntax, Node};
use crate::rt::*;
use std::collections::HashMap;

pub const STEP: Int = 0; // by one byte: `count` of the steps from `first`
const SPLIT: Int = 1; // to `first`, or else to `count`
const PLACE: Int = 2; // to `first` if the place `count` is here
const SAVE: Int = 3; // to `first`, and remember this position as number `count`
const MATCH: Int = 4; // of the pattern `first`

#[derive(Debug)]
pub struct TooBig;

#[derive(Clone, Copy)]
pub struct State {
    kind: Int,
    first: Int,
    count: Int,
}
#[derive(Clone, Copy)]
struct Step {
    lo: Int,
    hi: Int,
    to: Int,
}

#[derive(Default)]
pub struct Nfa {
    pub states: Vec<State>,
    steps: Vec<Step>,
    start: Int,
    loop_: Int, // the start of a search that may skip bytes first
    groups: Int,
    places: bool,
    words: Vec<Range>,
}
impl Nfa {
    fn add(&mut self, s: State) -> Int {
        self.states.push(s);
        self.states.n() - 1
    }

    // Whether the place `n` is at `i`
    pub fn holds(&self, n: Int, text: &[u8], i: Int) -> bool {
        match n {
            syntax::START => i == 0,
            syntax::END => i == text.n(),
            syntax::LINE_START => i == 0 || text[u(i - 1)] == 10,
            syntax::LINE_END => i == text.n() || text[u(i)] == 10,
            syntax::CRLF_START => {
                i == 0
                    || text[u(i - 1)] == 10
                    || text[u(i - 1)] == 13 && (i == text.n() || text[u(i)] != 10)
            }
            syntax::CRLF_END => {
                i == text.n()
                    || text[u(i)] == 13
                    || text[u(i)] == 10 && (i == 0 || text[u(i - 1)] != 13)
            }
            _ => {
                if n < syntax::WORD + syntax::UNICODE {
                    return fits(
                        n,
                        i > 0 && is_word(text[u(i - 1)] as Int),
                        i < text.n() && is_word(text[u(i)] as Int),
                    );
                }
                fits_between(n, self.before(text, i), self.after(text, i))
            }
        }
    }

    // Whether a word's character comes next
    fn after(&self, text: &[u8], i: Int) -> Int {
        if i >= text.n() {
            return NO;
        }
        let c = text[u(i)] as Int;
        if c < 128 {
            return yes(is_word(c));
        }
        let x = syntax::char_at(text, i);
        if x < 0 {
            BROKEN
        } else {
            yes(ranges::has(&self.words, x))
        }
    }
    // Whether one is before `i`
    fn before(&self, text: &[u8], i: Int) -> Int {
        if i == 0 {
            return NO;
        }
        let c = text[u(i - 1)] as Int;
        if c < 128 {
            return yes(is_word(c));
        }
        let mut from = i - 1;
        while from > 0 && from > i - 4 && text[u(from)] as Int & 0xc0 == 0x80 {
            from -= 1;
        }
        let x = syntax::char_at(text, from);
        if x < 0 || from + syntax::size_of(x) != i {
            BROKEN
        } else {
            yes(ranges::has(&self.words, x))
        }
    }
}

const NO: Int = 0;
const YES: Int = 1;
const BROKEN: Int = 2;
fn yes(b: bool) -> Int {
    if b {
        YES
    } else {
        NO
    }
}
pub fn is_word(c: Int) -> bool {
    c >= 97 && c <= 122 || c >= 65 && c <= 90 || c >= 48 && c <= 57 || c == 95
}
// For the words of all alphabets. Between the bytes of a character, or next to what is not UTF-8, there is no such place.
fn fits_between(place: Int, before: Int, after: Int) -> bool {
    let k = place - syntax::UNICODE;
    if k == syntax::NOT_WORD && (before == BROKEN || after == BROKEN) {
        return false;
    }
    if k == syntax::WORD_START_HALF && before == BROKEN
        || k == syntax::WORD_END_HALF && after == BROKEN
    {
        return false;
    }
    fits(k, before == YES, after == YES)
}
fn fits(place: Int, before: bool, after: bool) -> bool {
    match place {
        syntax::WORD => before != after,
        syntax::NOT_WORD => before == after,
        syntax::WORD_START => !before && after,
        syntax::WORD_END => before && !after,
        syntax::WORD_START_HALF => !before,
        _ => !after,
    }
}

// ---- from the tree. Each part is made after what follows it, so that it knows where to go.

struct Builder {
    nfa: Nfa,
    most: Int,
    back: bool, // reads the text from its end
    work: Int,
    shared: HashMap<Str, Int>,
}
impl Builder {
    fn new(most: Int, back: bool) -> Builder {
        let nfa = Nfa {
            states: vec![],
            steps: vec![],
            start: 0,
            loop_: 0,
            groups: 1,
            places: false,
            words: vec![],
        };
        Builder {
            nfa,
            most,
            back,
            work: 0,
            shared: HashMap::new(),
        }
    }
    fn part(&mut self, n: &Node, next: Int) -> Result<Int, TooBig> {
        // The second one is for a lot of nothing: `((){9999}){9999}`.
        self.work += 1;
        if self.nfa.states.n() > self.most
            || self.work > self.most * 20
            || self.nfa.steps.n() > self.most * 3
        {
            return Err(TooBig);
        }
        Ok(match n.kind {
            syntax::EMPTY => next,
            syntax::TEXT => {
                let mut to = next;
                let last = n.text.n() - 1;
                for i in 0..last + 1 {
                    let c = n.text[u(if self.back { i } else { last - i })] as Int;
                    to = self.step(&[Step { lo: c, hi: c, to }]);
                }
                to
            }
            syntax::SET => {
                if n.bytes {
                    self.step(
                        &n.set
                            .iter()
                            .map(|r| Step {
                                lo: r.lo,
                                hi: r.hi,
                                to: next,
                            })
                            .collect::<Vec<_>>(),
                    )
                } else {
                    self.characters(&n.set, next)
                }
            }
            syntax::LOOK => {
                self.nfa.places = true;
                if n.n >= syntax::WORD + syntax::UNICODE {
                    self.nfa.words = ranges::table(b"word").unwrap_or_default();
                }
                self.nfa.add(State {
                    kind: PLACE,
                    first: next,
                    count: n.n,
                })
            }
            syntax::GROUP => {
                if self.back {
                    return self.part(&n.kids[0], next);
                }
                let end = self.nfa.add(State {
                    kind: SAVE,
                    first: next,
                    count: n.n * 2 + 1,
                });
                let inner = self.part(&n.kids[0], end)?;
                self.nfa.add(State {
                    kind: SAVE,
                    first: inner,
                    count: n.n * 2,
                })
            }
            syntax::ALL => {
                let mut to = next;
                let last = n.kids.n() - 1;
                for i in 0..last + 1 {
                    let k = if self.back { i } else { last - i };
                    to = self.part(&n.kids[u(k)], to)?;
                }
                to
            }
            syntax::ANY => {
                let mut to = self.part(&n.kids[n.kids.len() - 1], next)?;
                for i in 1..n.kids.len() {
                    let one = self.part(&n.kids[n.kids.len() - 1 - i], next)?;
                    to = self.nfa.add(State {
                        kind: SPLIT,
                        first: one,
                        count: to,
                    });
                }
                to
            }
            _ => self.repeat(n, next)?,
        })
    }
    fn repeat(&mut self, n: &Node, next: Int) -> Result<Int, TooBig> {
        let kid = &n.kids[0];
        let mut to = next;
        if n.most < 0 {
            let split = self.nfa.add(State {
                kind: SPLIT,
                first: 0,
                count: 0,
            });
            let body = self.part(kid, split)?;
            self.nfa.states[u(split)] = choice(body, next, n.greedy);
            // Of `x+`, the first round is the loop itself. What may be empty needs one round to remember its groups: `(x+)?`.
            to = if n.least > 0 {
                body
            } else if !may_be_empty(kid) {
                split
            } else {
                self.nfa.add(choice(body, next, n.greedy))
            };
        } else {
            for _ in n.least..n.most {
                let body = self.part(kid, to)?;
                to = self.nfa.add(choice(body, next, n.greedy));
            }
        }
        for _ in 0..if n.most < 0 { n.least - 1 } else { n.least } {
            to = self.part(kid, to)?;
        }
        Ok(to)
    }

    // Equal states become one, which keeps large sets of characters small.
    fn step(&mut self, steps: &[Step]) -> Int {
        let mut key = vec![];
        for s in steps {
            add!(key, s.lo, ",", s.hi, ",", s.to, " ");
        }
        if let Some(old) = self.shared.get(&key) {
            return *old;
        }
        let first = self.nfa.steps.n();
        self.nfa.steps.extend_from_slice(steps);
        let id = self.nfa.add(State {
            kind: STEP,
            first,
            count: steps.n(),
        });
        self.shared.insert(key, id);
        id
    }
    fn characters(&mut self, set: &[Range], next: Int) -> Int {
        let mut all: Vec<Vec<Step>> = vec![];
        for r in set {
            sequences(r.lo, r.hi, &mut all);
        }
        if self.back {
            return self.chains(&all, next);
        }
        self.level(&all, 0, all.n(), 0, next)
    }
    // Backwards the sequences do not share what comes first, so each is a way of its own.
    fn chains(&mut self, all: &[Vec<Step>], next: Int) -> Int {
        let mut single: Vec<Step> = vec![];
        let mut out = -1;
        for s in all {
            if s.len() == 1 {
                single.push(Step {
                    lo: s[0].lo,
                    hi: s[0].hi,
                    to: next,
                });
                continue;
            }
            let mut to = next;
            for x in s {
                to = self.step(&[Step {
                    lo: x.lo,
                    hi: x.hi,
                    to,
                }]);
            }
            out = if out < 0 {
                to
            } else {
                self.nfa.add(State {
                    kind: SPLIT,
                    first: to,
                    count: out,
                })
            };
        }
        if out >= 0 && single.is_empty() {
            return out;
        }
        let one = self.step(&single);
        if out < 0 {
            one
        } else {
            self.nfa.add(State {
                kind: SPLIT,
                first: one,
                count: out,
            })
        }
    }
    // The sequences from `from` to `to`, which have the same bytes before `at`
    fn level(&mut self, all: &[Vec<Step>], from: Int, to: Int, at: Int, next: Int) -> Int {
        let mut out: Vec<Step> = vec![];
        let mut i = from;
        while i < to {
            let s = all[u(i)][u(at)];
            let mut end = i + 1;
            while end < to && all[u(end)][u(at)].lo == s.lo {
                end += 1;
            }
            let after = if at + 1 == all[u(i)].n() {
                next
            } else {
                self.level(all, i, end, at + 1, next)
            };
            let n = out.len();
            if n > 0 && out[n - 1].to == after && out[n - 1].hi + 1 == s.lo {
                out[n - 1].hi = s.hi;
            } else {
                out.push(Step {
                    lo: s.lo,
                    hi: s.hi,
                    to: after,
                });
            }
            i = end;
        }
        self.step(&out)
    }
}

fn may_be_empty(n: &Node) -> bool {
    match n.kind {
        syntax::TEXT | syntax::SET => false,
        syntax::ALL => n.kids.iter().all(may_be_empty),
        syntax::ANY => n.kids.iter().any(may_be_empty),
        syntax::GROUP => may_be_empty(&n.kids[0]),
        syntax::REPEAT => n.least == 0 || may_be_empty(&n.kids[0]),
        _ => true,
    }
}
// Whether every match begins at the start of the text. Then a search need not look further, however long the text is.
fn only_at_start(n: &Node) -> bool {
    match n.kind {
        syntax::LOOK => n.n == syntax::START,
        syntax::ALL => !n.kids.is_empty() && only_at_start(&n.kids[0]),
        syntax::ANY => !n.kids.is_empty() && n.kids.iter().all(only_at_start),
        syntax::GROUP => only_at_start(&n.kids[0]),
        _ => false,
    }
}
fn choice(body: Int, next: Int, greedy: bool) -> State {
    if greedy {
        State {
            kind: SPLIT,
            first: body,
            count: next,
        }
    } else {
        State {
            kind: SPLIT,
            first: next,
            count: body,
        }
    }
}

// The characters from `lo` to `hi` in UTF-8, as sequences of ranges of bytes
fn sequences(lo: Int, hi: Int, out: &mut Vec<Vec<Step>>) {
    if lo > hi {
        return;
    }
    // What is a surrogate has no UTF-8.
    if lo < 0xe000 && hi >= 0xd800 {
        sequences(lo, 0xd7ff, out);
        sequences(0xe000, hi, out);
        return;
    }
    for most in [0x7f, 0x7ff, 0xffff] {
        if lo <= most && hi > most {
            sequences(lo, most, out);
            sequences(most + 1, hi, out);
            return;
        }
    }
    if hi > 0x7f {
        for k in 1..4 {
            let low = (1 << 6 * k) - 1;
            if lo >> 6 * k != hi >> 6 * k {
                if lo & low != 0 {
                    sequences(lo, lo | low, out);
                    sequences((lo | low) + 1, hi, out);
                    return;
                }
                if hi & low != low {
                    sequences(lo, (hi >> 6 * k << 6 * k) - 1, out);
                    sequences(hi >> 6 * k << 6 * k, hi, out);
                    return;
                }
            }
        }
    }
    let a = syntax::utf8(lo);
    let b = syntax::utf8(hi);
    let mut s = vec![];
    for i in 0..a.len() {
        s.push(Step {
            lo: a[i] as Int,
            hi: b[i] as Int,
            to: 0,
        });
    }
    out.push(s);
}

pub fn build(tree: &Node, groups: Int, most: Int) -> Result<Nfa, TooBig> {
    let mut b = Builder::new(most, false);
    let end = b.nfa.add(State {
        kind: MATCH,
        first: 0,
        count: 0,
    });
    let last = b.nfa.add(State {
        kind: SAVE,
        first: end,
        count: 1,
    });
    let body = b.part(tree, last)?;
    let start = b.nfa.add(State {
        kind: SAVE,
        first: body,
        count: 0,
    });
    let loop_ = b.nfa.add(State {
        kind: SPLIT,
        first: start,
        count: 0,
    });
    b.nfa.states[u(loop_)].count = b.step(&[Step {
        lo: 0,
        hi: 255,
        to: loop_,
    }]);
    let mut nfa = b.nfa;
    nfa.start = start;
    nfa.loop_ = if only_at_start(tree) { start } else { loop_ };
    nfa.groups = groups;
    // Each state has room for the places of all groups while `Matcher` runs.
    if nfa.states.n() * groups > most * 50 {
        return Err(TooBig);
    }
    Ok(nfa)
}

// The same pattern for a search that begins at the end of a match and looks for its start
pub fn build_back(tree: &Node, most: Int) -> Result<Nfa, TooBig> {
    let mut b = Builder::new(most, true);
    let end = b.nfa.add(State {
        kind: MATCH,
        first: 0,
        count: 0,
    });
    let start = b.part(tree, end)?;
    let mut nfa = b.nfa;
    nfa.start = start;
    nfa.loop_ = start;
    Ok(nfa)
}

// ---- where a match ends or starts, with one table lookup for each byte. The table is made while searching, one entry when it is
// first needed.

// What an entry of the table says, besides the next state
const UNKNOWN: Int = -1;
const DEAD: Int = -2;
const ASK: Int = -3; // depends on the characters around this place, and not only on two bytes: see `look_up`
const MATCHED: Int = -4; // a match ended before this byte. The next state's row begins at `MATCHED - entry`.

// The byte before, or behind for a search that goes backwards
const FIRST: Int = 0;
const NEWLINE: Int = 1;
const RETURN: Int = 2;
const WORD: Int = 3;
const OTHER: Int = 4;
const FOREIGN: Int = 5; // not ASCII
const OPEN: Int = 8; // is added in a state that is not followed up yet, see `settled`

pub const NONE: Int = -1;

// Places in a text, all multiples of `apart`, and the states of the automaton from which no match ends behind them. A search that found
// a match goes on for a longer one, and often in vain: for `.*;|a`, each `a` would take it through all of `aaaa`. Here it can stop where
// another search was before.
struct Dead {
    apart: Int, // a power of two
    width: Int, // one bit for each state, in so many numbers
    rows: HashMap<Int, Int>,
    bits: Vec<Int>,
    all: bool, // there is a row for each place, from the end of the text on, and it says all
    // Where this search went by. That counts only when it ends without another match.
    at: Vec<Int>,
    new: Vec<Int>,
}
impl Dead {
    fn new() -> Dead {
        Dead {
            apart: 64,
            width: 0,
            rows: HashMap::new(),
            bits: vec![],
            all: false,
            at: vec![],
            new: vec![],
        }
    }
    // The first of the places that is not before `i`
    fn next(&self, i: Int) -> Int {
        (i - 1 | self.apart - 1) + 1
    }
    // Whether no match can follow for any of `set`. If that is not known, they are noted.
    fn has(&mut self, at: Int, set: &[Int], states: Int) -> bool {
        self.width = states / 64 + 1;
        let row = if self.all {
            self.bits.n() - at / self.apart * self.width
        } else {
            self.rows.get(&at).copied().unwrap_or(-1)
        };
        if row >= 0
            && set
                .iter()
                .all(|s| self.bits[u(row + s / 64)] >> (s & 63) & 1 != 0)
        {
            return true;
        }
        if self.all {
            return false;
        }
        let first = self.new.n();
        self.at.push(at);
        for _ in 0..self.width {
            self.new.push(0);
        }
        for s in set {
            self.new[u(first + s / 64)] |= 1 << (s & 63);
        }
        false
    }
    fn forget(&mut self) {
        if !self.at.is_empty() {
            self.at.clear();
            self.new.clear();
        }
    }
    fn keep(&mut self) {
        for k in 0..self.at.n() {
            let at = self.at[u(k)];
            let mut row = self.rows.get(&at).copied().unwrap_or(-1);
            if row < 0 {
                row = self.bits.n();
                self.rows.insert(at, row);
                for _ in 0..self.width {
                    self.bits.push(0);
                }
            }
            for i in 0..self.width {
                self.bits[u(row + i)] |= self.new[u(k * self.width + i)];
            }
        }
        self.forget();
    }
}

// Finds out everything about a text at once, from its end to its start. For patterns with so many states that asking for one after the
// other takes too long, this keeps the time at text x pattern.
fn all_dead(n: &Nfa, text: &[u8]) -> Dead {
    let count = n.states.n();
    let mut d = Dead {
        all: true,
        width: count / 64 + 1,
        ..Dead::new()
    };
    // Up to 32 MB
    while text.n() / d.apart * d.width > 4000000 {
        d.apart *= 2;
    }
    // What leads to a state: `-1 - s` for the state `s` that needs no byte for it, or a step
    let mut from: Vec<Vec<Int>> = vec![vec![]; n.states.len()];
    let mut owner = vec![0; n.steps.len()];
    for s in 0..count {
        let x = n.states[u(s)];
        match x.kind {
            STEP => {
                for k in x.first..x.first + x.count {
                    owner[u(k)] = s;
                    from[u(n.steps[u(k)].to)].push(k);
                }
            }
            SPLIT => {
                from[u(x.first)].push(-1 - s);
                from[u(x.count)].push(-1 - s);
            }
            MATCH => (),
            _ => from[u(x.first)].push(-1 - s),
        }
    }
    let mut alive = vec![-1; n.states.len()]; // the last place where a match can follow
    let mut later: Vec<Int> = vec![]; // the states that are alive at the next place
    let mut i = text.n();
    while i > 0 {
        // The state 0 is the match.
        let mut now = vec![0];
        alive[0] = i;
        if i < text.n() {
            let c = text[u(i)] as Int;
            for t in &later {
                for &k in &from[u(*t)] {
                    if k >= 0
                        && n.steps[u(k)].lo <= c
                        && c <= n.steps[u(k)].hi
                        && alive[u(owner[u(k)])] != i
                    {
                        alive[u(owner[u(k)])] = i;
                        now.push(owner[u(k)]);
                    }
                }
            }
        }
        let mut k = 0;
        while k < now.len() {
            for e in &from[u(now[k])] {
                let s = -1 - e;
                if s >= 0
                    && alive[u(s)] != i
                    && (n.states[u(s)].kind != PLACE || n.holds(n.states[u(s)].count, text, i))
                {
                    alive[u(s)] = i;
                    now.push(s);
                }
            }
            k += 1;
        }
        if i % d.apart == 0 {
            let row = d.bits.n();
            for _ in 0..d.width {
                d.bits.push(-1);
            }
            for s in &now {
                d.bits[u(row + s / 64)] ^= 1 << (s & 63);
            }
        }
        later = now;
        i -= 1;
    }
    d
}

pub struct Dfa {
    classes: [u8; 256], // of each byte. Bytes of a class do the same everywhere.
    samples: Vec<Int>,  // one byte of each class, and -1 for the end of the text
    width: Int,
    table: Vec<i32>, // a row of `width` entries for each state: where the row of the next state begins, or one of the negative numbers above
    sets: Vec<Vec<Int>>,
    before: Vec<Int>,
    ids: HashMap<Str, Int>,
    starts: Vec<Int>,
    seen: Vec<Int>, // by state of the `Nfa`: the round in which it was added
    round: Int,
    asks: bool, // whether `follow` came to a place that depends on a character outside of ASCII
    around: Int, // what is around that place, once it is known: `before` and `after` of the `Nfa` in one number
    answers: HashMap<Int, Int>, // the entry for each number of an ASK and what was around it
    most: Int,
    held: Int, // how many numbers are in `sets`
    resets: Int,
    back: bool,     // goes backwards, and looks for the longest match
    remember: bool, // for many searches in one text
    dead: Dead,
    pub stop: Int, // the byte at which `quiet` ended
    near: bool,    // whether `find_line` found the last match soon
}
impl Dfa {
    pub fn new(n: &Nfa, back: bool) -> Dfa {
        let mut edge = vec![];
        for _ in 0..257 {
            edge.push(false);
        }
        for s in &n.steps {
            edge[u(s.lo)] = true;
            edge[u(s.hi + 1)] = true;
        }
        if n.places {
            for c in [10, 11, 13, 14, 48, 58, 65, 91, 95, 96, 97, 123, 128] {
                edge[c] = true;
            }
        }
        let mut classes = [0u8; 256];
        let mut samples = vec![0];
        for c in 0..256 {
            if c > 0 && edge[c] {
                samples.push(c as Int);
            }
            classes[c] = (samples.len() - 1) as u8;
        }
        samples.push(-1);
        let width = samples.n();
        let mut d = Dfa {
            classes,
            samples,
            width,
            table: vec![],
            sets: vec![],
            before: vec![],
            ids: HashMap::new(),
            starts: vec![-1, -1, -1, -1, -1, -1],
            seen: vec![0; n.states.len()],
            round: 0,
            asks: false,
            around: -1,
            answers: HashMap::new(),
            most: 4000,
            held: 0,
            resets: -1,
            back,
            remember: false,
            dead: Dead::new(),
            stop: -1,
            near: false,
        };
        d.reset();
        d
    }

    fn reset(&mut self) {
        self.table.clear();
        self.sets.clear();
        self.held = 0;
        self.resets += 1;
        self.before.clear();
        self.ids = HashMap::new();
        self.answers.clear();
        for i in 0..6 {
            self.starts[i] = -1;
        }
        // The state 0 is the one that leads nowhere.
        self.state(vec![], OTHER);
        for i in 0..self.width {
            self.table[u(i)] = DEAD as i32;
        }
    }

    fn state(&mut self, set: Vec<Int>, before: Int) -> Int {
        let mut key = vec![before as u8];
        for s in &set {
            key.push((s & 255) as u8);
            key.push((s >> 8 & 255) as u8);
            key.push((s >> 16) as u8);
        }
        if let Some(old) = self.ids.get(&key) {
            return *old;
        }
        let id = self.sets.n();
        self.held += set.n();
        self.sets.push(set);
        self.before.push(before);
        for _ in 0..self.width {
            self.table.push(UNKNOWN as i32);
        }
        self.ids.insert(key, id);
        id
    }

    // Adds what `from` leads to without a byte. Places stay in the list, or are decided now if `decide`.
    fn follow(
        &mut self,
        n: &Nfa,
        from: Int,
        out: &mut Vec<Int>,
        decide: bool,
        before: Int,
        next: Int,
    ) {
        let mut todo = vec![from];
        while let Some(mut s) = todo.pop() {
            while self.seen[u(s)] != self.round {
                self.seen[u(s)] = self.round;
                let x = n.states[u(s)];
                match x.kind {
                    SPLIT => {
                        todo.push(x.count);
                        s = x.first;
                    }
                    SAVE => s = x.first,
                    PLACE => {
                        if !decide {
                            out.push(s);
                            break;
                        }
                        let asks = x.count >= syntax::WORD + syntax::UNICODE
                            && (next > 127 || before == FOREIGN);
                        self.asks |= asks;
                        if !if asks {
                            fits_between(x.count, self.around / 3, self.around % 3)
                        } else if self.back {
                            holds_back(x.count, before, next)
                        } else {
                            holds(x.count, before, next)
                        } {
                            break;
                        }
                        s = x.first;
                    }
                    _ => {
                        out.push(s);
                        break;
                    }
                }
            }
        }
    }

    fn start(&mut self, n: &Nfa, before: Int, anchored: bool) -> Int {
        if self.starts[u(before)] >= 0 {
            return self.starts[u(before)];
        }
        let id = self.settled(n, vec![if anchored { n.start } else { n.loop_ }], before);
        self.starts[u(before)] = id;
        id
    }
    // The state for `todo`, where a search is after the byte `before`. If a place comes next, the state is `todo` itself: what follows is
    // looked up when the next byte is known, all in one go, because the order says which match comes first.
    fn settled(&mut self, n: &Nfa, todo: Vec<Int>, before: Int) -> Int {
        let mut set = vec![];
        self.round += 1;
        for s in &todo {
            self.follow(n, *s, &mut set, false, 0, 0);
        }
        if n.places && set.iter().any(|s| n.states[u(*s)].kind == PLACE) {
            return self.state(todo, before + OPEN);
        }
        self.state(set, OTHER)
    }

    // Finds out what one entry is.
    fn entry(&mut self, n: &Nfa, id: Int, class: Int) -> Int {
        let next = self.samples[u(class)];
        let before = self.before[u(id)];
        let mut set = self.sets[u(id)].clone();
        if before >= OPEN {
            self.asks = false;
            let mut decided = vec![];
            self.round += 1;
            for s in &set {
                self.follow(n, *s, &mut decided, true, before - OPEN, next);
            }
            if self.asks && self.around < 0 {
                self.table[u(id * self.width + class)] = ASK as i32;
                return ASK;
            }
            set = decided;
        }
        let mut out = vec![];
        let mut matched = false;
        self.round += 1;
        for s in &set {
            let x = n.states[u(*s)];
            if x.kind == MATCH {
                matched = true;
                if !self.back {
                    break;
                }
                continue;
            }
            for k in x.first..x.first + x.count {
                let step = n.steps[u(k)];
                if step.lo <= next && next <= step.hi {
                    if self.seen[u(step.to)] != self.round {
                        self.seen[u(step.to)] = self.round;
                        out.push(step.to);
                    }
                    break;
                }
            }
        }
        let to = if out.is_empty() {
            0
        } else {
            self.settled(n, out, kind_of(next))
        };
        let v = if matched {
            MATCHED - to * self.width
        } else if to == 0 {
            DEAD
        } else {
            to * self.width
        };
        if self.around < 0 {
            self.table[u(id * self.width + class)] = i32::try_from(v).unwrap();
        }
        v
    }

    // A few states can be as large as many small ones.
    fn is_full(&self) -> bool {
        self.sets.n() > self.most || self.held > 1000000
    }

    // What follows the state whose row begins at `row`, for a byte of this class. `i` is where that state is in the text.
    fn look_up(&mut self, n: &Nfa, row: Int, class: Int, text: &[u8], i: Int) -> Int {
        let mut id = row / self.width;
        let mut v = self.table[u(row + class)] as Int;
        if v == UNKNOWN {
            if self.is_full() {
                // Too many states: start again with an empty table that only has this one.
                let set = self.sets[u(id)].clone();
                let before = self.before[u(id)];
                self.reset();
                id = self.state(set, before);
            }
            v = self.entry(n, id, class);
        }
        if v != ASK {
            return v;
        }
        let around = n.before(text, i) * 3 + n.after(text, i);
        let key = (id * self.width + class) * 9 + around;
        if let Some(known) = self.answers.get(&key) {
            return *known;
        }
        self.around = around;
        v = self.entry(n, id, class);
        self.around = -1;
        self.answers.insert(key, v);
        v
    }

    // Where the first match from `from` on ends: the shortest one if `early`, and the one that `groups` would find otherwise. NONE if there
    // is none.
    pub fn find(&mut self, n: &Nfa, text: &[u8], from: Int, early: bool, anchored: bool) -> Int {
        if self.is_full() {
            self.reset();
        }
        let width = self.width;
        let mut state = self.start(
            n,
            if from == 0 {
                FIRST
            } else {
                kind_of(text[u(from - 1)] as Int)
            },
            anchored,
        ) * width;
        let mut last = NONE;
        let mut asked = -1; // the last place for which it looked into `dead`
        let mut i = from;
        let len = text.n();
        if self.remember && self.resets > 0 && !self.dead.all {
            self.dead = all_dead(n, text);
        }
        self.dead.forget();
        loop {
            let mut stop = if self.remember && last >= 0 {
                min(
                    len,
                    if i == asked {
                        i + self.dead.apart
                    } else {
                        self.dead.next(i)
                    },
                )
            } else {
                len
            };
            while i < stop {
                let next = self.table[u(state + self.classes[text[u(i)] as usize] as Int)] as Int;
                if next >= 0 {
                    state = next;
                } else {
                    if next >= MATCHED || early {
                        break;
                    }
                    // A match that may become longer, as after each letter for `\w+`
                    last = i;
                    state = MATCHED - next;
                    if self.remember {
                        self.dead.forget();
                        stop = min(len, self.dead.next(i + 1));
                    }
                }
                i += 1;
            }
            if i == stop && i < len {
                asked = i;
                let set = &self.sets[u(state / width)];
                if self.dead.has(i, set, n.states.n()) {
                    break;
                }
                continue;
            }
            let class = if i < len {
                self.classes[text[u(i)] as usize] as Int
            } else {
                width - 1
            };
            let next = self.look_up(n, state, class, text, i);
            state = next;
            if next <= MATCHED {
                last = i;
                if early {
                    return i;
                }
                self.dead.forget();
                state = MATCHED - next;
            }
            if state <= 0 || i >= len {
                break;
            }
            i += 1;
        }
        self.dead.keep();
        last
    }

    // `find` with `early`, for a pattern that never matches a newline and a `from` where a line starts. Where matches are rare, it reads four places
    // at once, because each step has to wait for the one before.
    pub fn find_line(&mut self, n: &Nfa, text: &[u8], from: Int) -> Int {
        let e = if self.near {
            self.find(n, text, from, true, false)
        } else {
            self.find_far(n, text, from)
        };
        self.near = e != NONE && e - from < LANE;
        e
    }
    fn find_far(&mut self, n: &Nfa, text: &[u8], from: Int) -> Int {
        let mut at = from;
        // First a little at one place, for texts with matches everywhere
        let mut ends = vec![line_after(text, at, min(lane(text, at), 256))];
        while ends[ends.len() - 1] >= 0 {
            if self.is_full() {
                self.reset();
            }
            let width = self.width;
            let first = self.start(n, if at == 0 { FIRST } else { NEWLINE }, false) * width;
            let other = self.start(n, NEWLINE, false) * width;
            let mut states = vec![first, other, other, other];
            let mut done = [0; 4];
            if ends.len() == 4 {
                let len = min(
                    min(ends[0] - at, ends[1] - ends[0]),
                    min(ends[2] - ends[1], ends[3] - ends[2]),
                );
                done = self.four(
                    n,
                    text.cut(at, at + len),
                    text.cut(ends[0], ends[0] + len),
                    text.cut(ends[1], ends[1] + len),
                    text.cut(ends[2], ends[2] + len),
                    &mut states,
                );
            }
            // The rest of each, in order
            for k in 0..ends.len() {
                let start = if k == 0 { at } else { ends[k - 1] };
                let v = self.quiet(n, text, start + done[k], ends[k], states[k]);
                if v >= 0 {
                    continue;
                }
                if v <= MATCHED {
                    return self.stop;
                }
                let before = bytes::rfind(text.cut(start, self.stop), 10);
                return self.find(
                    n,
                    text,
                    if let Some(before) = before {
                        start + before + 1
                    } else {
                        start
                    },
                    true,
                    false,
                );
            }
            at = ends[ends.len() - 1];
            let size = lane(text, at);
            let b = line_after(text, at, size);
            let c = line_after(text, b, size);
            let d = line_after(text, c, size);
            ends = vec![b, c, d, line_after(text, d, size)];
        }
        self.find(n, text, at, true, false)
    }
    // Reads four texts of the same length up to the first byte at which something else happens than going to the next state. Returns how far it
    // is in each.
    fn four(
        &mut self,
        n: &Nfa,
        a: &[u8],
        b: &[u8],
        c: &[u8],
        d: &[u8],
        states: &mut Vec<Int>,
    ) -> [Int; 4] {
        let mut state_a = states[0];
        let mut state_b = states[1];
        let mut state_c = states[2];
        let mut state_d = states[3];
        let mut i = 0;
        // 1 if it stopped between the two pairs: `a` and `b` are one byte further then.
        let mut more = 0;
        // One pair after the other, so that the processor has room for all of this in its registers.
        while i < a.n() {
            let entry_a = state_a.wrapping_add(self.classes[a[u(i)] as usize] as Int);
            let entry_b = state_b.wrapping_add(self.classes[b[u(i)] as usize] as Int);
            state_a = self.table[u(entry_a)] as Int;
            state_b = self.table[u(entry_b)] as Int;
            if state_a < 0 || state_b < 0 {
                state_a = self.next(n, entry_a);
                state_b = self.next(n, entry_b);
                if state_a < 0 || state_b < 0 {
                    // The states before this byte are where the rows of the table begin.
                    state_a = entry_a - entry_a % self.width;
                    state_b = entry_b - entry_b % self.width;
                    break;
                }
            }
            let entry_c = state_c.wrapping_add(self.classes[c[u(i)] as usize] as Int);
            let entry_d = state_d.wrapping_add(self.classes[d[u(i)] as usize] as Int);
            state_c = self.table[u(entry_c)] as Int;
            state_d = self.table[u(entry_d)] as Int;
            if state_c < 0 || state_d < 0 {
                state_c = self.next(n, entry_c);
                state_d = self.next(n, entry_d);
                if state_c < 0 || state_d < 0 {
                    state_c = entry_c - entry_c % self.width;
                    state_d = entry_d - entry_d % self.width;
                    more = 1;
                    break;
                }
            }
            i += 1;
        }
        *states = vec![state_a, state_b, state_c, state_d];
        [i + more, i + more, i, i]
    }
    // The same for one text. Returns what happened, or 0 at the end. `stop` says where.
    fn quiet(&mut self, n: &Nfa, text: &[u8], from: Int, to: Int, start: Int) -> Int {
        let mut state = start;
        for i in from..to {
            let entry = state.wrapping_add(self.classes[text[u(i)] as usize] as Int);
            state = self.table[u(entry)] as Int;
            if state < 0 {
                state = self.next(n, entry);
                if state < 0 {
                    self.stop = i;
                    return state;
                }
            }
        }
        0
    }
    // What the entry at this place of the table is, once it is known. If there are too many states, it stays unknown.
    #[cold]
    fn next(&mut self, n: &Nfa, i: Int) -> Int {
        let v = self.table[u(i)] as Int;
        if v == UNKNOWN && !self.is_full() {
            self.entry(n, i / self.width, i % self.width)
        } else {
            v
        }
    }

    // Where the longest match that ends at `end` starts, but not before `least`. NONE is as for `find`.
    pub fn find_back(&mut self, n: &Nfa, text: &[u8], end: Int, least: Int) -> Int {
        if self.is_full() {
            self.reset();
        }
        let width = self.width;
        let mut state = self.start(
            n,
            if end == text.n() {
                FIRST
            } else {
                kind_of(text[u(end)] as Int)
            },
            true,
        ) * width;
        let mut last = NONE;
        let mut i = end;
        loop {
            while i > least {
                let next =
                    self.table[u(state + self.classes[text[u(i - 1)] as usize] as Int)] as Int;
                if next > 0 {
                    state = next;
                } else {
                    if next >= MATCHED {
                        break;
                    }
                    last = i;
                    state = MATCHED - next;
                }
                i -= 1;
            }
            let class = if i > 0 {
                self.classes[text[u(i - 1)] as usize] as Int
            } else {
                width - 1
            };
            let next = self.look_up(n, state, class, text, i);
            state = next;
            if next <= MATCHED {
                last = i;
                state = MATCHED - next;
            }
            if state <= 0 || i <= least {
                break;
            }
            i -= 1;
        }
        last
    }
}

const LANE: Int = 1024; // how much `find_line` reads at each of its places, except near the end of the text

// This much near the place `i`: less than what is left for each of five, so that four fit. Short texts and the end of each are most of what
// there is in a folder. 0 if it is not worth it.
fn lane(text: &[u8], i: Int) -> Int {
    let n = (text.n() - i) / 5;
    if n < 96 {
        0
    } else {
        min(n, LANE)
    }
}
// Where the first line starts after the next `size` bytes, or -1 if that is not near
fn line_after(text: &[u8], i: Int, size: Int) -> Int {
    let from = i + size;
    if i < 0 || size == 0 || from >= text.n() {
        return -1;
    }
    let end = min(text.n(), from + 4 * size);
    match bytes::find(text.cut(from, end), 10) {
        Some(k) => from + k + 1,
        None => -1,
    }
}

fn kind_of(c: Int) -> Int {
    if c == 10 {
        NEWLINE
    } else if c == 13 {
        RETURN
    } else if c > 127 {
        FOREIGN
    } else if is_word(c) {
        WORD
    } else {
        OTHER
    }
}

// Whether a place is between these two. `next` is a byte, or -1 at the end.
fn holds(place: Int, before: Int, next: Int) -> bool {
    match place {
        syntax::START => before == FIRST,
        syntax::END => next < 0,
        syntax::LINE_START => before == FIRST || before == NEWLINE,
        syntax::LINE_END => next < 0 || next == 10,
        syntax::CRLF_START => {
            before == FIRST || before == NEWLINE || before == RETURN && next != 10
        }
        syntax::CRLF_END => next < 0 || next == 13 || next == 10 && before != RETURN,
        _ => fits(
            if place >= syntax::WORD + syntax::UNICODE {
                place - syntax::UNICODE
            } else {
                place
            },
            before == WORD,
            next >= 0 && is_word(next),
        ),
    }
}

// The same for a search that goes backwards: `after` is what `before` is there, and `next` is the byte in front.
fn holds_back(place: Int, after: Int, next: Int) -> bool {
    match place {
        syntax::START => next < 0,
        syntax::END => after == FIRST,
        syntax::LINE_START => next < 0 || next == 10,
        syntax::LINE_END => after == FIRST || after == NEWLINE,
        syntax::CRLF_START => next < 0 || next == 10 || next == 13 && after != NEWLINE,
        syntax::CRLF_END => after == FIRST || after == RETURN || after == NEWLINE && next != 13,
        _ => fits(
            if place >= syntax::WORD + syntax::UNICODE {
                place - syntax::UNICODE
            } else {
                place
            },
            next >= 0 && is_word(next),
            after == WORD,
        ),
    }
}

// ---- a match with all its groups. This follows every way through the automaton at once, which takes long but never blows up.

// The threads at one position, the ones that come first in the pattern first. `slots` has `width` numbers for each state.
struct Threads {
    order: Vec<Int>,
    place: Vec<Int>, // of each state in `order`
    slots: Vec<Int>,
}
impl Threads {
    fn new(states: Int, width: Int) -> Threads {
        Threads {
            order: vec![],
            place: vec![0; u(states)],
            slots: vec![-1; u(states * width)],
        }
    }
    fn has(&self, s: Int) -> bool {
        let p = self.place[u(s)];
        p < self.order.n() && self.order[u(p)] == s
    }
    fn add(&mut self, s: Int) {
        self.place[u(s)] = self.order.n();
        self.order.push(s);
    }
}

pub struct Matcher {
    now: Threads,
    next: Threads,
    width: Int,
    slots: Vec<Int>,
    remember: bool, // as in `Dfa`
    dead: Dead,
    behind: Int,    // how many bytes it went on after matches
    todo: Vec<Int>, // states to visit, or pairs that put a slot back: its old value and then -1 - its number
}
impl Matcher {
    pub fn new(n: &Nfa) -> Matcher {
        let width = n.groups * 2;
        Matcher {
            now: Threads::new(n.states.n(), width),
            next: Threads::new(n.states.n(), width),
            width,
            slots: vec![],
            remember: false,
            dead: Dead::new(),
            behind: 0,
            todo: vec![],
        }
    }

    // The slots of the first match from `from` on that ends at `end` or before: where each group starts and ends, or -1. Empty if there is
    // no match.
    pub fn find(&mut self, n: &Nfa, text: &[u8], from: Int, end: Int, anchored: bool) -> Vec<Int> {
        let mut found: Vec<Int> = vec![];
        if self.remember && self.behind > 10000 && !self.dead.all {
            self.dead = all_dead(n, text);
        }
        self.dead.forget();
        let width = self.width;
        self.now.order.clear();
        let mut i = from;
        loop {
            if self.now.order.is_empty() && (!found.is_empty() || anchored && i > from) {
                break;
            }
            if self.remember && !found.is_empty() {
                self.behind += 1;
                if i % self.dead.apart == 0 && self.dead.has(i, &self.now.order, n.states.n()) {
                    break;
                }
            }
            if found.is_empty() && (!anchored || i == from) {
                self.slots.clear();
                for _ in 0..width {
                    self.slots.push(-1);
                }
                self.follow(n, text, i, n.start, false);
            }
            self.next.order.clear();
            for q in 0..self.now.order.len() {
                let s = self.now.order[q];
                let state = n.states[u(s)];
                if state.kind == MATCH {
                    found.clear();
                    for k in 0..width {
                        found.push(self.now.slots[u(s * width + k)]);
                    }
                    self.dead.forget();
                    break;
                }
                if state.kind != STEP || i >= end {
                    continue;
                }
                let c = text[u(i)] as Int;
                for k in state.first..state.first + state.count {
                    let step = n.steps[u(k)];
                    if step.lo <= c && c <= step.hi {
                        self.slots.clear();
                        for x in 0..width {
                            self.slots.push(self.now.slots[u(s * width + x)]);
                        }
                        self.follow(n, text, i + 1, step.to, true);
                        break;
                    }
                }
            }
            if i >= end {
                break;
            }
            std::mem::swap(&mut self.now, &mut self.next);
            i += 1;
        }
        self.dead.keep();
        found
    }

    // Adds what can be reached from `start` without a byte, with the slots that are in `self.slots`.
    fn follow(&mut self, n: &Nfa, text: &[u8], i: Int, start: Int, later: bool) {
        self.todo.clear();
        self.todo.push(start);
        while let Some(mut s) = self.todo.pop() {
            if s < 0 {
                self.slots[u(-1 - s)] = self.todo.pop().unwrap_or(-1);
                continue;
            }
            loop {
                if if later {
                    self.next.has(s)
                } else {
                    self.now.has(s)
                } {
                    break;
                }
                if later {
                    self.next.add(s);
                } else {
                    self.now.add(s);
                }
                let state = n.states[u(s)];
                match state.kind {
                    SPLIT => {
                        self.todo.push(state.count);
                        s = state.first;
                    }
                    PLACE => {
                        if !n.holds(state.count, text, i) {
                            break;
                        }
                        s = state.first;
                    }
                    SAVE => {
                        if state.count < self.width {
                            self.todo.push(self.slots[u(state.count)]);
                            self.todo.push(-1 - state.count);
                            self.slots[u(state.count)] = i;
                        }
                        s = state.first;
                    }
                    _ => {
                        for k in 0..self.width {
                            let x = self.slots[u(k)];
                            if later {
                                self.next.slots[u(s * self.width + k)] = x;
                            } else {
                                self.now.slots[u(s * self.width + k)] = x;
                            }
                        }
                        break;
                    }
                }
            }
        }
    }
}
