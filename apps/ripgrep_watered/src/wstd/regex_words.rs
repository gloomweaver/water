// A quick search for many texts at once, which others call Teddy. `std/regex_words.water`
//
// Three bytes of each text tell it from most other places. Each text belongs to one of 8 groups, and for each of the three bytes there are two
// tables, for the lower and the upper half of a byte, with one bit for each group. `Simd` looks up 16 or 32 places at once. Where a bit is left
// after all six, a text of its group may be, so those are compared.
use super::regex_needle as needle;
use crate::rt::*;

const KEYS: Int = 3;
const GROUPS: Int = 8;
// In what `new` makes: the tables of 16 bytes, how many keys tell something, how many bytes are before the keys at most, how far each key is
// behind the one before it, and where the texts of each group begin and end. A text is the place of its keys, its
// length and its units, all of them with two bytes.
const USED: Int = 96;
#[allow(dead_code)]
const BEFORE: Int = 97;
const STEP: Int = 98;
const STARTS: Int = 99;

const PART: Int = 4096;

pub const NONE: Int = -1;
// There are so many places to compare that another way is quicker.
pub const CROWDED: Int = -2;

#[derive(Clone)]
struct Group {
    halves: Vec<Int>,
    code: Str,
}
impl Group {
    // How many different keys fit, more or less
    fn room(&self, more: &[Int]) -> Int {
        let mut all = 1;
        for i in 0..2 * KEYS {
            all *= (self.halves[u(i)] | more[u(i)]).count_ones() as Int;
        }
        all
    }
}

// The texts, as `find` wants them. Empty if too many places would have to be compared. They are lists of units, as in `regex_needle`.
pub fn new(texts: &[Vec<Int>]) -> Str {
    let shortest = texts.iter().fold(1000, |n, t| min(n, t.n()));
    if shortest == 0 {
        return vec![];
    }
    let used = min(KEYS, shortest);
    // In other alphabets every second byte is one of very few, so the keys are those between them.
    let step = if shortest > 4
        && texts
            .iter()
            .any(|t| t.iter().any(|x| needle::low(*x) > 127))
    {
        2
    } else {
        1
    };
    let mut groups = vec![
        Group {
            halves: vec![0; u(2 * KEYS)],
            code: vec![]
        };
        u(GROUPS)
    ];
    let mut before = 0;
    for t in texts {
        let at = best_key(t, used, step);
        let halves = halves_of(t, at, used, step);
        before = max(before, at);
        // Where it adds the least
        let mut best = 0;
        let mut least = -1;
        for g in 0..u(GROUPS) {
            let more = groups[g].room(&halves) - groups[g].room(&groups[g].halves);
            if least < 0 || more < least {
                best = g;
                least = more;
            }
        }
        for i in 0..u(2 * KEYS) {
            groups[best].halves[i] |= halves[i];
        }
        put(&mut groups[best].code, at);
        put(&mut groups[best].code, t.n());
        for x in t {
            put(&mut groups[best].code, *x);
        }
    }
    if hits(&groups, used) > MILLION / 150 {
        return vec![];
    }
    let mut out = vec![];
    for i in 0..u(2 * KEYS) {
        for half in 0..16 {
            let mut bits = 0u8;
            for g in 0..u(GROUPS) {
                bits |= ((groups[g].halves[i] >> half & 1) as u8) << g;
            }
            out.push(bits);
        }
    }
    for x in [used, before, step] {
        out.push(x as u8);
    }
    let mut at = STARTS + 2 * (GROUPS + 1);
    for g in &groups {
        put(&mut out, at);
        at += g.code.n();
    }
    put(&mut out, at);
    for g in &groups {
        out.extend_from_slice(&g.code);
    }
    if at > 0xffff {
        vec![]
    } else {
        out
    }
}

fn put(out: &mut Str, n: Int) {
    out.push((n & 255) as u8);
    out.push((n >> 8) as u8);
}
fn get(s: &[u8], at: Int) -> Int {
    let two = s.cut(at, at + 2);
    two[0] as Int | (two[1] as Int) << 8
}

// Whether a unit fits a byte
fn fits(unit: Int, b: Int) -> bool {
    (b | unit >> 3 & 32) - (unit & 255) & 255 <= unit >> 9
}

// Where the keys of a text are that are the rarest together
fn best_key(t: &[Int], used: Int, step: Int) -> Int {
    let mut best = 0;
    let mut least = -1;
    for at in 0..min(t.n() - step * (used - 1), 200) {
        let mut all = 1;
        for k in 0..used {
            all *= needle::weight(t[u(at + step * k)]);
        }
        if least < 0 || all < least {
            best = at;
            least = all;
        }
    }
    best
}
// For each key the lower halves of the bytes that fit, and then the upper ones, with one bit for each
fn halves_of(t: &[Int], at: Int, used: Int, step: Int) -> Vec<Int> {
    let mut out = vec![0xffff; u(2 * KEYS)];
    for k in 0..used {
        out[u(2 * k)] = 0;
        out[u(2 * k + 1)] = 0;
        for b in 0..256 {
            if fits(t[u(at + step * k)], b) {
                out[u(2 * k)] |= 1 << (b & 15);
                out[u(2 * k + 1)] |= 1 << (b >> 4);
            }
        }
    }
    out
}

const MILLION: Int = 1000000;
// At how many of a million places in text these keys of a group fit, if one byte says nothing about the next
fn hits(groups: &[Group], used: Int) -> Int {
    let mut sum = 0;
    for b in 0..128 {
        sum += needle::commonness(b);
    }
    let mut n = 0;
    for g in groups {
        let mut all = MILLION;
        for k in 0..used {
            let mut fit = 0;
            for b in 0..256 {
                if g.halves[u(2 * k)] >> (b & 15) & g.halves[u(2 * k + 1)] >> (b >> 4) & 1 == 1 {
                    // In another alphabet, every second byte begins a letter, and is one of two or so. Those of capital letters are rare after it.
                    fit += if b < 128 {
                        needle::commonness(b) * MILLION / sum
                    } else if b >= 0xc0 {
                        500000
                    } else if b >= 0x90 && b < 0xb0 {
                        3000
                    } else {
                        30000
                    };
                }
            }
            all = all * min(fit, MILLION) / MILLION;
        }
        n += all;
    }
    n
}

// Where the keys of the first text are that begins at `from` or later, or NONE or CROWDED. The text begins at most `words[BEFORE]` bytes before
// that place, and so does no other one.
widest!(pub fn find(words: &[u8], text: &[u8], from: Int) -> Int = find_by);
#[inline(always)]
fn find_by<V: Vector>(words: &[u8], text: &[u8], from: Int) -> Int {
    let table = words.cut(0, STARTS);
    let low_a = V::repeat(Simd::load(table, 0));
    let high_a = V::repeat(Simd::load(table, 16));
    let low_b = V::repeat(Simd::load(table, 32));
    let high_b = V::repeat(Simd::load(table, 48));
    let low_c = V::repeat(Simd::load(table, 64));
    let high_c = V::repeat(Simd::load(table, 80));
    let step = words[u(STEP)] as Int;
    let last = text.n() - (KEYS - 1) * step; // behind the last place with all keys
    let mut i = from;
    let mut wrong = 0;
    let mut near = min(last, from + 512); // Where matches are close to each other, it is there already.
    while i + V::LEN <= last {
        if i >= near {
            // Fetches the next part of the text from memory. Some processors do not ask for enough of it ahead by themselves.
            near = min(last, i + PART);
            // The result only counts so that the reading is not left out.
            wrong -= (touch(text.cut(i, near)) == 0) as Int;
        }
        while i + 64 <= near
            && !some(
                text.cut(i, i + 64),
                text.cut(i + step, i + step + 64),
                text.cut(i + 2 * step, i + 2 * step + 64),
                low_a,
                high_a,
                low_b,
                high_b,
                low_c,
                high_c,
            )
        {
            i += 64;
        }
        let end = min(last, i + 64);
        while i + V::LEN <= end {
            let m = key(text, i, low_a, high_a)
                & key(text, i + step, low_b, high_b)
                & key(text, i + 2 * step, low_c, high_c);
            let mut bits = m.ne(V::splat(0)).bits();
            while bits != 0 {
                let p = i + bits.trailing_zeros() as Int;
                if is_at(words, text, p, from) {
                    return p;
                }
                wrong += 1;
                bits &= bits - 1;
            }
            i += V::LEN;
        }
        if wrong > 256 + (i - from) / 32 {
            return CROWDED;
        }
    }
    while i + (words[u(USED)] as Int - 1) * step < text.n() {
        if is_at(words, text, i, from) {
            return i;
        }
        i += 1;
    }
    NONE
}

// The groups that have this byte as one of their keys, for as many places as a vector has lanes
#[inline(always)]
fn key<V: Vector>(text: &[u8], at: Int, low: V, high: V) -> V {
    let v = V::load(text, at);
    low.at(v) & high.at(v.high())
}
// Whether a group has its keys somewhere in 64 places. Each of the three texts is where one of them would be.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn some<V: Vector>(
    a: &[u8],
    b: &[u8],
    c: &[u8],
    low_a: V,
    high_a: V,
    low_b: V,
    high_b: V,
    low_c: V,
    high_c: V,
) -> bool {
    let mut all = key(a, 0, low_a, high_a) & key(b, 0, low_b, high_b) & key(c, 0, low_c, high_c);
    let mut i = V::LEN;
    while i < 64 {
        all = all | key(a, i, low_a, high_a) & key(b, i, low_b, high_b) & key(c, i, low_c, high_c);
        i += V::LEN;
    }
    all.ne(V::splat(0)).any()
}

// Reads one byte of each 64
fn touch(text: &[u8]) -> u8 {
    let mut i = 0;
    let mut all = 0;
    while i < text.n() {
        all |= text[u(i)];
        i += 64;
    }
    all
}

// Whether the keys at this place belong to a text that begins at `from` or later
fn is_at(words: &[u8], text: &[u8], p: Int, from: Int) -> bool {
    let step = words[u(STEP)] as Int;
    let mut bits: Int = 255;
    for k in 0..words[u(USED)] as Int {
        let b = text[u(p + k * step)] as Int;
        bits &= (words[u(32 * k + (b & 15))] & words[u(32 * k + 16 + (b >> 4))]) as Int;
    }
    while bits != 0 {
        let g = STARTS + 2 * bits.trailing_zeros() as Int;
        let mut at = get(words, g);
        let end = get(words, g + 2);
        while at < end {
            let start = p - get(words, at);
            let len = get(words, at + 2);
            if start >= from && start + len <= text.n() {
                let mut k = 0;
                while k < len && fits(get(words, at + 4 + 2 * k), text[u(start + k)] as Int) {
                    k += 1;
                }
                if k == len {
                    return true;
                }
            }
            at += 4 + 2 * len;
        }
        bits &= bits - 1;
    }
    false
}
