// Texts that every match has to contain, and a quick search for one of them. A text is a list of units, one for each byte. `std/regex_needle.water`
use super::regex_syntax::{self as syntax, Node};
use crate::rt::*;

// A unit is the byte that fits, plus FOLD where either case fits, plus WIDE for each byte after it that fits, too.
pub const FOLD: Int = 256;
pub const WIDE: Int = 512;

// How often each of the most common bytes is in text and code. The others are rare.
const COMMON: &[u8] = b" etaoinsrhldcumfpgwybv_.,()\"k-;:=/'0x1*{}2>#S\n<jTAIECqz[]R3P4NDLM5OF6BU8G79H+W&|!VK@Y$X%J?Q^Z\\~`\t";
pub fn commonness(b: Int) -> Int {
    for i in 0..COMMON.n() {
        if COMMON[u(i)] as Int == b {
            return 200000 / ((i + 8) * (i + 8));
        }
    }
    if b == 0 {
        return 1000;
    }
    if b < 128 {
        return 5;
    }
    // In a text with other letters than English, each begins with one of a few bytes. Of the bytes that follow, those of capital letters are
    // rarer, in Greek and in Cyrillic.
    if b >= 0xc0 {
        4000
    } else if b >= 0x90 && b < 0xb0 {
        100
    } else {
        400
    }
}

pub fn low(b: Int) -> Int {
    b & 255
}
pub fn weight(b: Int) -> Int {
    let c = low(b);
    let mut sum = commonness(c);
    for k in 1..b / WIDE + 1 {
        sum += commonness(c + k);
    }
    if b & FOLD != 0 {
        sum + commonness(c - 32)
    } else {
        sum
    }
}

pub struct Needle {
    pub bytes: Vec<Int>,
    word: Str,   // the same as a text, if each unit is only a byte
    padded: Str, // with zeros at the end, so that there are always 16 bytes
    mask: Int,   // one bit for each byte of a word up to 16 bytes
    a: Int,      // the two places to look at first
    b: Int,
    c: Int,     // and one more to look at before the rest
    rare: bool, // whether the first byte alone says much
}
impl Needle {
    pub fn new(bytes: &[Int]) -> Needle {
        let mut a = 0;
        for i in 1..bytes.n() {
            if weight(bytes[u(i)]) < weight(bytes[u(a)]) {
                a = i;
            }
        }
        let mut b = a;
        let mut least = 0;
        for i in 0..bytes.n() {
            // Neighbours often come together: where there is a `k`, a `c` before it says little.
            let w = weight(bytes[u(i)]) * if i - a == 1 || a - i == 1 { 4 } else { 1 };
            if i != a && (b == a || w < least) {
                b = i;
                least = w;
            }
        }
        let mut c = a;
        for i in 0..bytes.n() {
            if i != a && i != b && (c == a || weight(bytes[u(i)]) < weight(bytes[u(c)])) {
                c = i;
            }
        }
        let plain = bytes.iter().all(|b| *b < FOLD);
        let word: Str = if plain {
            bytes.iter().map(|b| *b as u8).collect()
        } else {
            vec![]
        };
        let padded = text!(word, [0u8; 16][..]);
        let mask = (1 << min(16, word.n())) - 1;
        let rare = bytes[u(a)] < WIDE && weight(bytes[u(a)]) <= 120;
        Needle {
            bytes: bytes.to_vec(),
            word,
            padded,
            mask,
            a,
            b,
            c,
            rare,
        }
    }

    fn at(&self, text: &[u8], i: Int) -> bool {
        for k in 0..self.bytes.n() {
            let b = self.bytes[u(k)];
            if (text[u(i + k)] as Int | b >> 3 & 32) - low(b) & 255 > b >> 9 {
                return false;
            }
        }
        true
    }

    // `find` for a plain word
    fn find_word(&self, text: &[u8], from: Int) -> Int {
        let last = text.n() - self.word.n(); // the last place where it can start
        let n = last + 1 - from;
        if n <= 0 {
            return -1;
        }
        if last < 63 {
            return self.slowly(text, from);
        }
        // What follows, from each of the three places on. All have the same length, so one check of an index is enough for them.
        let ta = text.cut(from + self.a, from + self.a + n);
        let tb = text.cut(from + self.b, from + self.b + n);
        let want_a = Simd::splat(self.word[u(self.a)]);
        let want_b = Simd::splat(self.word[u(self.b)]);
        let mut k = 0;
        let mut tries = 0;
        while k + 64 <= n {
            // The rarer byte alone is enough while it really is rare.
            if self.rare && k > 0 && tries <= k / 768 {
                tries += 1;
                while k + 128 <= n && !one(ta.cut(k, k + 128), want_a) {
                    k += 128;
                }
            }
            let stop = if self.rare && tries <= k / 768 {
                min(n, k + if k > 0 { 128 } else { 256 })
            } else {
                n
            };
            let pa = ta.cut(k, stop);
            let pb = tb.cut(k, stop);
            let mut j = 0;
            while j + 64 <= pa.n() {
                if pairs(pa.cut(j, j + 64), pb.cut(j, j + 64), want_a, want_b) {
                    let p = self.in_block(text, from + k + j, want_a, want_b);
                    if p >= 0 {
                        return p;
                    }
                }
                j += 64;
            }
            if j == 0 {
                break;
            }
            k += j;
        }
        if k == n {
            return -1;
        }
        // The last places, together with some before them that were looked at already or do not count
        let p = self.in_block(text, last - 63, want_a, want_b);
        if p < 0 {
            -1
        } else {
            self.slowly(text, max(p, from + k))
        }
    }

    // Where it starts among the 64 places from `i` on, or -1
    fn in_block(&self, text: &[u8], i: Int, want_a: Simd, want_b: Simd) -> Int {
        let ta = text.cut(i + self.a, i + self.a + 64);
        let tb = text.cut(i + self.b, i + self.b + 64);
        // One bit for each place where both bytes fit
        let mut bits = both(ta, tb, 0, want_a, want_b)
            | both(ta, tb, 16, want_a, want_b) << 16
            | both(ta, tb, 32, want_a, want_b) << 32
            | both(ta, tb, 48, want_a, want_b) << 48;
        while bits != 0 {
            let p = i + bits.trailing_zeros() as Int;
            if self.is_at(text, p) {
                return p;
            }
            bits &= bits.wrapping_sub(1);
        }
        -1
    }
    // Whether the word is at this place
    fn is_at(&self, text: &[u8], p: Int) -> bool {
        if self.word.n() <= 16 && p + 16 <= text.n() {
            return Simd::load(text, p).eq(Simd::load(&self.padded, 0)).bits() & self.mask
                == self.mask;
        }
        text.cut(p, p + self.word.n()) == self.word
    }
    // One place after the other
    fn slowly(&self, text: &[u8], from: Int) -> Int {
        for i in from..text.n() - self.bytes.n() + 1 {
            if self.at(text, i) {
                return i;
            }
        }
        -1
    }

    // Where it is first, from `from` on, or -1
    pub fn find(&self, text: &[u8], from: Int) -> Int {
        if !self.word.is_empty() {
            return self.find_word(text, from);
        }
        let x = self.bytes[u(self.a)];
        let y = self.bytes[u(self.b)];
        let z = self.bytes[u(self.c)];
        let want_a = Simd::splat(low(x) as u8);
        let want_b = Simd::splat(low(y) as u8);
        let want_c = Simd::splat(low(z) as u8);
        let fold_a = Simd::splat((x >> 3 & 32) as u8);
        let fold_b = Simd::splat((y >> 3 & 32) as u8);
        let fold_c = Simd::splat((z >> 3 & 32) as u8);
        let wide_a = Simd::splat((x >> 9) as u8);
        let wide_b = Simd::splat((y >> 9) as u8);
        let wide_c = Simd::splat((z >> 9) as u8);
        let last = text.n() - self.bytes.n(); // the last place where it can start
        let narrow = x < WIDE && y < WIDE;
        let mut i = from;
        let mut tries = 0;
        while i + 15 <= last {
            // What follows, from each of the three places on. All have the same length, so one check of an index is enough for them.
            let n = last + 1 - i;
            let ta = text.cut(i + self.a, i + self.a + n);
            let tb = text.cut(i + self.b, i + self.b + n);
            let tc = text.cut(i + self.c, i + self.c + n);
            let mut k = 0;
            // More at once, as long as nothing is there. The rarer byte alone is enough while it really is rare.
            if self.rare && i > from && tries <= (i - from) / 768 {
                tries += 1;
                if x < FOLD {
                    while k + 128 <= n && !one(ta.cut(k, k + 128), want_a) {
                        k += 128;
                    }
                } else {
                    while k + 128 <= n && !one_fold(ta.cut(k, k + 128), want_a, fold_a) {
                        k += 128;
                    }
                }
            }
            let stop = if self.rare && tries <= (i + k - from) / 768 {
                min(n, k + if i > from { 128 } else { 256 })
            } else {
                n
            };
            let pa = ta.cut(k, stop);
            let pb = tb.cut(k, stop);
            let mut j = 0;
            if narrow {
                while j + 64 <= pa.n()
                    && !fold_pairs(
                        pa.cut(j, j + 64),
                        pb.cut(j, j + 64),
                        want_a,
                        want_b,
                        fold_a,
                        fold_b,
                    )
                {
                    j += 64;
                }
            } else {
                while j + 64 <= pa.n()
                    && !wide_pairs(
                        pa.cut(j, j + 64),
                        pb.cut(j, j + 64),
                        want_a,
                        want_b,
                        fold_a,
                        fold_b,
                        wide_a,
                        wide_b,
                    )
                {
                    j += 64;
                }
            }
            k += j;
            if stop < n && k + 64 > stop {
                i += k;
                continue;
            }
            let end = min(n, k + 64);
            while k + 16 <= end {
                let m = ((Simd::load(ta, k) | fold_a) - want_a).le(wide_a)
                    & ((Simd::load(tb, k) | fold_b) - want_b).le(wide_b);
                if m.any() {
                    let mut bits = (m & ((Simd::load(tc, k) | fold_c) - want_c).le(wide_c)).bits();
                    while bits != 0 {
                        let p = i + k + bits.trailing_zeros() as Int;
                        if self.at(text, p) {
                            return p;
                        }
                        bits &= bits.wrapping_sub(1);
                    }
                }
                k += 16;
            }
            i += k;
        }
        while i <= last {
            if self.at(text, i) {
                return i;
            }
            i += 1;
        }
        -1
    }
}

// One bit for each of 16 places where both bytes are
fn both(x: &[u8], y: &[u8], at: Int, a: Simd, b: Simd) -> Int {
    (Simd::load(x, at).eq(a) & Simd::load(y, at).eq(b)).bits()
}
// Whether a byte is somewhere in 128 bytes
fn one(x: &[u8], a: Simd) -> bool {
    let k = Simd::load(x, 0).eq(a) | Simd::load(x, 16).eq(a);
    let l = Simd::load(x, 32).eq(a) | Simd::load(x, 48).eq(a);
    let m = Simd::load(x, 64).eq(a) | Simd::load(x, 80).eq(a);
    let n = Simd::load(x, 96).eq(a) | Simd::load(x, 112).eq(a);
    (k | l | m | n).any()
}
fn one_fold(x: &[u8], a: Simd, f: Simd) -> bool {
    let k = (Simd::load(x, 0) | f).eq(a) | (Simd::load(x, 16) | f).eq(a);
    let l = (Simd::load(x, 32) | f).eq(a) | (Simd::load(x, 48) | f).eq(a);
    let m = (Simd::load(x, 64) | f).eq(a) | (Simd::load(x, 80) | f).eq(a);
    let n = (Simd::load(x, 96) | f).eq(a) | (Simd::load(x, 112) | f).eq(a);
    (k | l | m | n).any()
}
// Whether both bytes are at the same place somewhere in 64 bytes each
fn pairs(x: &[u8], y: &[u8], a: Simd, b: Simd) -> bool {
    let m = Simd::load(x, 0).eq(a) & Simd::load(y, 0).eq(b)
        | Simd::load(x, 16).eq(a) & Simd::load(y, 16).eq(b);
    let n = Simd::load(x, 32).eq(a) & Simd::load(y, 32).eq(b)
        | Simd::load(x, 48).eq(a) & Simd::load(y, 48).eq(b);
    (m | n).any()
}
// In both cases
fn fold_pairs(x: &[u8], y: &[u8], a: Simd, b: Simd, f: Simd, g: Simd) -> bool {
    let m = (Simd::load(x, 0) | f).eq(a) & (Simd::load(y, 0) | g).eq(b)
        | (Simd::load(x, 16) | f).eq(a) & (Simd::load(y, 16) | g).eq(b);
    let n = (Simd::load(x, 32) | f).eq(a) & (Simd::load(y, 32) | g).eq(b)
        | (Simd::load(x, 48) | f).eq(a) & (Simd::load(y, 48) | g).eq(b);
    (m | n).any()
}
// The same for ranges of bytes
#[allow(clippy::too_many_arguments)]
fn wide_pairs(x: &[u8], y: &[u8], a: Simd, b: Simd, f: Simd, g: Simd, v: Simd, w: Simd) -> bool {
    let k = ((Simd::load(x, 0) | f) - a).le(v) & ((Simd::load(y, 0) | g) - b).le(w);
    let l = ((Simd::load(x, 16) | f) - a).le(v) & ((Simd::load(y, 16) | g) - b).le(w);
    let m = ((Simd::load(x, 32) | f) - a).le(v) & ((Simd::load(y, 32) | g) - b).le(w);
    let n = ((Simd::load(x, 48) | f) - a).le(v) & ((Simd::load(y, 48) | g) - b).le(w);
    (k | l | m | n).any()
}

// ---- from the tree

// The bytes of something that is always the same, apart from its case. Empty if it is not.
pub fn fixed(n: &Node) -> Vec<Int> {
    match n.kind {
        syntax::TEXT => bytes_of(&n.text),
        syntax::SET => {
            let s = &n.set;
            if s.len() == 1 && s[0].lo == s[0].hi {
                return bytes_of(&if n.bytes {
                    syntax::byte(s[0].lo)
                } else {
                    syntax::utf8(s[0].lo)
                });
            }
            if s.len() == 1 && s[0].hi < 128 {
                return vec![s[0].lo + (s[0].hi - s[0].lo) * WIDE];
            }
            let pair = s.len() == 2
                && s[0].lo == s[0].hi
                && s[1].lo == s[1].hi
                && s[0].lo + 32 == s[1].lo
                && s[1].lo < 128;
            if pair && s[0].lo & 32 == 0 {
                vec![s[1].lo + FOLD]
            } else {
                vec![]
            }
        }
        syntax::GROUP => fixed(&n.kids[0]),
        syntax::ALL => {
            let mut out = vec![];
            for k in &n.kids {
                let f = fixed(k);
                if f.is_empty() {
                    return vec![];
                }
                out.extend(f);
            }
            out
        }
        syntax::REPEAT => {
            // A few of the same, such as `\d{4}`
            let f = fixed(&n.kids[0]);
            if n.least == n.most && n.least * f.len() as Int <= 8 {
                f.repeat(n.least as usize)
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}
fn bytes_of(s: &[u8]) -> Vec<Int> {
    s.iter().map(|b| *b as Int).collect()
}

// Like `fixed`, but it may fit more than that: other letters than English in either case, where both take two bytes, such as `ж` and `Ж`
fn near(n: &Node) -> Vec<Int> {
    match n.kind {
        syntax::SET => {
            let f = fixed(n);
            let s = &n.set;
            if !f.is_empty() || n.bytes || s.len() > 2 || s.is_empty() {
                return f;
            }
            // Two letters, in two ranges or next to each other in one
            let x = s[0].lo;
            let y = s[s.len() - 1].hi;
            if x < 128
                || y > 0x7ff
                || if s.len() == 1 {
                    y != x + 1
                } else {
                    s[0].hi != x || s[1].lo != y
                }
            {
                return vec![];
            }
            let a = bytes_of(&syntax::utf8(x));
            let b = bytes_of(&syntax::utf8(y));
            let first = b[0] - a[0];
            if first == 0 && b[1] == a[1] + 1 {
                return vec![a[0], a[1] + WIDE];
            }
            if first <= 1 && a[1] ^ b[1] == 32 {
                vec![a[0] + first * WIDE, (a[1] | 32) + FOLD]
            } else {
                vec![]
            }
        }
        syntax::GROUP => near(&n.kids[0]),
        syntax::ALL => {
            let mut out = vec![];
            for k in &n.kids {
                let f = near(k);
                if f.is_empty() {
                    return vec![];
                }
                out.extend(f);
            }
            out
        }
        _ => fixed(n),
    }
}

// How often a search for one of these stops for nothing: the lower, the better
fn cost(all: &[Vec<Int>]) -> Int {
    let mut sum = 0;
    for one in all {
        let n = Needle::new(one);
        sum += weight(one[u(n.a)])
            * if n.a == n.b {
                10000
            } else {
                min(weight(one[u(n.b)]), 10000)
            }
            / 1000
            + 1000 / one.n();
    }
    sum
}

// Texts of which every match contains at least one. Empty if there are none.
pub fn required(n: &Node) -> Vec<Vec<Int>> {
    match n.kind {
        syntax::TEXT | syntax::SET => {
            let f = near(n);
            if !f.is_empty() {
                return vec![f];
            }
            // Letters such as `\p{Greek}` begin with a byte that is nowhere in most files.
            let s = &n.set;
            if s.is_empty() || n.bytes || s[0].lo < 128 {
                return vec![];
            }
            let first = bytes_of(&syntax::utf8(s[0].lo))[0];
            vec![vec![
                first + (bytes_of(&syntax::utf8(s[s.len() - 1].hi))[0] - first) * WIDE,
            ]]
        }
        syntax::GROUP => required(&n.kids[0]),
        syntax::REPEAT => {
            let f = near(n);
            if !f.is_empty() {
                vec![f]
            } else if n.least > 0 {
                required(&n.kids[0])
            } else {
                vec![]
            }
        }
        syntax::ANY => {
            let mut out: Vec<Vec<Int>> = vec![];
            for k in &n.kids {
                let r = required(k);
                if r.is_empty() || out.len() + r.len() > 64 {
                    return vec![];
                }
                out.extend(r);
            }
            out
        }
        syntax::ALL => {
            let mut best: Vec<Vec<Int>> = vec![];
            let mut run: Vec<Int> = vec![];
            for i in 0..n.kids.len() + 1 {
                // Of something that repeats, the first one belongs to what is before it, and the last one to what follows.
                let again = i < n.kids.len()
                    && n.kids[i].kind == syntax::REPEAT
                    && n.kids[i].least > 0
                    && near(&n.kids[i]).is_empty();
                let f = if again {
                    near(&n.kids[i].kids[0])
                } else if i < n.kids.len() {
                    near(&n.kids[i])
                } else {
                    vec![]
                };
                run.extend_from_slice(&f);
                if !f.is_empty() && !again {
                    continue;
                }
                if !run.is_empty() {
                    best = better(best, vec![std::mem::take(&mut run)]);
                }
                run.extend(f);
                if i < n.kids.len() {
                    best = better(best, required(&n.kids[i]));
                }
            }
            best
        }
        _ => vec![],
    }
}
fn better(a: Vec<Vec<Int>>, b: Vec<Vec<Int>>) -> Vec<Vec<Int>> {
    if a.is_empty() || !b.is_empty() && cost(&b) < cost(&a) {
        b
    } else {
        a
    }
}
