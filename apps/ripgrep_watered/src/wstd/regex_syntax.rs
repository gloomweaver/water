// Reads a pattern into a tree. `std/regex_syntax.water`
use super::regex_sets::{self as ranges, Range};
use crate::rt::*;

pub const EMPTY: Int = 0;
pub const TEXT: Int = 1; // `text`
pub const SET: Int = 2; // one character of `set`, or one byte if `bytes`
pub const LOOK: Int = 3; // nothing, but only at certain places: `n` says which
pub const REPEAT: Int = 4; // `kids[0]`, from `least` to `most` times. `most` is -1 if there is no limit.
pub const GROUP: Int = 5; // `kids[0]`, remembered as group `n`
pub const ALL: Int = 6; // one after the other
pub const ANY: Int = 7; // one of them, the first that fits

pub const START: Int = 0;
pub const END: Int = 1;
pub const LINE_START: Int = 2;
pub const LINE_END: Int = 3;
pub const CRLF_START: Int = 4;
pub const CRLF_END: Int = 5;
// These are for ASCII, and 8 more is the same for Unicode.
pub const WORD: Int = 6;
pub const NOT_WORD: Int = 7;
pub const WORD_START: Int = 8;
pub const WORD_END: Int = 9;
pub const WORD_START_HALF: Int = 10;
pub const WORD_END_HALF: Int = 11;
pub const UNICODE: Int = 8;

#[derive(Clone)]
pub struct Node {
    pub kind: Int,
    pub text: Str,
    pub set: Vec<Range>,
    pub bytes: bool,
    pub n: Int,
    pub least: Int,
    pub most: Int,
    pub greedy: bool,
    pub kids: Vec<Node>,
}
fn node(kind: Int) -> Node {
    Node {
        kind,
        text: vec![],
        set: vec![],
        bytes: false,
        n: 0,
        least: 0,
        most: -1,
        greedy: true,
        kids: vec![],
    }
}

// `at` counts characters.
#[derive(Debug)]
pub struct Bad {
    pub msg: String,
    pub at: Int,
}
fn bad<T>(msg: &str, at: Int) -> Result<T, Bad> {
    Err(Bad {
        msg: msg.to_string(),
        at,
    })
}

#[derive(Clone, Copy)]
pub struct Flags {
    pub case: bool,
    pub lines: bool,
    pub dot_all: bool,
    pub swap: bool,
    pub unicode: bool, // whether the pattern is about characters, and not bytes
    pub wide: bool,    // whether `\w`, `\d`, `\s` and `\b` mean all of Unicode
    pub spaced: bool,
    pub crlf: bool,
}
impl Default for Flags {
    fn default() -> Flags {
        Flags {
            case: false,
            lines: false,
            dot_all: false,
            swap: false,
            unicode: true,
            wide: false,
            spaced: false,
            crlf: false,
        }
    }
}

pub struct Pattern {
    pub tree: Node,
    pub names: Vec<Str>, // of the groups. The first is the whole match, and those without a name have "".
}

const END_OF_TEXT: Int = -1;

fn is_digit(c: Int) -> bool {
    c >= 48 && c <= 57
}
fn is_letter(c: Int) -> bool {
    c | 32 >= 97 && c | 32 <= 122
}
pub fn hex_digit(c: Int) -> Int {
    if is_digit(c) {
        return c - 48;
    }
    if c | 32 >= 97 && c | 32 <= 102 {
        return (c | 32) - 87;
    }
    -1
}
// Punctuation, which may have a backslash whether or not it means something
pub fn is_mark(c: Int) -> bool {
    c >= 33 && c < 127 && !is_digit(c) && !is_letter(c) && c != 60 && c != 62
}

// The characters of a text, or None if it is not UTF-8
pub fn chars(s: &[u8]) -> Option<Vec<Int>> {
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
        let c = char_at(s, i);
        if c < 0 {
            return None;
        }
        out.push(c);
        i += size_of(c);
    }
    Some(out)
}
// The character that begins at `i`, or -1 if none does
pub fn char_at(s: &[u8], i: Int) -> Int {
    let c = s[u(i)] as Int;
    let n = if c < 0x80 {
        1
    } else if c >= 0xc2 && c < 0xe0 {
        2
    } else if c >= 0xe0 && c < 0xf0 {
        3
    } else if c >= 0xf0 && c < 0xf5 {
        4
    } else {
        0
    };
    if n == 0 || i + n > s.n() {
        return -1;
    }
    let mut x = if n == 1 { c } else { c & (0x7f >> n) };
    for k in 1..n {
        let d = s[u(i + k)] as Int;
        if d & 0xc0 != 0x80 {
            return -1;
        }
        x = x << 6 | d & 0x3f;
    }
    if n != size_of(x) || x >= 0xd800 && x < 0xe000 || x > ranges::MAX {
        -1
    } else {
        x
    }
}
// How many bytes it has
pub fn size_of(c: Int) -> Int {
    if c < 0x80 {
        1
    } else if c < 0x800 {
        2
    } else if c < 0x10000 {
        3
    } else {
        4
    }
}

pub fn utf8(c: Int) -> Str {
    let mut b = vec![];
    if c < 0x80 {
        b.push(c as u8);
    } else if c < 0x800 {
        b.push((0xc0 | c >> 6) as u8);
        b.push((0x80 | c & 0x3f) as u8);
    } else if c < 0x10000 {
        b.push((0xe0 | c >> 12) as u8);
        b.push((0x80 | c >> 6 & 0x3f) as u8);
        b.push((0x80 | c & 0x3f) as u8);
    } else {
        b.push((0xf0 | c >> 18) as u8);
        b.push((0x80 | c >> 12 & 0x3f) as u8);
        b.push((0x80 | c >> 6 & 0x3f) as u8);
        b.push((0x80 | c & 0x3f) as u8);
    }
    b
}
pub fn byte(c: Int) -> Str {
    vec![c as u8]
}

pub fn all_of(mut kids: Vec<Node>) -> Node {
    if kids.len() == 1 {
        return kids.pop().unwrap();
    }
    // Neighbouring texts become one.
    let mut out: Vec<Node> = vec![];
    for k in kids {
        let n = out.len();
        if k.kind == TEXT && n > 0 && out[n - 1].kind == TEXT {
            out[n - 1].text.extend_from_slice(&k.text);
        } else if k.kind == ALL {
            out.extend(k.kids);
        } else if k.kind != EMPTY {
            out.push(k);
        }
    }
    if out.is_empty() {
        return node(EMPTY);
    }
    if out.len() == 1 {
        out.pop().unwrap()
    } else {
        Node {
            kids: out,
            ..node(ALL)
        }
    }
}
fn any_of(mut kids: Vec<Node>) -> Node {
    if kids.len() == 1 {
        kids.pop().unwrap()
    } else {
        Node { kids, ..node(ANY) }
    }
}
fn text(s: Str) -> Node {
    Node {
        text: s,
        ..node(TEXT)
    }
}
pub fn set(rs: Vec<Range>, bytes: bool) -> Node {
    Node {
        set: rs,
        bytes,
        ..node(SET)
    }
}
pub fn look(n: Int) -> Node {
    Node { n, ..node(LOOK) }
}

const NEST: Int = 250;

// A group that is not closed yet
struct Open {
    from: Int,
    n: Int,           // its number, if it has one
    flags: Flags,     // those before it
    ways: Vec<Node>,  // what stood before each `|`
    items: Vec<Node>, // after the last `|`
    tall: Int,
}
impl Open {
    fn new(from: Int, flags: Flags) -> Open {
        Open {
            from,
            n: -1,
            flags,
            ways: vec![],
            items: vec![],
            tall: 0,
        }
    }
    fn add(&mut self, one: Node, tall: Int) {
        self.items.push(one);
        self.tall = max(self.tall, tall);
    }
    fn end_way(&mut self) {
        self.ways.push(all_of(std::mem::take(&mut self.items)));
    }
}

struct Reader {
    src: Vec<Int>,
    at: Int,
    flags: Flags,
    names: Vec<Str>,
    depth: Int,
    tall: Int, // how deeply the last item is nested
}
impl Reader {
    fn peek(&self, k: Int) -> Int {
        if self.at + k < self.src.n() {
            self.src[u(self.at + k)]
        } else {
            END_OF_TEXT
        }
    }
    fn here(&self) -> Int {
        self.peek(0)
    }
    fn next(&mut self) -> Int {
        let c = self.here();
        self.at += 1;
        c
    }
    // Takes `s` if it is next.
    fn eat(&mut self, s: &str) -> bool {
        let s = s.as_bytes();
        for i in 0..s.n() {
            if self.peek(i) != s[u(i)] as Int {
                return false;
            }
        }
        self.at += s.n();
        true
    }
    fn blanks(&mut self) {
        while self.flags.spaced {
            let c = self.here();
            if c == 35 {
                while self.here() != 10 && self.here() != END_OF_TEXT {
                    self.at += 1;
                }
            } else if c == 32
                || c >= 9 && c <= 13
                || c == 0x85
                || c == 0x200e
                || c == 0x200f
                || c == 0x2028
                || c == 0x2029
            {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    // The whole pattern. The groups that are still open are in a list, and not in calls, because the stack of a task is small.
    fn choices(&mut self) -> Result<Node, Bad> {
        let mut open: Vec<Open> = vec![];
        let mut cur = Open::new(0, self.flags);
        self.depth += 1;
        loop {
            self.blanks();
            let c = self.here();
            let from = self.at;
            if c == 124 {
                self.at += 1;
                cur.end_way();
            } else if c == 40 {
                self.at += 1;
                let mut inner = Open::new(from, self.flags);
                if self.group(&mut inner)? {
                    open.push(cur);
                    cur = inner;
                    self.depth += 1;
                    if self.depth > NEST {
                        return self.too_deep();
                    }
                } else {
                    self.tall = 0;
                    let one = self.repeats(node(EMPTY))?;
                    cur.add(one, self.tall);
                }
            } else if c == END_OF_TEXT || c == 41 {
                cur.end_way();
                let inner = any_of(cur.ways);
                let Some(outer) = open.pop() else {
                    return Ok(inner);
                };
                if c == END_OF_TEXT {
                    return bad("unclosed group", cur.from);
                }
                self.at += 1;
                self.flags = cur.flags;
                self.depth -= 1;
                self.tall = cur.tall + 1;
                if self.tall > NEST {
                    return self.too_deep();
                }
                let one = if cur.n < 0 {
                    inner
                } else {
                    Node {
                        n: cur.n,
                        kids: vec![inner],
                        ..node(GROUP)
                    }
                };
                let item = self.repeats(one)?;
                cur = outer;
                cur.add(item, self.tall);
            } else if c == 42 || c == 43 || c == 63 || c == 123 {
                return bad("repetition operator missing expression", self.at);
            } else {
                let one = self.atom()?;
                self.tall = 0;
                let item = self.repeats(one)?;
                cur.add(item, self.tall);
            }
        }
    }
    fn too_deep<T>(&self) -> Result<T, Bad> {
        bad("exceeds the nest limit of 250", self.at)
    }

    fn repeats(&mut self, one: Node) -> Result<Node, Bad> {
        let mut it = one;
        loop {
            self.blanks();
            let from = self.at;
            let c = self.here();
            let mut least = 0;
            let mut most = -1;
            if c == 42 {
                self.at += 1;
            } else if c == 43 {
                self.at += 1;
                least = 1;
            } else if c == 63 {
                self.at += 1;
                most = 1;
            } else if c == 123 {
                self.at += 1;
                self.blanks();
                if self.here() == END_OF_TEXT {
                    return bad("unclosed counted repetition", from);
                }
                let a = self.number();
                self.blanks();
                if a == -1 {
                    return bad("repetition quantifier expects a valid decimal", self.at);
                }
                least = a;
                most = a;
                if self.eat(",") {
                    self.blanks();
                    most = self.number();
                    self.blanks();
                }
                if !self.eat("}") {
                    return bad("unclosed counted repetition", from);
                }
                if most != -1 && most < least {
                    return bad(
                        "invalid repetition count range, the start must be <= the end",
                        from,
                    );
                }
                if least > 100000 || most > 100000 {
                    return bad("the repetition count is too large", from);
                }
            } else {
                break;
            }
            self.blanks();
            let lazy = self.eat("?");
            self.tall += 1;
            if self.tall > NEST {
                return self.too_deep();
            }
            it = Node {
                least,
                most,
                greedy: lazy == self.flags.swap,
                kids: vec![it],
                ..node(REPEAT)
            };
        }
        Ok(it)
    }
    fn number(&mut self) -> Int {
        if !is_digit(self.here()) {
            return -1;
        }
        let mut n = 0;
        while is_digit(self.here()) {
            n = min(n * 10 + self.next() - 48, 1000000000);
        }
        n
    }

    // One item. Flags such as `(?i)`, which only change what follows, are an empty one.
    fn atom(&mut self) -> Result<Node, Bad> {
        let from = self.at;
        let c = self.next();
        Ok(match c {
            46 => {
                let f = self.flags;
                let mut not_ = if f.dot_all { vec![] } else { ranges::one(10) };
                if f.crlf && !f.dot_all {
                    not_.push(Range { lo: 13, hi: 13 });
                }
                set(
                    ranges::negate(&not_, if f.unicode { ranges::MAX } else { 255 }),
                    !f.unicode,
                )
            }
            94 => look(if !self.flags.lines {
                START
            } else if self.flags.crlf {
                CRLF_START
            } else {
                LINE_START
            }),
            36 => look(if !self.flags.lines {
                END
            } else if self.flags.crlf {
                CRLF_END
            } else {
                LINE_END
            }),
            91 => {
                let s = self.class(from)?;
                set(s, !self.flags.unicode)
            }
            92 => self.escape(from)?,
            _ => self.letter(c),
        })
    }
    // A character that stands for itself
    fn letter(&self, c: Int) -> Node {
        if self.flags.case {
            let s = ranges::fold(&ranges::one(c), self.flags.unicode);
            // `Š` and `š` are next to each other, so they are one range.
            if s.len() > 1 || s[0].lo != s[0].hi {
                return set(s, !self.flags.unicode);
            }
        }
        text(utf8(c))
    }

    // After the `(` of a group. False if it only changes flags, as in `(?i)`.
    fn group(&mut self, g: &mut Open) -> Result<bool, Bad> {
        let from = g.from;
        g.n = self.names.n();
        if !self.eat("?") {
            self.names.push(vec![]);
            return Ok(true);
        }
        let a = self.here();
        let b = self.peek(1);
        if a == 61 || a == 33 || a == 60 && (b == 61 || b == 33) {
            return bad(
                "look-around, including look-ahead and look-behind, is not supported",
                from,
            );
        }
        if a == 60 || a == 80 && b == 60 {
            self.at += if a == 80 { 2 } else { 1 };
            let name = self.name()?;
            self.names.push(name);
            return Ok(true);
        }
        g.n = -1;
        Ok(!self.change_flags(from)?)
    }
    fn name(&mut self) -> Result<Str, Bad> {
        let mut name = vec![];
        let from = self.at;
        while self.here() != 62 {
            let c = self.here();
            if c == END_OF_TEXT {
                return bad("unclosed capture group name", from);
            }
            let good = is_letter(c)
                || c == 95
                || c > 127
                || !name.is_empty() && (is_digit(c) || c == 46 || c == 91 || c == 93);
            if !good {
                return bad("invalid capture group character", self.at);
            }
            name.extend(utf8(c));
            self.at += 1;
        }
        self.at += 1;
        if name.is_empty() {
            return bad("empty capture group name", from);
        }
        if self.names.contains(&name) {
            return bad("duplicate capture group name", from);
        }
        Ok(name)
    }
    // Whether that was all, as in `(?i)`, and not `(?i:`
    fn change_flags(&mut self, from: Int) -> Result<bool, Bad> {
        let mut on = true;
        let mut count = 0;
        loop {
            let at = self.at;
            let c = self.next();
            count += 1;
            match c {
                105 => self.flags.case = on,
                109 => self.flags.lines = on,
                115 => self.flags.dot_all = on,
                85 => self.flags.swap = on,
                117 => {
                    self.flags.unicode = on;
                    self.flags.wide = on;
                }
                120 => self.flags.spaced = on,
                82 => self.flags.crlf = on,
                45 => {
                    if !on {
                        return bad("flag negation operator repeated", at);
                    }
                    if self.here() == 41 || self.here() == 58 {
                        return bad("dangling flag negation operator", at);
                    }
                    on = false;
                }
                41 => {
                    if count == 1 {
                        return bad("repetition operator missing expression", from);
                    }
                    return Ok(true);
                }
                58 => return Ok(false),
                END_OF_TEXT => return bad("unclosed group", from),
                _ => return bad("unrecognized flag", at),
            }
        }
    }

    // After a backslash
    fn escape(&mut self, from: Int) -> Result<Node, Bad> {
        let c = self.here();
        if c == END_OF_TEXT {
            return bad(
                "incomplete escape sequence, reached end of pattern prematurely",
                from,
            );
        }
        let more = if self.flags.wide { UNICODE } else { 0 };
        self.at += 1;
        Ok(match c {
            65 => look(START),
            122 => look(END),
            66 => look(NOT_WORD + more),
            60 => look(WORD_START + more),
            62 => look(WORD_END + more),
            98 => {
                let n = if self.eat("{start}") {
                    WORD_START
                } else if self.eat("{end}") {
                    WORD_END
                } else if self.eat("{start-half}") {
                    WORD_START_HALF
                } else if self.eat("{end-half}") {
                    WORD_END_HALF
                } else {
                    WORD
                };
                if n == WORD && self.here() == 123 && is_letter(self.peek(1)) {
                    return bad("special word boundary assertion is either unclosed or contains an invalid character", from);
                }
                look(n + more)
            }
            _ => {
                let s = self.class_escape(c, from)?;
                if let Some(s) = s {
                    return Ok(set(s, !self.flags.unicode));
                }
                let x = self.char_escape(c, from)?;
                if x.byte && !self.flags.unicode && x.c > 127 {
                    return Ok(text(byte(x.c)));
                }
                self.letter(x.c)
            }
        })
    }
    // `\d` and others that stand for a set, if `c` is one of them
    fn class_escape(&mut self, c: Int, from: Int) -> Result<Option<Vec<Range>>, Bad> {
        let low = c | 32;
        let mut s;
        if low == 100 || low == 115 || low == 119 {
            if self.flags.wide {
                s = ranges::table(if low == 100 {
                    b"gc=decimalnumber"
                } else if low == 115 {
                    b"p=whitespace"
                } else {
                    b"word"
                })
                .unwrap_or_default();
            } else {
                s = named_class(if low == 100 {
                    b"digit"
                } else if low == 115 {
                    b"space"
                } else {
                    b"word"
                })
                .unwrap_or_default();
            }
        } else if low == 112 {
            if !self.flags.unicode {
                return bad("Unicode not allowed here", from);
            }
            let mut not_ = false;
            let mut name = vec![];
            if self.eat("{") {
                not_ = self.eat("^");
                while self.here() != 125 {
                    if self.here() == END_OF_TEXT {
                        return bad("unclosed Unicode class", from);
                    }
                    name.extend(utf8(self.next()));
                }
                self.at += 1;
                if let Some(k) = name.find(b"!=") {
                    not_ = !not_;
                    name.remove(u(k));
                }
            } else {
                if self.here() == END_OF_TEXT {
                    return bad("invalid Unicode character class", from);
                }
                name = utf8(self.next());
            }
            let Some(found) = ranges::property(&name) else {
                return bad("Unicode property not found", from);
            };
            s = if self.flags.case {
                ranges::fold(&found, true)
            } else {
                found
            };
            if not_ {
                s = ranges::negate(&s, ranges::MAX);
            }
        } else {
            return Ok(None);
        }
        Ok(Some(if c == low {
            s
        } else {
            ranges::negate(&s, self.most())
        }))
    }
    fn most(&self) -> Int {
        if self.flags.unicode {
            ranges::MAX
        } else {
            255
        }
    }

    // An escape for one character. The backslash and `c` are behind us.
    fn char_escape(&mut self, c: Int, from: Int) -> Result<Letter, Bad> {
        Ok(match c {
            110 => plain(10),
            114 => plain(13),
            116 => plain(9),
            97 => plain(7),
            102 => plain(12),
            118 => plain(11),
            120 | 117 | 85 => {
                if self.eat("{") {
                    let mut n = 0;
                    let at = self.at;
                    while self.here() != 125 {
                        let d = hex_digit(self.here());
                        if d < 0 {
                            return self.no_hex();
                        }
                        n = min(n * 16 + d, ranges::MAX + 1);
                        self.at += 1;
                    }
                    if self.at == at {
                        return bad("hexadecimal literal empty", at);
                    }
                    self.at += 1;
                    return scalar(n, false, from);
                }
                let digits = if c == 120 {
                    2
                } else if c == 117 {
                    4
                } else {
                    8
                };
                let mut n = 0;
                for _ in 0..digits {
                    let d = hex_digit(self.here());
                    if d < 0 {
                        return self.no_hex();
                    }
                    n = n * 16 + d;
                    self.at += 1;
                }
                return scalar(n, c == 120, from);
            }
            _ => {
                if is_digit(c) {
                    return bad("backreferences are not supported", from);
                }
                if !is_mark(c) && !(c == 32 && self.flags.spaced) && c != 32 {
                    return bad("unrecognized escape sequence", from);
                }
                plain(c)
            }
        })
    }
    fn no_hex(&self) -> Result<Letter, Bad> {
        bad(
            if self.here() == END_OF_TEXT {
                "incomplete escape sequence, reached end of pattern prematurely"
            } else {
                "invalid hexadecimal digit"
            },
            self.at,
        )
    }

    // After `[`
    fn class(&mut self, from: Int) -> Result<Vec<Range>, Bad> {
        self.depth += 1;
        if self.depth > NEST {
            return self.too_deep();
        }
        let not_ = self.eat("^");
        let mut sum: Vec<Range> = vec![];
        let mut left: Vec<Range> = vec![]; // what stands before `op`
        let mut op = 0;
        let mut first = true;
        loop {
            self.blanks();
            let c = self.here();
            if c == END_OF_TEXT {
                return bad("unclosed character class", from);
            }
            if c == 93 && !first {
                self.at += 1;
                break;
            }
            first = false;
            if c == self.peek(1) && (c == 38 || c == 45 && self.peek(2) != 93 || c == 126) {
                left = combine(left, sum, op);
                sum = vec![];
                op = c;
                self.at += 2;
                continue;
            }
            let at = self.at;
            self.at += 1;
            if c == 91 {
                let named = self.named()?;
                sum.extend(match named {
                    Some(s) => s,
                    None => self.class(at)?,
                });
                continue;
            }
            let mut lo = plain(c);
            if c == 92 {
                let e = self.here();
                if e == END_OF_TEXT {
                    return bad("unclosed character class", from);
                }
                self.at += 1;
                if let Some(s) = self.class_escape(e, at)? {
                    sum.extend(s);
                    continue;
                }
                lo = self.char_escape(e, at)?;
            }
            self.blanks();
            let mut hi = lo;
            if self.here() == 45 && self.peek(1) != 93 && self.peek(1) != 45 {
                self.at += 1;
                self.blanks();
                let at2 = self.at;
                let d = self.next();
                if d == END_OF_TEXT {
                    return bad("unclosed character class", from);
                }
                hi = plain(d);
                if d == 92 {
                    let e = self.next();
                    hi = self.char_escape(e, at2)?;
                }
                if hi.c < lo.c {
                    return bad(
                        "invalid character class range, the start must be <= the end",
                        at,
                    );
                }
            }
            if !self.flags.unicode && hi.c > 127 && !hi.byte {
                return bad("Unicode not allowed here", at);
            }
            let r = vec![Range { lo: lo.c, hi: hi.c }];
            sum.extend(if self.flags.case {
                ranges::fold(&r, self.flags.unicode)
            } else {
                r
            });
        }
        self.depth -= 1;
        let all = combine(left, sum, op);
        Ok(if not_ {
            ranges::negate(&all, self.most())
        } else {
            all
        })
    }
    // `[:alpha:]`, after its first `[`
    fn named(&mut self) -> Result<Option<Vec<Range>>, Bad> {
        let from = self.at;
        if !self.eat(":") {
            return Ok(None);
        }
        let not_ = self.eat("^");
        let mut name = vec![];
        while is_letter(self.here()) {
            name.extend(byte(self.next()));
        }
        let s = if self.eat(":]") {
            named_class(&name).unwrap_or_default()
        } else {
            vec![]
        };
        if s.is_empty() {
            self.at = from;
            return Ok(None);
        }
        let all = if self.flags.case {
            ranges::fold(&s, self.flags.unicode)
        } else {
            s
        };
        Ok(Some(if not_ {
            ranges::negate(&all, self.most())
        } else {
            all
        }))
    }
}

// `byte` is set for `\xNN`, which stands for one byte where Unicode is off.
#[derive(Clone, Copy)]
struct Letter {
    c: Int,
    byte: bool,
}
fn plain(c: Int) -> Letter {
    Letter { c, byte: false }
}

fn scalar(n: Int, byte: bool, from: Int) -> Result<Letter, Bad> {
    if n > ranges::MAX || n >= 0xd800 && n < 0xe000 {
        return bad("hexadecimal literal is not a Unicode scalar value", from);
    }
    Ok(Letter { c: n, byte })
}

fn combine(left: Vec<Range>, right: Vec<Range>, op: Int) -> Vec<Range> {
    let r = ranges::tidy(right);
    match op {
        38 => ranges::both(&left, &r),
        45 => ranges::without(&left, &r),
        126 => {
            let shared = ranges::both(&left, &r);
            let mut all = left;
            all.extend(r);
            ranges::without(&ranges::tidy(all), &shared)
        }
        _ => r,
    }
}

fn named_class(name: &[u8]) -> Option<Vec<Range>> {
    let pairs: &[u8] = match name {
        b"alnum" => b"09AZaz",
        b"alpha" => b"AZaz",
        b"ascii" => b"\0\x7f",
        b"blank" => b"\t\t  ",
        b"cntrl" => b"\0\x1f\x7f\x7f",
        b"digit" => b"09",
        b"graph" => b"!~",
        b"lower" => b"az",
        b"print" => b" ~",
        b"punct" => b"!/:@[`{~",
        b"space" => b"\t\r  ",
        b"upper" => b"AZ",
        b"word" => b"09AZ__az",
        b"xdigit" => b"09AFaf",
        _ => b"",
    };
    if pairs.is_empty() {
        return None;
    }
    let mut out = vec![];
    for i in 0..pairs.len() / 2 {
        out.push(Range {
            lo: pairs[i * 2] as Int,
            hi: pairs[i * 2 + 1] as Int,
        });
    }
    Some(out)
}

pub fn read(pattern: &[u8], flags: Flags) -> Result<Pattern, Bad> {
    let Some(src) = chars(pattern) else {
        return bad("the pattern is not valid UTF-8", 0);
    };
    let mut r = Reader {
        src,
        at: 0,
        flags,
        names: vec![vec![]],
        depth: 0,
        tall: 0,
    };
    let tree = r.choices()?;
    if r.at < r.src.n() {
        return bad("unopened group", r.at);
    }
    Ok(Pattern {
        tree,
        names: r.names,
    })
}

// The tree without the byte or character `c`: sets lose it, and a text with it is an error.
pub fn never(n: &Node, c: Int) -> Result<Node, Bad> {
    let mut out = n.clone();
    if n.kind == TEXT && n.text.has(&byte(c)) {
        let name = if c == 10 {
            "\\n"
        } else if c == 13 {
            "\\r"
        } else {
            "\\0"
        };
        return bad(
            &format!("the literal \"{name}\" is not allowed in a regex"),
            -1,
        );
    }
    if n.kind == SET && ranges::has(&n.set, c) {
        out.set = ranges::without(&n.set, &ranges::one(c));
    }
    for i in 0..n.kids.len() {
        out.kids[i] = never(&n.kids[i], c)?;
    }
    Ok(out)
}
