// File name patterns: `*.rs`, `src/**/*.[ch]`, `{a,b}?`. `src/glob.water`
use crate::rt::*;

const BYTE: Int = 0;
const ONE: Int = 1; // `?`: any byte but `/`
const STAR: Int = 2; // any number of them
const DIRS_BEFORE: Int = 3; // `**/` at the start
const DIRS_BETWEEN: Int = 4; // `/**/`
const DIRS_AFTER: Int = 5; // `/**` at the end
const CLASS: Int = 6;
const CHOICE: Int = 7;

#[derive(Clone, Default)]
struct Token {
    kind: Int,
    c: Int,
    pairs: Vec<Int>, // from, to, from, to
    not: bool,
    options: Vec<Vec<Token>>,
}
fn token(kind: Int) -> Token {
    Token {
        kind,
        ..Token::default()
    }
}
fn byte(c: Int) -> Token {
    Token {
        kind: BYTE,
        c,
        ..Token::default()
    }
}

pub struct BadGlob {
    pub msg: Str,
}
fn bad<T>(msg: Str) -> Result<T, BadGlob> {
    Err(BadGlob { msg })
}

// How to compare, the quick ways first
const NAME: Int = 0; // the whole text
const ENDING: Int = 1; // what the name ends with
const PART: Int = 2; // what the name has somewhere
const TOKENS: Int = 3;

#[derive(Default)]
pub struct Glob {
    how: Int,
    text: Str, // for TOKENS, what it starts with
    tokens: Vec<Token>,
    case: bool,
    slash: bool, // whether `*` and `?` may be a `/`
}
impl Glob {
    pub fn fits(&self, s: &[u8]) -> bool {
        let low;
        let t = if self.case {
            low = s.lower();
            &low
        } else {
            s
        };
        match self.how {
            NAME => t == self.text,
            ENDING => t.ends_with(&self.text),
            PART => t.has(&self.text),
            _ => {
                t.starts_with(&self.text)
                    && fit(&self.tokens, self.text.n(), t, self.text.n(), self.slash)
            }
        }
    }
}

fn fit(ts: &[Token], from: Int, s: &[u8], at: Int, slash: bool) -> bool {
    let mut t = from;
    let mut i = at;
    while t < ts.n() {
        let x = &ts[u(t)];
        let more = i < s.n();
        match x.kind {
            BYTE => {
                if !more || s[u(i)] as Int != x.c {
                    return false;
                }
                i += 1;
            }
            ONE => {
                if !more || s[u(i)] == 47 && !slash {
                    return false;
                }
                i += 1;
            }
            CLASS => {
                if !more || s[u(i)] == 47 && !slash {
                    return false;
                }
                let c = s[u(i)] as Int;
                let mut hit = false;
                for k in 0..x.pairs.len() / 2 {
                    hit = hit || x.pairs[k * 2] <= c && c <= x.pairs[k * 2 + 1];
                }
                if hit == x.not {
                    return false;
                }
                i += 1;
            }
            STAR => loop {
                if fit(ts, t + 1, s, i, slash) {
                    return true;
                }
                if i >= s.n() || s[u(i)] == 47 && !slash {
                    return false;
                }
                i += 1;
            },
            DIRS_BEFORE => {
                if fit(ts, t + 1, s, i, slash) {
                    return true;
                }
                while i < s.n() {
                    i += 1;
                    if s[u(i - 1)] == 47 && fit(ts, t + 1, s, i, slash) {
                        return true;
                    }
                }
                return false;
            }
            DIRS_BETWEEN => {
                if !more || s[u(i)] != 47 {
                    return false;
                }
                while i < s.n() {
                    i += 1;
                    if s[u(i - 1)] == 47 && fit(ts, t + 1, s, i, slash) {
                        return true;
                    }
                }
                return false;
            }
            DIRS_AFTER => return more && s[u(i)] == 47,
            _ => {
                for o in &x.options {
                    let mut all = o.clone();
                    for k in t + 1..ts.n() {
                        all.push(ts[u(k)].clone());
                    }
                    if fit(&all, 0, s, i, slash) {
                        return true;
                    }
                }
                return false;
            }
        }
        t += 1;
    }
    i == s.n()
}

struct Reader<'a> {
    s: &'a [u8],
    i: Int,
    loose: bool, // whether a `[` without its `]` stands for itself
}
impl Reader<'_> {
    fn peek(&self) -> Int {
        if self.i < self.s.n() {
            self.s[u(self.i)] as Int
        } else {
            -1
        }
    }
    // Until the end, or `,` or a closing brace inside of `{ }`
    fn tokens(&mut self, depth: Int) -> Result<Vec<Token>, BadGlob> {
        let mut out: Vec<Token> = vec![];
        loop {
            let c = self.peek();
            if c < 0 || depth > 0 && (c == 44 || c == 125) {
                break;
            }
            let start = self.i;
            self.i += 1;
            match c {
                63 => out.push(token(ONE)),
                42 => self.star(&mut out, start, depth),
                91 => {
                    let x = self.class()?;
                    out.push(x);
                }
                123 => out.push(self.choice(depth)?),
                125 => {
                    return bad(text!(
                        "unopened alternate group; missing '{' (maybe escape '}' with '[}]'?)"
                    ))
                }
                92 => {
                    if self.peek() < 0 {
                        return bad(text!("dangling '\\'"));
                    }
                    out.push(byte(self.peek()));
                    self.i += 1;
                }
                _ => out.push(byte(c)),
            }
        }
        Ok(out)
    }
    fn star(&mut self, out: &mut Vec<Token>, start: Int, depth: Int) {
        if self.peek() != 42 {
            return out.push(token(STAR));
        }
        self.i += 1;
        let next = self.peek();
        let ends = next < 0 || depth > 0 && (next == 44 || next == 125);
        if out.is_empty() {
            if next < 0 || next == 47 {
                self.i += (next == 47) as Int;
                return out.push(token(DIRS_BEFORE));
            }
        } else if self.s[u(start - 1)] == 47 && (ends || next == 47) {
            let last = out[out.len() - 1].kind;
            self.i += (next == 47) as Int;
            if last == DIRS_BEFORE || last == DIRS_BETWEEN && next == 47 {
                return;
            }
            out.pop();
            return out.push(token(if ends { DIRS_AFTER } else { DIRS_BETWEEN }));
        }
        out.push(token(STAR));
    }
    fn class(&mut self) -> Result<Token, BadGlob> {
        let start = self.i;
        let mut x = token(CLASS);
        if self.peek() == 33 || self.peek() == 94 {
            x.not = true;
            self.i += 1;
        }
        let mut first = true;
        let mut open = false;
        loop {
            let c = self.peek();
            if c < 0 {
                if self.loose {
                    self.i = start;
                    return Ok(byte(91));
                }
                return bad(text!("unclosed character class; missing ']'"));
            }
            self.i += 1;
            let n = x.pairs.len();
            if c == 93 && !first {
                break;
            } else if c == 45 && !first && !open {
                open = true;
            } else if open {
                if c < x.pairs[n - 2] {
                    return bad(text!(
                        "invalid range; '",
                        byte_text(x.pairs[n - 2]),
                        "' > '",
                        byte_text(c),
                        "'"
                    ));
                }
                x.pairs[n - 1] = c;
                open = false;
            } else {
                x.pairs.push(c);
                x.pairs.push(c);
            }
            first = false;
        }
        if open {
            x.pairs.push(45);
            x.pairs.push(45);
        }
        Ok(x)
    }
    fn choice(&mut self, depth: Int) -> Result<Token, BadGlob> {
        let mut x = token(CHOICE);
        loop {
            x.options.push(self.tokens(depth + 1)?);
            let c = self.peek();
            if c < 0 {
                return bad(text!(
                    "unclosed alternate group; missing '}' (maybe escape '{' with '[{]'?)"
                ));
            }
            self.i += 1;
            if c == 125 {
                break;
            }
        }
        Ok(x)
    }
}

fn byte_text(c: Int) -> Str {
    vec![c as u8]
}
fn plain(ts: &[Token]) -> Option<Str> {
    let mut b = vec![];
    for t in ts {
        if t.kind != BYTE {
            return None;
        }
        b.push(t.c as u8);
    }
    Some(b)
}

pub fn new(pattern: &[u8], case: bool, slash: bool, loose: bool) -> Result<Glob, BadGlob> {
    let p = if case {
        pattern.lower()
    } else {
        pattern.to_vec()
    };
    let mut r = Reader { s: &p, i: 0, loose };
    let ts = r.tokens(0)?;
    if let Some(all) = plain(&ts) {
        return Ok(Glob {
            how: NAME,
            text: all,
            case,
            ..Glob::default()
        });
    }
    if ts[0].kind == STAR && slash {
        if let Some(rest) = plain(&ts[1..]) {
            return Ok(Glob {
                how: ENDING,
                text: rest,
                case,
                ..Glob::default()
            });
        }
        let middle = if ts[ts.len() - 1].kind == STAR && ts.len() > 2 {
            plain(&ts[1..ts.len() - 1])
        } else {
            None
        };
        if let Some(middle) = middle {
            return Ok(Glob {
                how: PART,
                text: middle,
                case,
                ..Glob::default()
            });
        }
    }
    let mut n = 0;
    while ts[n].kind == BYTE {
        n += 1;
    }
    Ok(Glob {
        how: TOKENS,
        text: plain(&ts[0..n]).unwrap_or_default(),
        tokens: ts,
        case,
        slash,
    })
}

// ---- a list of globs as in `.gitignore`, where the last one that fits decides

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    None, // no glob fits
    Ignore,
    Keep,
}

struct Rule {
    glob: Glob,
    keep: bool, // it began with `!`
    only_dirs: bool,
    name: bool, // it is only about the last part of a path
}

#[derive(Default)]
pub struct Rules {
    all: Vec<Rule>,
    keeps: Int,
    // Which rules are about texts with a certain last byte, and the others. So a name is only compared with a few.
    by_last: Vec<Vec<Int>>,
    others: Vec<Int>,
}
impl Rules {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    pub fn add(&mut self, text: &[u8], case: bool, loose: bool) -> Result<(), BadGlob> {
        if text.starts_with(b"#") {
            return Ok(());
        }
        let mut line = if text.ends_with(b"\\ ") {
            text
        } else {
            trim_end(text)
        };
        if line.is_empty() {
            return Ok(());
        }
        let mut keep = false;
        let mut whole = false;
        if line.starts_with(b"\\!") || line.starts_with(b"\\#") {
            line = line.rest(1);
        } else {
            if line.starts_with(b"!") {
                keep = true;
                line = line.rest(1);
            }
            if line.starts_with(b"/") {
                line = line.rest(1);
                whole = true;
            }
        }
        let dirs = line.ends_with(b"/");
        if dirs {
            line = line.cut(0, line.n() - 1);
            if line.ends_with(b"\\") {
                line = line.cut(0, line.n() - 1);
            }
        }
        let name = !whole && !line.has(b"/");
        let mut line = line.to_vec();
        if line.ends_with(b"/**") || name && line == b"**" {
            line.extend_from_slice(b"/*");
        }
        let g = new(&line, case, name, loose)?;
        let n = g.text.len();
        if n > 0 && !case && (g.how == NAME || g.how == ENDING) {
            if self.by_last.is_empty() {
                for _ in 0..256 {
                    self.by_last.push(vec![]);
                }
            }
            self.by_last[g.text[n - 1] as usize].push(self.all.n());
        } else {
            self.others.push(self.all.n());
        }
        self.all.push(Rule {
            glob: g,
            keep,
            only_dirs: dirs,
            name: name && !line.has(b"/"),
        });
        self.keeps += keep as Int;
        Ok(())
    }
    // `path` is relative to the root.
    pub fn decide(&self, path: &[u8], name: &[u8], is_dir: bool) -> Answer {
        let mut best = -1;
        if !name.is_empty() && !self.by_last.is_empty() {
            best = self.last_fit(
                &self.by_last[name[name.len() - 1] as usize],
                -1,
                path,
                name,
                is_dir,
            );
        }
        best = self.last_fit(&self.others, best, path, name, is_dir);
        if best < 0 {
            Answer::None
        } else if self.all[u(best)].keep {
            Answer::Keep
        } else {
            Answer::Ignore
        }
    }
    // The last of these rules that fits, if it comes after `best`
    fn last_fit(&self, rules: &[Int], best: Int, path: &[u8], name: &[u8], is_dir: bool) -> Int {
        let mut k = rules.len();
        while k > 0 {
            k -= 1;
            let i = rules[k];
            if i <= best {
                break;
            }
            let r = &self.all[u(i)];
            if (is_dir || !r.only_dirs) && r.glob.fits(if r.name { name } else { path }) {
                return i;
            }
        }
        best
    }

    // The other way round, as for `-g`: `x` is what to take, and `!x` what not. Of files, only what fits is left.
    pub fn choose(&self, cwd: &[u8], shown: &[u8], name: &[u8], is_dir: bool) -> Answer {
        match self.decide(relative(cwd, shown), name, is_dir) {
            Answer::Keep => Answer::Ignore,
            Answer::Ignore => Answer::Keep,
            Answer::None => {
                if self.all.n() > self.keeps && !is_dir {
                    Answer::Ignore
                } else {
                    Answer::None
                }
            }
        }
    }
}

pub fn relative<'a>(cwd: &[u8], shown: &'a [u8]) -> &'a [u8] {
    if shown.starts_with(b"./") {
        return shown.rest(2);
    }
    let n = cwd.n();
    if shown.starts_with(b"/") && shown.starts_with(cwd) && shown.n() > n && shown[u(n)] == 47 {
        shown.rest(n + 1)
    } else {
        shown
    }
}

fn trim_end(s: &[u8]) -> &[u8] {
    let mut n = s.len();
    while n > 0 && (s[n - 1] == 32 || s[n - 1] >= 9 && s[n - 1] <= 13) {
        n -= 1;
    }
    &s[0..n]
}
