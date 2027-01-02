// What Water has by itself: its types, vectors, texts, channels, and the capabilities for files and the terminal. The rest of this program is a
// translation, function by function, and this is what it stands on. It uses the standard library of Rust where that does the same, and `libc` where
// Water calls the system in a way that the standard library has not.
use std::collections::VecDeque;
use std::ops::{Add, BitAnd, BitOr, Sub};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};

pub type Int = i64;
pub type Str = Vec<u8>;
pub use std::cmp::{max, min};
pub const KB: Int = 1 << 10;
pub const MB: Int = 1 << 20;
pub const GB: Int = 1 << 30;

// An `Int` as an index. A negative one becomes too large, so one comparison checks both ends, as in Water.
#[inline(always)]
pub fn u(i: Int) -> usize {
    i as usize
}

pub trait Seq<T> {
    fn n(&self) -> Int;
    fn cut(&self, a: Int, b: Int) -> &[T];
    fn rest(&self, a: Int) -> &[T];
}
impl<T> Seq<T> for [T] {
    #[inline(always)]
    fn n(&self) -> Int {
        self.len() as Int
    }
    // s[a..b]
    #[inline(always)]
    fn cut(&self, a: Int, b: Int) -> &[T] {
        &self[u(a)..u(b)]
    }
    // s[a..]
    #[inline(always)]
    fn rest(&self, a: Int) -> &[T] {
        &self[u(a)..]
    }
}

// ---- texts

pub trait Text {
    fn find(&self, part: &[u8]) -> Option<Int>;
    fn has(&self, part: &[u8]) -> bool;
    fn lower(&self) -> Str;
    fn trimmed(&self) -> &[u8];
    fn lines(&self) -> Vec<&[u8]>;
    fn split_by(&self, sep: &[u8]) -> Vec<&[u8]>;
    fn replaced(&self, part: &[u8], new: &[u8]) -> Str;
    fn parse_int(&self) -> Option<Int>;
}
impl Text for [u8] {
    fn find(&self, part: &[u8]) -> Option<Int> {
        if part.is_empty() {
            return Some(0);
        }
        if self.is_empty() {
            return None;
        }
        let r = unsafe {
            libc::memmem(
                self.as_ptr().cast(),
                self.len(),
                part.as_ptr().cast(),
                part.len(),
            )
        };
        if r.is_null() {
            None
        } else {
            Some(r as Int - self.as_ptr() as Int)
        }
    }
    fn has(&self, part: &[u8]) -> bool {
        self.find(part).is_some()
    }
    fn lower(&self) -> Str {
        self.to_ascii_lowercase()
    }
    fn trimmed(&self) -> &[u8] {
        let space = |c: &u8| *c == 32 || (*c >= 9 && *c <= 13);
        let a = self.iter().position(|c| !space(c)).unwrap_or(self.len());
        let b = self.iter().rposition(|c| !space(c)).map_or(a, |i| i + 1);
        &self[a..b]
    }
    fn lines(&self) -> Vec<&[u8]> {
        if self.is_empty() {
            return vec![];
        }
        let all = self.strip_suffix(b"\n").unwrap_or(self);
        all.split(|c| *c == 10)
            .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
            .collect()
    }
    fn split_by(&self, sep: &[u8]) -> Vec<&[u8]> {
        let mut out = vec![];
        let mut rest = self;
        while let Some(i) = rest.find(sep) {
            out.push(rest.cut(0, i));
            rest = rest.rest(i + sep.n());
        }
        out.push(rest);
        out
    }
    fn replaced(&self, part: &[u8], new: &[u8]) -> Str {
        self.split_by(part).join(new)
    }
    fn parse_int(&self) -> Option<Int> {
        if self.starts_with(b"+") {
            return None;
        }
        std::str::from_utf8(self).ok()?.parse().ok()
    }
}

// What can be part of `"{a}{b}"`
pub trait Show {
    fn show(&self, out: &mut Str);
    // At most how long it is
    fn size(&self) -> usize;
}
// `00` to `99`, for two digits at a time
static PAIRS: [[u8; 2]; 100] = {
    let mut all = [[0; 2]; 100];
    let mut i = 0;
    while i < 100 {
        all[i] = [b'0' + i as u8 / 10, b'0' + i as u8 % 10];
        i += 1;
    }
    all
};
impl Show for Int {
    fn show(&self, out: &mut Str) {
        let mut b = [0u8; 20];
        let mut d = 20;
        let mut n = self.unsigned_abs();
        while n > 99 {
            d -= 2;
            b[d..d + 2].copy_from_slice(&PAIRS[(n % 100) as usize]);
            n /= 100;
        }
        if n > 9 {
            d -= 2;
            b[d..d + 2].copy_from_slice(&PAIRS[n as usize]);
        } else {
            d -= 1;
            b[d] = b'0' + n as u8;
        }
        if *self < 0 {
            d -= 1;
            b[d] = b'-';
        }
        out.extend_from_slice(&b[d..]);
    }
    fn size(&self) -> usize {
        20
    }
}
macro_rules! show {
    ($($t:ty),*) => { $(impl Show for $t {
        #[inline]
        fn show(&self, out: &mut Str) { out.extend_from_slice(self.as_ref()) }
        #[inline]
        fn size(&self) -> usize { let b: &[u8] = self.as_ref(); b.len() }
    })* };
}
show!([u8], Str, str, String);
impl<T: Show + ?Sized> Show for &T {
    #[inline]
    fn show(&self, out: &mut Str) {
        (**self).show(out)
    }
    #[inline]
    fn size(&self) -> usize {
        (**self).size()
    }
}
// Several parts are pairs of a part and the rest.
impl Show for () {
    fn show(&self, _: &mut Str) {}
    fn size(&self) -> usize {
        0
    }
}
impl<A: Show, B: Show> Show for (A, B) {
    #[inline(always)]
    fn show(&self, out: &mut Str) {
        self.0.show(out);
        self.1.show(out);
    }
    #[inline(always)]
    fn size(&self) -> usize {
        self.0.size() + self.1.size()
    }
}
macro_rules! pairs {
    () => { () };
    ($x:expr $(, $y:expr)*) => { (&$x, pairs!($($y),*)) };
}

// `text += "{a}{b}"`: asks for memory once, and then copies each part.
macro_rules! add {
    ($to:expr, $($x:expr),* $(,)?) => {
        match pairs!($($x),*) {
            parts => {
                let to: &mut $crate::rt::Str = &mut $to;
                to.reserve($crate::rt::Show::size(&parts));
                $crate::rt::Show::show(&parts, to);
            }
        }
    };
}
// `"{a}{b}"`
macro_rules! text {
    ($($x:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut new: $crate::rt::Str = Vec::new();
        add!(new, $($x),*);
        new
    }};
}
pub fn str(n: Int) -> Str {
    text!(n)
}

// ---- vectors of bytes: `Simd<U8, 16>`, and `Wide` with 32 bytes

// What both have. A function for `V: Vector` is like one with `Simd.Max<U8>` in Water. `#[inline(always)]` takes its parts into the version for AVX2.
pub trait Vector:
    Copy + BitOr<Output = Self> + BitAnd<Output = Self> + Add<Output = Self> + Sub<Output = Self>
{
    const LEN: Int;
    fn load(x: &[u8], at: Int) -> Self;
    fn splat(b: u8) -> Self;
    // The same 16 bytes in each half
    fn repeat(v: Simd) -> Self;
    fn eq(self, b: Self) -> Self;
    fn min(self, b: Self) -> Self;
    fn not(self) -> Self;
    fn pick(self, a: Self, b: Self) -> Self;
    fn bits(self) -> Int;
    fn sum(self) -> Int;
    // `v >> 4`
    fn high(self) -> Self;
    // For each byte of an index, the byte of `self` at the place in its lowest 4 bits, among the 16 bytes next to it
    fn at(self, i: Self) -> Self;
    #[inline(always)]
    fn le(self, b: Self) -> Self {
        self.min(b).eq(self)
    }
    #[inline(always)]
    fn ne(self, b: Self) -> Self {
        self.eq(b).not()
    }
    #[inline(always)]
    fn any(self) -> bool {
        self.bits() != 0
    }
}
macro_rules! op {
    ($name:ident, $imp:ident, $t:ident, $f:ident, $g:ident) => {
        impl $t for $name {
            type Output = $name;
            #[inline(always)]
            fn $f(self, b: $name) -> $name {
                $name($imp::$g(self.0, b.0))
            }
        }
    };
}
macro_rules! vector {
    ($name:ident, $len:literal, $imp:ident) => {
        #[derive(Clone, Copy)]
        pub struct $name($imp::V);
        impl Vector for $name {
            const LEN: Int = $len;
            #[inline(always)]
            fn load(x: &[u8], at: Int) -> Self {
                let p = u(at);
                assert!(x.len() >= $len && p <= x.len() - $len);
                // Checked above
                $name(unsafe { $imp::load(x.as_ptr().add(p)) })
            }
            #[inline(always)]
            fn splat(b: u8) -> Self {
                $name($imp::splat(b))
            }
            #[inline(always)]
            fn repeat(v: Simd) -> Self {
                $name($imp::repeat(v.0))
            }
            #[inline(always)]
            fn eq(self, b: Self) -> Self {
                $name($imp::eq(self.0, b.0))
            }
            #[inline(always)]
            fn min(self, b: Self) -> Self {
                $name($imp::min(self.0, b.0))
            }
            #[inline(always)]
            fn not(self) -> Self {
                $name($imp::not(self.0))
            }
            #[inline(always)]
            fn pick(self, a: Self, b: Self) -> Self {
                $name($imp::pick(self.0, a.0, b.0))
            }
            #[inline(always)]
            fn bits(self) -> Int {
                $imp::bits(self.0)
            }
            #[inline(always)]
            fn sum(self) -> Int {
                $imp::sum(self.0)
            }
            #[inline(always)]
            fn high(self) -> Self {
                $name($imp::high(self.0))
            }
            #[inline(always)]
            fn at(self, i: Self) -> Self {
                $name($imp::table(self.0, (i & Self::splat(15)).0))
            }
        }
        op!($name, $imp, BitOr, bitor, or);
        op!($name, $imp, BitAnd, bitand, and);
        op!($name, $imp, Add, add, add);
        op!($name, $imp, Sub, sub, sub);
    };
}
vector!(Simd, 16, imp);
#[cfg(target_arch = "x86_64")]
vector!(Wide, 32, wide);

// A function that calls one for `V: Vector` with the widest vectors that the processor has
macro_rules! widest {
    ($v:vis fn $name:ident($($x:ident: $t:ty),*) -> $r:ty = $of:ident) => {
        $v fn $name($($x: $t),*) -> $r {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                unsafe fn wide($($x: $t),*) -> $r {
                    $of::<Wide>($($x),*)
                }
                if has_avx2() {
                    // The processor has it.
                    return unsafe { wide($($x),*) };
                }
            }
            $of::<Simd>($($x),*)
        }
    };
}

#[cfg(target_arch = "x86_64")]
mod imp {
    use std::arch::x86_64::*;
    pub type V = __m128i;
    macro_rules! two {
        ($($f:ident $i:ident),*) => { $(#[inline(always)] pub fn $f(a: V, b: V) -> V { unsafe { $i(a, b) } })* };
    }
    two!(or _mm_or_si128, and _mm_and_si128, add _mm_add_epi8, sub _mm_sub_epi8, eq _mm_cmpeq_epi8, min _mm_min_epu8);
    #[inline(always)]
    pub unsafe fn load(p: *const u8) -> V {
        _mm_loadu_si128(p.cast())
    }
    #[inline(always)]
    pub fn splat(b: u8) -> V {
        unsafe { _mm_set1_epi8(b as i8) }
    }
    #[inline(always)]
    pub fn repeat(v: V) -> V {
        v
    }
    #[inline(always)]
    pub fn not(a: V) -> V {
        unsafe { _mm_xor_si128(a, _mm_set1_epi8(-1)) }
    }
    #[inline(always)]
    pub fn pick(m: V, a: V, b: V) -> V {
        unsafe { _mm_or_si128(_mm_and_si128(m, a), _mm_andnot_si128(m, b)) }
    }
    #[inline(always)]
    pub fn bits(a: V) -> i64 {
        unsafe { _mm_movemask_epi8(a) as i64 }
    }
    #[inline(always)]
    pub fn sum(a: V) -> i64 {
        unsafe {
            let s = _mm_sad_epu8(a, _mm_setzero_si128());
            _mm_cvtsi128_si64(s) + _mm_cvtsi128_si64(_mm_srli_si128::<8>(s))
        }
    }
    #[inline(always)]
    pub fn high(a: V) -> V {
        unsafe { _mm_and_si128(_mm_srli_epi16::<4>(a), _mm_set1_epi8(15)) }
    }
    // The first x86-64 processors do not have `pshufb`. As in Water, one comparison is left for that.
    // Written once, before there are other threads. As an atomic it would be read again for each use, while a plain value is read once for a loop, as in Water.
    static mut HAS: bool = false;
    static mut HAS_AVX2: bool = false;
    pub fn look_at_processor() {
        unsafe { HAS = is_x86_feature_detected!("ssse3") };
        unsafe { HAS_AVX2 = is_x86_feature_detected!("avx2") };
    }
    #[inline(always)]
    pub fn has_avx2() -> bool {
        unsafe { HAS_AVX2 }
    }
    #[cold]
    #[inline(never)]
    fn table_slowly(t: V, i: V) -> V {
        unsafe {
            let (t, i): ([u8; 16], [u8; 16]) = (std::mem::transmute(t), std::mem::transmute(i));
            std::mem::transmute(i.map(|k| t[k as usize & 15]))
        }
    }
    #[inline(always)]
    pub fn table(t: V, i: V) -> V {
        if unsafe { !HAS } {
            return table_slowly(t, i);
        }
        let mut r = t;
        // The intrinsic would be a call here, because the rest of the program may not use the instruction.
        unsafe {
            std::arch::asm!("pshufb {0}, {1}", inout(xmm_reg) r, in(xmm_reg) i, options(pure, nomem, nostack, preserves_flags))
        };
        r
    }
}
// Only called where the processor has AVX2
#[cfg(target_arch = "x86_64")]
mod wide {
    use std::arch::x86_64::*;
    pub type V = __m256i;
    macro_rules! two {
        ($($f:ident $i:ident),*) => { $(#[inline(always)] pub fn $f(a: V, b: V) -> V { unsafe { $i(a, b) } })* };
    }
    two!(or _mm256_or_si256, and _mm256_and_si256, add _mm256_add_epi8, sub _mm256_sub_epi8, eq _mm256_cmpeq_epi8, min _mm256_min_epu8, table _mm256_shuffle_epi8);
    #[inline(always)]
    pub unsafe fn load(p: *const u8) -> V {
        _mm256_loadu_si256(p.cast())
    }
    #[inline(always)]
    pub fn splat(b: u8) -> V {
        unsafe { _mm256_set1_epi8(b as i8) }
    }
    #[inline(always)]
    pub fn repeat(v: __m128i) -> V {
        unsafe { _mm256_broadcastsi128_si256(v) }
    }
    #[inline(always)]
    pub fn not(a: V) -> V {
        unsafe { _mm256_xor_si256(a, _mm256_set1_epi8(-1)) }
    }
    #[inline(always)]
    pub fn pick(m: V, a: V, b: V) -> V {
        unsafe { _mm256_blendv_epi8(b, a, m) }
    }
    #[inline(always)]
    pub fn bits(a: V) -> i64 {
        unsafe { _mm256_movemask_epi8(a) as u32 as i64 }
    }
    #[inline(always)]
    pub fn sum(a: V) -> i64 {
        unsafe {
            let s: [i64; 4] = std::mem::transmute(_mm256_sad_epu8(a, _mm256_setzero_si256()));
            s[0] + s[1] + s[2] + s[3]
        }
    }
    #[inline(always)]
    pub fn high(a: V) -> V {
        unsafe { _mm256_and_si256(_mm256_srli_epi16::<4>(a), _mm256_set1_epi8(15)) }
    }
}
#[cfg(target_arch = "aarch64")]
mod imp {
    use std::arch::aarch64::*;
    pub type V = uint8x16_t;
    macro_rules! two {
        ($($f:ident $i:ident),*) => { $(#[inline(always)] pub fn $f(a: V, b: V) -> V { unsafe { $i(a, b) } })* };
    }
    two!(or vorrq_u8, and vandq_u8, add vaddq_u8, sub vsubq_u8, eq vceqq_u8, min vminq_u8, table vqtbl1q_u8);
    #[inline(always)]
    pub unsafe fn load(p: *const u8) -> V {
        vld1q_u8(p)
    }
    #[inline(always)]
    pub fn splat(b: u8) -> V {
        unsafe { vdupq_n_u8(b) }
    }
    #[inline(always)]
    pub fn repeat(v: V) -> V {
        v
    }
    #[inline(always)]
    pub fn not(a: V) -> V {
        unsafe { vmvnq_u8(a) }
    }
    #[inline(always)]
    pub fn pick(m: V, a: V, b: V) -> V {
        unsafe { vbslq_u8(m, a, b) }
    }
    // What LLVM makes of `bitcast <16 x i1> to i16`, which is what Water writes
    #[inline(always)]
    pub fn bits(a: V) -> i64 {
        const EACH: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
        unsafe {
            let m = vandq_u8(a, vld1q_u8(EACH.as_ptr()));
            vaddvq_u16(vreinterpretq_u16_u8(vzip1q_u8(m, vextq_u8::<8>(m, m)))) as i64
        }
    }
    #[inline(always)]
    pub fn sum(a: V) -> i64 {
        unsafe { vaddlvq_u8(a) as i64 }
    }
    #[inline(always)]
    pub fn high(a: V) -> V {
        unsafe { vshrq_n_u8::<4>(a) }
    }
    pub fn look_at_processor() {}
}
#[cfg(target_arch = "x86_64")]
pub use imp::has_avx2;
pub use imp::look_at_processor;

// ---- what tasks share

pub struct AtomicInt(AtomicI64);
impl AtomicInt {
    pub fn new(n: Int) -> AtomicInt {
        AtomicInt(AtomicI64::new(n))
    }
    pub fn load(&self) -> Int {
        self.0.load(SeqCst)
    }
    pub fn store(&self, n: Int) {
        self.0.store(n, SeqCst)
    }
    // These two return what it was before.
    pub fn add(&self, n: Int) -> Int {
        self.0.fetch_add(n, SeqCst)
    }
    pub fn sub(&self, n: Int) -> Int {
        self.0.fetch_sub(n, SeqCst)
    }
}

// A channel with room for some values, as in `rt.c`: a ring, a lock, and who waits for it to have room or a value. `std::sync::mpsc` allows only one
// receiver.
pub struct Chan<T>(Arc<Inner<T>>);
struct Inner<T> {
    lock: Mutex<State<T>>,
    not_full: Condvar,
    not_empty: Condvar,
}
struct State<T> {
    ring: VecDeque<T>,
    cap: usize,
    closed: bool,
}
impl<T> Clone for Chan<T> {
    fn clone(&self) -> Chan<T> {
        Chan(self.0.clone())
    }
}
impl<T> Chan<T> {
    pub fn new(cap: Int) -> Chan<T> {
        let cap = u(cap);
        Chan(Arc::new(Inner {
            lock: Mutex::new(State {
                ring: VecDeque::with_capacity(cap),
                cap,
                closed: false,
            }),
            not_full: Condvar::new(),
            not_empty: Condvar::new(),
        }))
    }
    pub fn send(&self, v: T) -> Result<(), T> {
        let mut s = self.0.lock.lock().unwrap();
        while !s.closed && s.ring.len() == s.cap {
            s = self.0.not_full.wait(s).unwrap();
        }
        if s.closed {
            return Err(v);
        }
        s.ring.push_back(v);
        self.0.not_empty.notify_one();
        Ok(())
    }
    pub fn try_send(&self, v: T) -> Result<(), T> {
        let mut s = self.0.lock.lock().unwrap();
        if s.closed || s.ring.len() == s.cap {
            return Err(v);
        }
        s.ring.push_back(v);
        self.0.not_empty.notify_one();
        Ok(())
    }
    pub fn recv(&self) -> Option<T> {
        let mut s = self.0.lock.lock().unwrap();
        while !s.closed && s.ring.is_empty() {
            s = self.0.not_empty.wait(s).unwrap();
        }
        let v = s.ring.pop_front();
        if v.is_some() {
            self.0.not_full.notify_one();
        }
        v
    }
    pub fn try_recv(&self) -> Option<T> {
        let mut s = self.0.lock.lock().unwrap();
        let v = s.ring.pop_front();
        if v.is_some() {
            self.0.not_full.notify_one();
        }
        v
    }
    pub fn close(&self) {
        self.0.lock.lock().unwrap().closed = true;
        self.0.not_full.notify_all();
        self.0.not_empty.notify_all();
    }
}

// ---- files: `cap Fs`

// Also stands for Water's `IoError`.
#[derive(Debug, Clone)]
pub struct FsError {
    pub msg: Str,
}

pub mod fs {
    use super::*;
    use std::ffi::{CStr, OsStr};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    pub fn reason(e: &std::io::Error) -> Str {
        match e.raw_os_error() {
            Some(n) => unsafe { CStr::from_ptr(libc::strerror(n)) }
                .to_bytes()
                .to_vec(),
            None => e.to_string().into_bytes(),
        }
    }
    fn error(path: &[u8], e: std::io::Error) -> FsError {
        FsError {
            msg: text!(path, ": ", reason(&e)),
        }
    }
    fn os(path: &[u8]) -> &OsStr {
        OsStr::from_bytes(path)
    }

    pub struct File {
        file: std::fs::File,
        pub path: Str,
    }
    // A file as part of the memory, or a copy if that is not possible
    pub enum Mapped {
        Map(*const u8, usize),
        Copy(Str),
    }
    impl std::ops::Deref for Mapped {
        type Target = [u8];
        fn deref(&self) -> &[u8] {
            match self {
                Mapped::Map(p, n) => unsafe { std::slice::from_raw_parts(*p, *n) },
                Mapped::Copy(s) => s,
            }
        }
    }
    impl Drop for Mapped {
        fn drop(&mut self) {
            if let Mapped::Map(p, n) = self {
                unsafe { libc::munmap(*p as *mut _, *n) };
            }
        }
    }

    pub fn read(path: &[u8]) -> Result<Str, FsError> {
        std::fs::read(os(path)).map_err(|e| error(path, e))
    }
    pub fn map(path: &[u8]) -> Result<Mapped, FsError> {
        let f = std::fs::File::open(os(path)).map_err(|e| error(path, e))?;
        let m = f.metadata().map_err(|e| error(path, e))?;
        if !m.is_file() || m.len() == 0 {
            return read(path).map(Mapped::Copy);
        }
        let n = m.len() as usize;
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                n,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                f.as_raw_fd(),
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return read(path).map(Mapped::Copy);
        }
        Ok(Mapped::Map(p as *const u8, n))
    }
    pub fn open(path: &[u8]) -> Result<File, FsError> {
        Ok(File {
            file: std::fs::File::open(os(path)).map_err(|e| error(path, e))?,
            path: path.to_vec(),
        })
    }
    // Drops the first `keep` bytes of the text, and adds up to `max` bytes of the file. Its memory is used again.
    // With `at`, they come from that position, and the position of the file stays. -1 is for the next ones.
    fn onto(f: &File, text: &mut Str, keep: Int, max: Int, at: Int) -> Result<Int, FsError> {
        let max = min(max, 1 << 20);
        let left = text.n() - keep;
        if text.capacity() >= u(left + max) {
            text.copy_within(u(keep).., 0);
            text.truncate(u(left));
        } else {
            let mut new = Vec::with_capacity(u(left + max));
            new.extend_from_slice(text.rest(keep));
            *text = new;
        }
        loop {
            // There is room for `max` bytes behind what the text has.
            let n = unsafe {
                let to = text.as_mut_ptr().add(text.len()).cast();
                if at < 0 {
                    libc::read(f.file.as_raw_fd(), to, u(max))
                } else {
                    libc::pread(f.file.as_raw_fd(), to, u(max), at)
                }
            };
            if n >= 0 {
                unsafe { text.set_len(text.len() + n as usize) };
                return Ok(n as Int);
            }
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(error(&f.path, e));
            }
        }
    }
    pub fn read_next(f: &File, text: &mut Str, keep: Int, max: Int) -> Result<Int, FsError> {
        onto(f, text, keep, max, -1)
    }
    pub fn read_at(f: &File, text: &mut Str, at: Int, max: Int) -> Result<Int, FsError> {
        onto(f, text, text.n(), max, at)
    }

    #[derive(Clone)]
    pub struct FileInfo {
        pub size: Int,
        pub is_dir: bool,
        pub is_file: bool,
        // In nanoseconds
        pub modified: Int,
        pub accessed: Int,
        pub created: Int, // always 0 on Linux
        pub device: Int,
        pub inode: Int,
    }
    pub fn info(path: &[u8]) -> Result<FileInfo, FsError> {
        let m = std::fs::metadata(os(path)).map_err(|e| error(path, e))?;
        Ok(FileInfo {
            size: m.len() as Int,
            is_dir: m.is_dir(),
            is_file: m.is_file(),
            modified: m.mtime() * 1_000_000_000 + m.mtime_nsec(),
            accessed: m.atime() * 1_000_000_000 + m.atime_nsec(),
            created: 0,
            device: m.dev() as Int,
            inode: m.ino() as Int,
        })
    }
    pub fn real_path(path: &[u8]) -> Result<Str, FsError> {
        Ok(std::fs::canonicalize(os(path))
            .map_err(|e| error(path, e))?
            .into_os_string()
            .into_vec())
    }

    #[derive(Clone)]
    pub struct DirEntry {
        pub name: Str,
        pub is_file: bool,
        pub is_dir: bool,
        pub is_link: bool,
    }
    // As in Water, with the call of the system itself: `std::fs::read_dir` asks for 32 KiB of memory and more calls for every folder.
    #[cfg(target_os = "linux")]
    pub fn entries(path: &[u8]) -> Result<Vec<DirEntry>, FsError> {
        use std::os::unix::fs::OpenOptionsExt;
        let d = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY)
            .open(os(path))
            .map_err(|e| error(path, e))?;
        #[repr(align(8))]
        struct Room([std::mem::MaybeUninit<u8>; 32768]);
        let mut got = Room([std::mem::MaybeUninit::uninit(); 32768]);
        let mut out = vec![];
        loop {
            let n = unsafe {
                libc::syscall(
                    libc::SYS_getdents64,
                    d.as_raw_fd(),
                    got.0.as_mut_ptr(),
                    32768,
                )
            };
            if n < 0 {
                return Err(error(path, std::io::Error::last_os_error()));
            }
            if n == 0 {
                return Ok(out);
            }
            let mut at = 0;
            while at < n as usize {
                // The system wrote `n` bytes: entries with their size at 16, their kind at 18 and a name with a zero at its end at 19.
                let (size, kind, name) = unsafe {
                    let e = got.0.as_ptr().add(at) as *const u8;
                    (
                        e.add(16).cast::<u16>().read() as usize,
                        e.add(18).read(),
                        CStr::from_ptr(e.add(19).cast()).to_bytes(),
                    )
                };
                at += size;
                if name == b"." || name == b".." {
                    continue;
                }
                let mut one = DirEntry {
                    name: name.to_vec(),
                    is_file: kind == libc::DT_REG,
                    is_dir: kind == libc::DT_DIR,
                    is_link: kind == libc::DT_LNK,
                };
                if kind == libc::DT_UNKNOWN {
                    if let Ok(m) = std::fs::symlink_metadata(os(&text!(path, "/", name))) {
                        (one.is_file, one.is_dir, one.is_link) =
                            (m.is_file(), m.is_dir(), m.is_symlink());
                    }
                }
                out.push(one);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    pub fn entries(path: &[u8]) -> Result<Vec<DirEntry>, FsError> {
        let mut out = vec![];
        for e in std::fs::read_dir(os(path)).map_err(|e| error(path, e))? {
            let e = e.map_err(|e| error(path, e))?;
            let t = e.file_type().map_err(|e| error(path, e))?;
            out.push(DirEntry {
                name: e.file_name().into_vec(),
                is_file: t.is_file(),
                is_dir: t.is_dir(),
                is_link: t.is_symlink(),
            });
        }
        Ok(out)
    }

    // What the input (0) or the output (1) is connected to
    #[derive(Clone, Default)]
    pub struct Stream {
        pub is_terminal: bool,
        pub is_file: bool,
        pub is_pipe: bool,
        pub device: Int,
        pub inode: Int,
    }
    pub fn stream(n: i32) -> Stream {
        use std::os::fd::FromRawFd;
        let f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(n) });
        let Ok(m) = f.metadata() else {
            return Stream::default();
        };
        let t = m.file_type();
        Stream {
            is_terminal: unsafe { libc::isatty(n) } == 1,
            is_file: t.is_file(),
            is_pipe: t.is_fifo() || t.is_socket(),
            device: m.dev() as Int,
            inode: m.ino() as Int,
        }
    }
}

// ---- the terminal and the rest of the system: `cap Stdio`, `Env`, `Proc`

pub mod io {
    use super::*;
    use std::io::{Read, Write};

    pub fn eprint(s: &[u8]) {
        let _ = std::io::stderr().write_all(&text!(s, "\n"));
    }
    pub fn write(s: &[u8]) -> Result<(), FsError> {
        use std::os::fd::FromRawFd;
        // Without the buffer of `std::io::stdout`, which looks for the last line end in each text.
        let mut out = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(1) });
        out.write_all(s).map_err(|e| FsError {
            msg: text!("standard output: ", fs::reason(&e)),
        })
    }
    // At most `max` bytes. An empty text means the end.
    pub fn read(max: Int) -> Result<Str, FsError> {
        let mut b = vec![0; u(min(max, 1 << 16))];
        let n = std::io::stdin().read(&mut b).map_err(|e| FsError {
            msg: text!("standard input: ", fs::reason(&e)),
        })?;
        b.truncate(n);
        Ok(b)
    }
}
pub mod env {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    pub fn args() -> Vec<Str> {
        std::env::args_os().skip(1).map(|a| a.into_vec()).collect()
    }
    pub fn get(name: &str) -> Option<Str> {
        std::env::var_os(OsStr::from_bytes(name.as_bytes())).map(|v| v.into_vec())
    }
    pub fn cores() -> Int {
        std::thread::available_parallelism().map_or(1, |n| n.get() as Int)
    }
    pub const MACOS: bool = cfg!(target_os = "macos");
}
pub struct Output {
    pub code: Int,
    pub out: Str,
    pub err: Str,
}
// Starts a program with this input, and waits for its end.
pub fn capture(command: &[Str], input: &[u8]) -> Result<Output, FsError> {
    use std::ffi::OsStr;
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new(OsStr::from_bytes(&command[0]))
        .args(command[1..].iter().map(|a| OsStr::from_bytes(a)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| FsError {
            msg: text!(command[0], ": ", fs::reason(&e)),
        })?;
    let mut to = child.stdin.take().unwrap();
    std::thread::scope(|s| {
        s.spawn(move || {
            let _ = to.write_all(input);
        });
        let r = child.wait_with_output().map_err(|e| FsError {
            msg: text!(command[0], ": ", fs::reason(&e)),
        })?;
        Ok(Output {
            code: r.status.code().unwrap_or(128) as Int,
            out: r.stdout,
            err: r.stderr,
        })
    })
}
