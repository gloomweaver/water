// Sets of characters or bytes, as sorted ranges that neither touch nor overlap, and the tables of Unicode. `std/regex_sets.water`
use crate::rt::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Range {
    pub lo: Int,
    pub hi: Int,
}

pub const MAX: Int = 0x10ffff;

pub fn one(c: Int) -> Vec<Range> {
    vec![Range { lo: c, hi: c }]
}

pub fn tidy(mut xs: Vec<Range>) -> Vec<Range> {
    let mut out: Vec<Range> = vec![];
    xs.sort_by(|a, b| a.lo.cmp(&b.lo));
    for r in xs {
        let n = out.len();
        if n > 0 && r.lo <= out[n - 1].hi + 1 {
            out[n - 1].hi = max(out[n - 1].hi, r.hi);
        } else {
            out.push(r);
        }
    }
    out
}

// Everything up to `most` that is not in the set
pub fn negate(xs: &[Range], most: Int) -> Vec<Range> {
    let mut out = vec![];
    let mut from = 0;
    for r in xs {
        if r.lo > from {
            out.push(Range {
                lo: from,
                hi: r.lo - 1,
            });
        }
        from = r.hi + 1;
    }
    if from <= most {
        out.push(Range { lo: from, hi: most });
    }
    out
}

pub fn both(a: &[Range], b: &[Range]) -> Vec<Range> {
    let mut out = vec![];
    let mut i = 0;
    let mut k = 0;
    while i < a.len() && k < b.len() {
        let lo = max(a[i].lo, b[k].lo);
        let hi = min(a[i].hi, b[k].hi);
        if lo <= hi {
            out.push(Range { lo, hi });
        }
        if a[i].hi < b[k].hi {
            i += 1;
        } else {
            k += 1;
        }
    }
    out
}

pub fn without(a: &[Range], b: &[Range]) -> Vec<Range> {
    both(a, &negate(b, MAX))
}

pub fn has(xs: &[Range], c: Int) -> bool {
    let mut lo = 0;
    let mut hi = xs.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if xs[mid].hi < c {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo < xs.len() && xs[lo].lo <= c
}

// ---- the tables. A line is a name, a colon, and `gap,length` for each range, in base 36. `=name` is another name for one.

fn line_of(name: &[u8]) -> Option<&'static [u8]> {
    let all = TABLES;
    let start = if all.starts_with(&text!(name, ":")) {
        0
    } else {
        all.find(&text!("\n", name, ":"))? + 1
    };
    let rest = all.rest(start + name.n() + 1);
    let line = rest.cut(0, rest.find(b"\n")?);
    if line.starts_with(b"=") {
        line_of(line.rest(1))
    } else {
        Some(line)
    }
}

fn digit(c: u8) -> Int {
    c as Int - if c >= 97 { 87 } else { 48 }
}

// The set with this name, such as `gc=letter`
pub fn table(name: &[u8]) -> Option<Vec<Range>> {
    let line = line_of(name)?;
    let mut out = vec![];
    let mut at = 0;
    let mut lo = 0;
    let mut n = 0;
    for i in 0..line.len() + 1 {
        let c = if i < line.len() { line[i] } else { 32 };
        if c == 44 {
            lo = at + n;
            n = 0;
        } else if c == 32 {
            out.push(Range { lo, hi: lo + n });
            at = lo + n;
            n = 0;
        } else {
            n = n * 36 + digit(c);
        }
    }
    Some(out)
}

// The set and everything that differs from something in it only by case
pub fn fold(xs: &[Range], unicode: bool) -> Vec<Range> {
    let mut out = xs.to_vec();
    for r in both(xs, &[Range { lo: 65, hi: 90 }]) {
        out.push(Range {
            lo: r.lo + 32,
            hi: r.hi + 32,
        });
    }
    for r in both(xs, &[Range { lo: 97, hi: 122 }]) {
        out.push(Range {
            lo: r.lo - 32,
            hi: r.hi - 32,
        });
    }
    if !unicode {
        return tidy(out);
    }
    // Only K, S and their relatives lead out of ASCII.
    if xs.is_empty() || xs[xs.len() - 1].hi < 128 {
        let mut sorted = out.clone();
        sorted.sort_by(|a, b| a.lo.cmp(&b.lo));
        if has(&sorted, 107) {
            out.push(Range {
                lo: 0x212a,
                hi: 0x212a,
            });
        }
        if has(xs, 115) || has(xs, 83) {
            out.push(Range {
                lo: 0x17f,
                hi: 0x17f,
            });
        }
        return tidy(out);
    }
    let line = line_of(b"fold").unwrap_or(b"");
    let mut group: Vec<Int> = vec![];
    let mut n = 0;
    for i in 0..line.len() + 1 {
        let c = if i < line.len() { line[i] } else { 32 };
        if c != 44 && c != 32 {
            n = n * 36 + digit(c);
            continue;
        }
        group.push(n);
        n = 0;
        if c == 44 {
            continue;
        }
        if group.iter().any(|x| has(xs, *x)) {
            for x in &group {
                out.push(Range { lo: *x, hi: *x });
            }
        }
        group.clear();
    }
    tidy(out)
}

// The set for `\p{name}`
pub fn property(name: &[u8]) -> Option<Vec<Range>> {
    let low = name.lower();
    let mut key = vec![];
    let mut value = vec![];
    for i in 0..low.len() {
        let c = low[i];
        if c == 61 || c == 58 {
            key = value;
            value = vec![];
        } else if c != 32 && c != 95 && c != 45 {
            value.push(c);
        }
    }
    match &key[..] {
        b"gc" | b"generalcategory" => table(&text!("gc=", value)),
        b"sc" | b"script" => table(&text!("sc=", value)),
        b"scx" | b"scriptextensions" => table(&text!("scx=", value)),
        b"" => {
            match &value[..] {
                b"any" => return Some(vec![Range { lo: 0, hi: MAX }]),
                b"ascii" => return Some(vec![Range { lo: 0, hi: 127 }]),
                b"assigned" => return Some(negate(&table(b"gc=unassigned")?, MAX)),
                // These three are categories here, although properties have the same short names.
                b"cf" | b"sc" | b"lc" => return table(&text!("gc=", value)),
                _ => (),
            }
            table(&text!("gc=", value))
                .or_else(|| table(&text!("p=", value)))
                .or_else(|| table(&text!("sc=", value)))
        }
        _ => None,
    }
}

// The data of Unicode 16 from `std/regex_sets.water`, see the notice there.
const TABLES: &[u8] = include_bytes!("../../data/tables.txt");
