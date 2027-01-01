// The parts of `std/path.water` that are needed
use crate::rt::*;

// Without slashes at the end, unless it is the root.
fn trim(p: &[u8]) -> &[u8] {
    let mut n = p.n();
    while n > 1 && p[u(n - 1)] == 47 {
        n -= 1;
    }
    p.cut(0, n)
}

// Where the last part starts.
fn last(p: &[u8]) -> Int {
    let mut i = p.n();
    while i > 0 && p[u(i - 1)] != 47 {
        i -= 1;
    }
    i
}

// The last part.
pub fn name(p: &[u8]) -> &[u8] {
    let t = trim(p);
    t.rest(last(t))
}

// Everything before the last part: `.` for a name alone, and `/` for the root.
pub fn parent(p: &[u8]) -> &[u8] {
    let t = trim(p);
    let i = last(t);
    if i == 0 {
        return b".";
    }
    trim(t.cut(0, i))
}
