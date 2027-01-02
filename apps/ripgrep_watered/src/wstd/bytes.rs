// Searches for single bytes, 16 or 32 at a time. `std/bytes.water`
use crate::rt::*;

// Whether it is somewhere in 128 bytes
#[inline(always)]
fn within<V: Vector>(s: &[u8], want: V) -> bool {
    let mut all = V::load(s, 0).eq(want);
    let mut i = V::LEN;
    while i < 128 {
        all = all | V::load(s, i).eq(want);
        i += V::LEN;
    }
    all.any()
}
// The smallest byte of 256, among others
#[inline(always)]
fn least<V: Vector>(s: &[u8]) -> V {
    let mut all = V::load(s, 0);
    let mut i = V::LEN;
    while i < 256 {
        all = all.min(V::load(s, i));
        i += V::LEN;
    }
    all
}
// A place from `from` on with nothing before it, and with the byte or the end less than 256 bytes after it
widest!(fn skip(s: &[u8], b: u8, from: Int) -> Int = skip_by);
#[inline(always)]
fn skip_by<V: Vector>(s: &[u8], b: u8, from: Int) -> Int {
    let want = V::splat(b);
    let mut i = from;
    if b == 0 {
        // There is one where the smallest byte is one, which takes fewer comparisons.
        while i + 256 <= s.n() && !least::<V>(s.cut(i, i + 256)).eq(want).any() {
            i += 256;
        }
    }
    while i + 128 <= s.n() && !within(s.cut(i, i + 128), want) {
        i += 128;
    }
    i
}
pub fn find(s: &[u8], b: u8) -> Option<Int> {
    let want = Simd::splat(b);
    let n = s.n();
    let mut i = 0;
    // It is often near.
    while i + 16 <= n && i < 64 {
        let bits = Simd::load(s, i).eq(want).bits();
        if bits != 0 {
            return Some(i + bits.trailing_zeros() as Int);
        }
        i += 16;
    }
    if i + 128 <= n {
        i = skip(s, b, i);
    }
    while i + 16 <= n {
        let bits = Simd::load(s, i).eq(want).bits();
        if bits != 0 {
            return Some(i + bits.trailing_zeros() as Int);
        }
        i += 16;
    }
    // The last 16 bytes again, without those that were looked at
    if n >= 16 {
        let bits = Simd::load(s, n - 16).eq(want).bits() >> (16 - (n - i));
        return if bits != 0 {
            Some(i + bits.trailing_zeros() as Int)
        } else {
            None
        };
    }
    while i < n {
        if s[u(i)] == b {
            return Some(i);
        }
        i += 1;
    }
    None
}

pub fn rfind(s: &[u8], b: u8) -> Option<Int> {
    let want = Simd::splat(b);
    let mut i = s.n();
    while i >= 16 {
        let bits = Simd::load(s, i - 16).eq(want).bits();
        if bits != 0 {
            return Some(i + 47 - bits.leading_zeros() as Int);
        }
        i -= 16;
    }
    while i > 0 {
        i -= 1;
        if s[u(i)] == b {
            return Some(i);
        }
    }
    None
}

// How many of the first bytes, up to the last 255
widest!(fn many(s: &[u8], b: u8) -> Int = many_by);
#[inline(always)]
fn many_by<V: Vector>(s: &[u8], b: u8) -> Int {
    let want = V::splat(b);
    let zero = V::splat(0);
    let one = V::splat(1);
    let n = V::LEN;
    let end = s.n() / 256 * 256;
    let mut c = 0;
    let mut i = 0;
    while i < end {
        // Each lane counts for itself, up to 240, and then they are added.
        let part = s.cut(i, min(end, i + 3840));
        // Four sums, because an addition that waits for the one before it takes longer than the rest of the loop.
        let mut sum = zero;
        let mut sum_b = zero;
        let mut sum_c = zero;
        let mut sum_d = zero;
        let mut k = 0;
        while k + 4 * n <= part.n() {
            let x = part.cut(k, k + 4 * n);
            sum = sum + hit(x, 0, want, one, zero);
            sum_b = sum_b + hit(x, n, want, one, zero);
            sum_c = sum_c + hit(x, 2 * n, want, one, zero);
            sum_d = sum_d + hit(x, 3 * n, want, one, zero);
            k += 4 * n;
        }
        c += (sum + sum_b + (sum_c + sum_d)).sum();
        i += k;
    }
    c
}
#[inline(always)]
fn hit<V: Vector>(s: &[u8], at: Int, want: V, one: V, zero: V) -> V {
    V::load(s, at).eq(want).pick(one, zero)
}
pub fn count(s: &[u8], b: u8) -> Int {
    let want = Simd::splat(b);
    let n = s.n();
    let mut c = if n >= 256 { many(s, b) } else { 0 };
    let mut i = n / 256 * 256;
    while i + 16 <= n {
        c += Simd::load(s, i).eq(want).bits().count_ones() as Int;
        i += 16;
    }
    if n >= 16 {
        return c + (Simd::load(s, n - 16).eq(want).bits() >> (16 - (n - i))).count_ones() as Int;
    }
    while i < n {
        if s[u(i)] == b {
            c += 1;
        }
        i += 1;
    }
    c
}
