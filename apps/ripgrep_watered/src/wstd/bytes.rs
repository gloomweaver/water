// Searches for single bytes, 16 at a time. `std/bytes.water`
use crate::rt::*;

// Whether it is somewhere in 64 bytes
fn within(s: &[u8], want: Simd) -> bool {
    let a = Simd::load(s, 0).eq(want) | Simd::load(s, 16).eq(want);
    let b = Simd::load(s, 32).eq(want) | Simd::load(s, 48).eq(want);
    (a | b).any()
}
fn within_both(s: &[u8], want: Simd) -> bool {
    let a = Simd::load(s, 0).eq(want) | Simd::load(s, 16).eq(want);
    let b = Simd::load(s, 32).eq(want) | Simd::load(s, 48).eq(want);
    let c = Simd::load(s, 64).eq(want) | Simd::load(s, 80).eq(want);
    let d = Simd::load(s, 96).eq(want) | Simd::load(s, 112).eq(want);
    (a | b | c | d).any()
}
// The smallest of each 16 bytes that stand below each other in 128 bytes
fn least(s: &[u8]) -> Simd {
    let a = Simd::load(s, 0).min(Simd::load(s, 16));
    let b = Simd::load(s, 32).min(Simd::load(s, 48));
    let c = Simd::load(s, 64).min(Simd::load(s, 80));
    let d = Simd::load(s, 96).min(Simd::load(s, 112));
    a.min(b).min(c.min(d))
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
    if b == 0 {
        // There is one where the smallest byte is one, which takes fewer comparisons.
        while i + 256 <= n {
            let t = s.cut(i, i + 256);
            if least(t.cut(0, 128))
                .min(least(t.cut(128, 256)))
                .eq(want)
                .any()
            {
                break;
            }
            i += 256;
        }
    }
    // Eight or four vectors at once, and one test for all of them.
    while i + 128 <= n {
        if within_both(s.cut(i, i + 128), want) {
            break;
        }
        i += 128;
    }
    while i + 64 <= n {
        if within(s.cut(i, i + 64), want) {
            break;
        }
        i += 64;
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

// How many of 64 bytes, for each of the 16 lanes. One check of the slice stands for those of all four parts.
fn hits(s: &[u8], want: Simd, one: Simd, zero: Simd) -> Simd {
    let a = Simd::load(s, 0).eq(want).pick(one, zero) + Simd::load(s, 16).eq(want).pick(one, zero);
    let b = Simd::load(s, 32).eq(want).pick(one, zero) + Simd::load(s, 48).eq(want).pick(one, zero);
    a + b
}
fn hit(s: &[u8], at: Int, want: Simd, one: Simd, zero: Simd) -> Simd {
    Simd::load(s, at).eq(want).pick(one, zero)
}
pub fn count(s: &[u8], b: u8) -> Int {
    let want = Simd::splat(b);
    let n = s.n();
    let mut i = 0;
    let mut c = 0;
    let zero = Simd::splat(0);
    let one = Simd::splat(1);
    // Each lane counts for itself, up to 252, and then they are added.
    while i + 64 <= n {
        let part = s.cut(i, min(n, i + 4032));
        // Four sums, because an addition that waits for the one before it takes longer than the rest of the loop.
        let mut sum = zero;
        let mut sum_b = zero;
        let mut sum_c = zero;
        let mut sum_d = zero;
        let mut k = 0;
        while k + 128 <= part.n() {
            let x = part.cut(k, k + 128);
            sum = sum + hit(x, 0, want, one, zero) + hit(x, 64, want, one, zero);
            sum_b = sum_b + hit(x, 16, want, one, zero) + hit(x, 80, want, one, zero);
            sum_c = sum_c + hit(x, 32, want, one, zero) + hit(x, 96, want, one, zero);
            sum_d = sum_d + hit(x, 48, want, one, zero) + hit(x, 112, want, one, zero);
            k += 128;
        }
        sum = sum + sum_b + (sum_c + sum_d);
        if k + 64 <= part.n() {
            sum = sum + hits(part.cut(k, k + 64), want, one, zero);
            k += 64;
        }
        c += sum.sum();
        i += k;
    }
    let mut sum = zero;
    while i + 16 <= n {
        sum = sum + Simd::load(s, i).eq(want).pick(one, zero);
        i += 16;
    }
    c += sum.sum();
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
