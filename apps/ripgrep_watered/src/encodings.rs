// Texts that are not UTF-8, as https://encoding.spec.whatwg.org says. `encodings.txt` begins with the names of the encodings, the ones that `decoded` takes
// first. Then come the tables, each behind `=` and a name: what the codes stand for, one after the other. `\x01` and a character are a gap.
// `src/encodings.water`
use crate::rt::*;

const TABLES: &[u8] = include_bytes!("../../wgrep/src/encodings.txt");

// The name that `decoded` knows it by
pub fn known(name: &[u8]) -> Option<Str> {
    let n = name.trimmed().lower();
    if n == b"auto" || n == b"none" {
        return Some(n);
    }
    if n.is_empty() || n.has(b" ") || n.has(b"\n") {
        return None;
    }
    let names = TABLES.cut(0, TABLES.find(b"\n=").unwrap_or(0));
    let wanted = text!(" ", n, " ");
    names.find(&wanted)?;
    for line in names.split_by(b"\n") {
        if line.has(&wanted) {
            return Some(line.split_by(b" ")[1].to_vec());
        }
    }
    None
}

// What the codes of an encoding stand for, or -1
fn table(name: &[u8]) -> Vec<Int> {
    let mut out = vec![];
    let all = TABLES;
    let Some(from) = all.find(&text!("\n=", name, " ")) else {
        return out;
    };
    let mut i = from + name.n() + 3;
    while i < all.n() && all[u(i)] != 10 {
        let c = all[u(i)] as Int;
        if c == 1 {
            for _ in 0..all[u(i + 1)] as Int - 32 {
                out.push(-1);
            }
            i += 2;
            continue;
        }
        let n = if c < 0x80 {
            1
        } else if c < 0xe0 {
            2
        } else if c < 0xf0 {
            3
        } else {
            4
        };
        let mut x = if n == 1 { c } else { c & 0x7f >> n };
        for k in 1..n {
            x = x << 6 | all[u(i + k)] as Int & 63;
        }
        out.push(x);
        i += n;
    }
    out
}

const UTF8_MARK: &[u8] = b"\xef\xbb\xbf";
const LITTLE: &[u8] = b"\xff\xfe";
const BIG: &[u8] = b"\xfe\xff";
const BAD: Int = 0xfffd;

pub fn is_coded(encoding: &[u8], s: &[u8]) -> bool {
    encoding != b"none"
        && (s.starts_with(UTF8_MARK)
            || s.starts_with(LITTLE)
            || s.starts_with(BIG)
            || encoding != b"auto")
}
// As UTF-8. A mark at the start of the text says more than the flag.
pub fn decoded(encoding: &[u8], s: &[u8]) -> Str {
    if s.starts_with(UTF8_MARK) {
        return if encoding == b"auto" {
            s.rest(3).to_vec()
        } else {
            from_utf8(s.rest(3))
        };
    }
    if s.starts_with(LITTLE) {
        return from_utf16(s, 2, 0);
    }
    if s.starts_with(BIG) {
        return from_utf16(s, 2, 1);
    }
    match encoding {
        b"utf-8" => from_utf8(s),
        b"utf-16le" => from_utf16(s, 0, 0),
        b"utf-16be" => from_utf16(s, 0, 1),
        b"gbk" | b"gb18030" => from_gb18030(s),
        b"big5" | b"euc-kr" | b"shift_jis" => from_pairs(s, encoding),
        b"euc-jp" => from_euc_jp(s),
        b"iso-2022-jp" => from_iso_2022_jp(s),
        _ => from_bytes(s, encoding),
    }
}

fn from_bytes(s: &[u8], name: &[u8]) -> Str {
    let codes = table(name);
    let mut out = vec![];
    for i in 0..s.len() {
        let c = s[i] as Int;
        put(
            &mut out,
            if c < 128 {
                c
            } else if name == b"x-user-defined" {
                0xf700 + c
            } else {
                at(&codes, c - 128)
            },
        );
    }
    out
}
fn at(codes: &[Int], k: Int) -> Int {
    if k >= 0 && k < codes.n() && codes[u(k)] >= 0 {
        codes[u(k)]
    } else {
        BAD
    }
}

// What is wrong becomes U+FFFD, one for the longest start of a character.
fn from_utf8(s: &[u8]) -> Str {
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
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
        let mut k = 1;
        while k < n && i + k < s.n() {
            let x = s[u(i + k)] as Int;
            let least = if k > 1 {
                0x80
            } else if c == 0xe0 {
                0xa0
            } else if c == 0xf0 {
                0x90
            } else {
                0x80
            };
            let most = if k > 1 {
                0xbf
            } else if c == 0xed {
                0x9f
            } else if c == 0xf4 {
                0x8f
            } else {
                0xbf
            };
            if x < least || x > most {
                break;
            }
            k += 1;
        }
        if k == n {
            for j in i..i + n {
                out.push(s[u(j)]);
            }
        } else {
            put(&mut out, BAD);
        }
        i += k;
    }
    out
}

// One or two bytes for each character. If the second one makes no sense, it only counts for itself if it is ASCII.
fn from_pairs(s: &[u8], name: &[u8]) -> Str {
    let sjis = name == b"shift_jis";
    let codes = table(if sjis { b"jis0208" } else { name });
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
        let a = s[u(i)] as Int;
        i += 1;
        if a < 0x80 || sjis && a == 0x80 {
            put(&mut out, a);
            continue;
        }
        if sjis && a > 0xa0 && a < 0xe0 {
            put(&mut out, 0xff61 + a - 0xa1);
            continue;
        }
        if a == 0x80 || a == 0xff || sjis && (a == 0xa0 || a > 0xfc) || i >= s.n() {
            put(&mut out, BAD);
            continue;
        }
        let b = s[u(i)] as Int;
        let mut k = -1;
        match name {
            b"big5" => {
                if b >= 0x40 && b < 0x7f || b > 0xa0 && b < 0xff {
                    k = (a - 0x81) * 157 + b - (if b < 0x7f { 0x40 } else { 0x62 });
                }
            }
            b"euc-kr" => {
                if b > 0x40 && b < 0xff {
                    k = (a - 0x81) * 190 + b - 0x41;
                }
            }
            _ => {
                if b >= 0x40 && b < 0xfd && b != 0x7f {
                    k = (a - (if a < 0xa0 { 0x81 } else { 0xc1 })) * 188 + b
                        - (if b < 0x7f { 0x40 } else { 0x41 });
                }
            }
        }
        // Four codes of Big5 are two characters.
        if name == b"big5" && (k == 1133 || k == 1135 || k == 1164 || k == 1166) {
            put(&mut out, if k < 1164 { 0xca } else { 0xea });
            put(&mut out, if k == 1133 || k == 1164 { 0x304 } else { 0x30c });
            i += 1;
            continue;
        }
        let c = if sjis && k >= 8836 && k <= 10715 {
            0xe000 + k - 8836
        } else {
            at(&codes, k)
        };
        put(&mut out, c);
        i += (c != BAD || b >= 0x80) as Int;
    }
    out
}

fn from_euc_jp(s: &[u8]) -> Str {
    let first = table(b"jis0208");
    let second = table(b"jis0212");
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
        let a = s[u(i)] as Int;
        i += 1;
        if a < 0x80 {
            put(&mut out, a);
            continue;
        }
        if a != 0x8e && a != 0x8f && (a < 0xa1 || a > 0xfe) || i >= s.n() {
            put(&mut out, BAD);
            continue;
        }
        let mut b = s[u(i)] as Int;
        let mut c = BAD;
        if a == 0x8e {
            if b > 0xa0 && b < 0xe0 {
                c = 0xff61 + b - 0xa1;
            }
        } else if a == 0x8f {
            if b > 0xa0 && b < 0xff {
                i += 1;
                if i >= s.n() {
                    put(&mut out, BAD);
                    break;
                }
                let row = b;
                b = s[u(i)] as Int;
                if b > 0xa0 && b < 0xff {
                    c = at(&second, (row - 0xa1) * 94 + b - 0xa1);
                }
            }
        } else if b > 0xa0 && b < 0xff {
            c = at(&first, (a - 0xa1) * 94 + b - 0xa1);
        }
        put(&mut out, c);
        i += (c != BAD || b >= 0x80) as Int;
    }
    out
}

// With characters of four bytes for all that the table does not have
fn from_gb18030(s: &[u8]) -> Str {
    let codes = table(b"gb18030");
    let mut others: Vec<Int> = vec![];
    let mut out = vec![];
    let mut i = 0;
    while i < s.n() {
        let a = s[u(i)] as Int;
        i += 1;
        if a < 0x80 || a == 0x80 {
            put(&mut out, if a == 0x80 { 0x20ac } else { a });
            continue;
        }
        if a == 0xff || i >= s.n() {
            put(&mut out, BAD);
            continue;
        }
        let b = s[u(i)] as Int;
        if b >= 0x30 && b < 0x3a {
            if i + 1 >= s.n() || s[u(i + 1)] > 0x80 && s[u(i + 1)] < 0xff && i + 2 >= s.n() {
                put(&mut out, BAD);
                break;
            }
            let c = s[u(i + 1)] as Int;
            let d = if c > 0x80 && c < 0xff {
                s[u(i + 2)] as Int
            } else {
                0
            };
            if others.is_empty() {
                others = without(&codes);
            }
            let k = (a - 0x81) * 12600 + (b - 0x30) * 1260 + (c - 0x81) * 10 + d - 0x30;
            let x = if d < 0x30 || d > 0x39 {
                BAD
            } else if k >= 189000 && k < 1237576 {
                k - 189000 + 0x10000
            } else if k == 7457 {
                0xe7c7
            } else {
                at(&others, k)
            };
            put(&mut out, x);
            i += if d < 0x30 || d > 0x39 { 0 } else { 3 };
            continue;
        }
        let c = if b >= 0x40 && b < 0xff && b != 0x7f {
            at(
                &codes,
                (a - 0x81) * 190 + b - (if b < 0x7f { 0x40 } else { 0x41 }),
            )
        } else {
            BAD
        };
        put(&mut out, c);
        i += (c != BAD || b >= 0x80) as Int;
    }
    out
}
// The characters below U+10000 that are not in `codes`, in their order. Those that GB18030 moved into two bytes later, such as U+FE10, have their old place
// here as well, and what was there before them for private use has none. The place of U+1E3F is that of U+E7C7 now, see above.
const MOVED: [usize; 10] = [
    0xe5e5, 0xe7c7, 0xe81e, 0xe826, 0xe82b, 0xe82c, 0xe832, 0xe843, 0xe854, 0xe864,
];
fn without(codes: &[Int]) -> Vec<Int> {
    let mut has = vec![];
    for c in 0..0x10000 {
        has.push(c >= 0xd800 && c < 0xe000 || c >= 0xe78d && c <= 0xe796);
    }
    for &c in codes {
        if c >= 0 && c != 0x1e3f && (c < 0x9fb4 || c > 0x9fbb) && (c < 0xfe10 || c > 0xfe19) {
            has[u(c)] = true;
        }
    }
    for c in MOVED {
        has[c] = true;
    }
    let mut out = vec![];
    for c in 0x80..0x10000 {
        if !has[u(c)] {
            out.push(c);
        }
    }
    out
}

const ASCII: Int = 0;
const ROMAN: Int = 1;
const KANA: Int = 2;
const KANJI: Int = 3;

// `ESC` and two or three characters say what the bytes after it mean.
fn from_iso_2022_jp(s: &[u8]) -> Str {
    let codes = table(b"jis0208");
    let mut out = vec![];
    let mut mode = ASCII;
    let mut fresh = false; // whether the last thing was a change of the mode. Two in a row are a mistake.
    let mut i = 0;
    while i < s.n() {
        let a = s[u(i)] as Int;
        if a == 0x1b {
            let next = match s.cut(min(i + 1, s.n()), min(i + 3, s.n())) {
                b"(B" => ASCII,
                b"(J" => ROMAN,
                b"(I" => KANA,
                b"$@" | b"$B" => KANJI,
                _ => -1,
            };
            if next < 0 || fresh {
                put(&mut out, BAD);
            }
            fresh = next >= 0;
            if next >= 0 {
                mode = next;
            }
            i += if next >= 0 { 3 } else { 1 };
            continue;
        }
        fresh = false;
        i += 1;
        if mode == KANJI && a > 0x20 && a < 0x7f {
            if i >= s.n() || s[u(i)] == 0x1b {
                put(&mut out, BAD);
                continue;
            }
            let b = s[u(i)] as Int;
            i += 1;
            put(
                &mut out,
                if b > 0x20 && b < 0x7f {
                    at(&codes, (a - 0x21) * 94 + b - 0x21)
                } else {
                    BAD
                },
            );
        } else if mode == KANA && a > 0x20 && a < 0x60 {
            put(&mut out, 0xff61 + a - 0x21);
        } else if mode < KANA && a < 0x80 && a != 0x0e && a != 0x0f {
            put(
                &mut out,
                if mode == ROMAN && a == 0x5c {
                    0xa5
                } else if mode == ROMAN && a == 0x7e {
                    0x203e
                } else {
                    a
                },
            );
        } else {
            put(&mut out, BAD);
        }
    }
    out
}

fn from_utf16(s: &[u8], from: Int, high: Int) -> Str {
    let two = |i: Int| (s[u(i + 1 - high)] as Int) << 8 | s[u(i + high)] as Int;
    let mut out = vec![];
    let mut i = from;
    while i + 1 < s.n() {
        let mut c = two(i);
        i += 2;
        if c >= 0xd800 && c < 0xe000 {
            let d = if c < 0xdc00 && i + 1 < s.n() {
                two(i)
            } else {
                0
            };
            if d >= 0xdc00 && d < 0xe000 {
                c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00);
                i += 2;
            } else {
                c = 0xfffd;
            }
        }
        put(&mut out, c);
    }
    if i < s.n() {
        put(&mut out, 0xfffd);
    }
    out
}
fn put(out: &mut Str, c: Int) {
    if c < 0x80 {
        out.push(c as u8);
    } else if c < 0x800 {
        out.push((0xc0 | c >> 6) as u8);
        out.push((0x80 | c & 63) as u8);
    } else if c < 0x10000 {
        out.push((0xe0 | c >> 12) as u8);
        out.push((0x80 | c >> 6 & 63) as u8);
        out.push((0x80 | c & 63) as u8);
    } else {
        out.push((0xf0 | c >> 18) as u8);
        out.push((0x80 | c >> 12 & 63) as u8);
        out.push((0x80 | c >> 6 & 63) as u8);
        out.push((0x80 | c & 63) as u8);
    }
}
