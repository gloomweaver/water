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
    #[inline(always)]
    fn find_word<V: Vector>(&self, text: &[u8], from: Int) -> Int {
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
        let want_a = V::splat(self.word[u(self.a)]);
        let want_b = V::splat(self.word[u(self.b)]);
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
    #[inline(always)]
    fn in_block<V: Vector>(&self, text: &[u8], i: Int, want_a: V, want_b: V) -> Int {
        let ta = text.cut(i + self.a, i + self.a + 64);
        let tb = text.cut(i + self.b, i + self.b + 64);
        // One bit for each place where both bytes fit
        let mut bits = 0;
        let mut k = 0;
        while k < 64 {
            bits |= both(ta, tb, k, want_a, want_b).bits() << k;
            k += V::LEN;
        }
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
        find(self, text, from)
    }
    #[inline(always)]
    fn find_by<V: Vector>(&self, text: &[u8], from: Int) -> Int {
        if !self.word.is_empty() {
            return self.find_word::<V>(text, from);
        }
        let x = self.bytes[u(self.a)];
        let y = self.bytes[u(self.b)];
        let z = self.bytes[u(self.c)];
        let want_a = V::splat(low(x) as u8);
        let want_b = V::splat(low(y) as u8);
        let want_c = V::splat(low(z) as u8);
        let fold_a = V::splat((x >> 3 & 32) as u8);
        let fold_b = V::splat((y >> 3 & 32) as u8);
        let fold_c = V::splat((z >> 3 & 32) as u8);
        let wide_a = V::splat((x >> 9) as u8);
        let wide_b = V::splat((y >> 9) as u8);
        let wide_c = V::splat((z >> 9) as u8);
        let last = text.n() - self.bytes.n(); // the last place where it can start
        let narrow = x < WIDE && y < WIDE;
        let mut i = from;
        let mut tries = 0;
        while i + V::LEN <= last + 1 {
            // What follows, from each of the three places on. All have the same length, so one check of an index is enough for them.
            let n = last + 1 - i;
            let ta = text.cut(i + self.a, i + self.a + n);
            let tb = text.cut(i + self.b, i + self.b + n);
            let tc = text.cut(i + self.c, i + self.c + n);
            let mut k = 0;
            // More at once, as long as nothing is there. The rarer byte alone is enough while it really is rare.
            if self.rare && i > from && tries <= (i - from) / 768 {
                tries += 1;
                while k + 128 <= n && !one_fold(ta.cut(k, k + 128), want_a, fold_a) {
                    k += 128;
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
            while k + V::LEN <= end {
                let m = in_range(ta, k, want_a, fold_a, wide_a)
                    & in_range(tb, k, want_b, fold_b, wide_b);
                if m.any() {
                    let mut bits = (m & in_range(tc, k, want_c, fold_c, wide_c)).bits();
                    while bits != 0 {
                        let p = i + k + bits.trailing_zeros() as Int;
                        if self.at(text, p) {
                            return p;
                        }
                        bits &= bits.wrapping_sub(1);
                    }
                }
                k += V::LEN;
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

widest!(fn find(n: &Needle, text: &[u8], from: Int) -> Int = find_by);
#[inline(always)]
fn find_by<V: Vector>(n: &Needle, text: &[u8], from: Int) -> Int {
    n.find_by::<V>(text, from)
}

// Whether a byte is somewhere in 128 bytes
#[inline(always)]
fn one<V: Vector>(x: &[u8], a: V) -> bool {
    let mut all = V::load(x, 0).eq(a);
    let mut i = V::LEN;
    while i < 128 {
        all = all | V::load(x, i).eq(a);
        i += V::LEN;
    }
    all.any()
}
#[inline(always)]
fn one_fold<V: Vector>(x: &[u8], a: V, f: V) -> bool {
    let mut all = (V::load(x, 0) | f).eq(a);
    let mut i = V::LEN;
    while i < 128 {
        all = all | (V::load(x, i) | f).eq(a);
        i += V::LEN;
    }
    all.any()
}
// The lanes where both bytes are at the same place
#[inline(always)]
fn both<V: Vector>(x: &[u8], y: &[u8], i: Int, a: V, b: V) -> V {
    V::load(x, i).eq(a) & V::load(y, i).eq(b)
}
// Whether that is so somewhere in 64 bytes each
#[inline(always)]
fn pairs<V: Vector>(x: &[u8], y: &[u8], a: V, b: V) -> bool {
    let mut all = both(x, y, 0, a, b);
    let mut i = V::LEN;
    while i < 64 {
        all = all | both(x, y, i, a, b);
        i += V::LEN;
    }
    all.any()
}
// In both cases
#[inline(always)]
fn fold_pairs<V: Vector>(x: &[u8], y: &[u8], a: V, b: V, f: V, g: V) -> bool {
    let mut all = (V::load(x, 0) | f).eq(a) & (V::load(y, 0) | g).eq(b);
    let mut i = V::LEN;
    while i < 64 {
        all = all | (V::load(x, i) | f).eq(a) & (V::load(y, i) | g).eq(b);
        i += V::LEN;
    }
    all.any()
}
// The same for ranges of bytes
#[inline(always)]
fn in_range<V: Vector>(x: &[u8], i: Int, a: V, f: V, v: V) -> V {
    ((V::load(x, i) | f) - a).le(v)
}
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn wide_pairs<V: Vector>(x: &[u8], y: &[u8], a: V, b: V, f: V, g: V, v: V, w: V) -> bool {
    let mut all = in_range(x, 0, a, f, v) & in_range(y, 0, b, g, w);
    let mut i = V::LEN;
    while i < 64 {
        all = all | in_range(x, i, a, f, v) & in_range(y, i, b, g, w);
        i += V::LEN;
    }
    all.any()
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
