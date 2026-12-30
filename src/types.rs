//! Types after resolution, and their memory layout.
use crate::ast::Mode;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum T {
    /// bits, signed
    Int(u8, bool),
    F32, F64, Bool, Char, Str, Unit,
    /// The type of code that never finishes, such as `return`.
    Never,
    List(Rc<T>),
    Soa(Rc<T>),
    /// A fixed number of values, stored in place.
    Array(Rc<T>, usize),
    /// 128 bits of numbers, or with `true` the result of comparing them: a `Mask`.
    Simd(Rc<T>, bool),
    /// id is `module::Name`
    Struct(Rc<str>, Vec<T>),
    /// In written order. The first member is the success value for `?`.
    Union(Vec<T>),
    Fn(Vec<(Mode, T)>, Rc<T>),
    Cap(Rc<str>, Vec<T>),
    /// A bundle of capabilities, sorted by key. The name has no meaning for identity.
    Caps(Rc<str>, Rc<Vec<T>>),
    /// Tasks share a channel, so copying the value copies a handle.
    Chan(Rc<T>),
    Arena,
    /// A syntax tree, in macros.
    Ast,
    /// An address that C code gave out.
    Ptr,
}
pub const INT: T = T::Int(64, true);

fn args(ts: &[T], f: &dyn Fn(&T) -> String) -> String {
    if ts.is_empty() { String::new() } else { format!("<{}>", ts.iter().map(f).collect::<Vec<_>>().join(", ")) }
}
/// Drops the module, and the mark of a name that a macro introduced.
pub fn short(id: &str) -> &str { id.rsplit("::").next().unwrap().split('\'').next().unwrap() }

impl T {
    /// Equal keys mean equal types. Union members are sorted, because their order has no meaning for identity.
    pub fn key(&self) -> String { self.write(true) }
    fn write(&self, key: bool) -> String {
        let w = |t: &T| t.write(key);
        match self {
            T::Int(64, true) => "Int".into(),
            T::Int(b, s) => format!("{}{b}", if *s { "I" } else { "U" }),
            T::F32 => "F32".into(), T::F64 => "F64".into(), T::Bool => "Bool".into(), T::Char => "Char".into(),
            T::Str => "Str".into(), T::Unit => "()".into(), T::Never => "Never".into(), T::Arena => "Arena".into(), T::Ast => "Ast".into(), T::Ptr => "CPtr".into(),
            T::List(t) => format!("[{}]", w(t)),
            T::Soa(t) => format!("SoA<{}>", w(t)),
            T::Array(t, n) => format!("Array<{}, {n}>", w(t)),
            T::Simd(t, mask) => format!("{}<{}, {}>", if *mask { "Mask" } else { "Simd" }, w(t), self.lanes().1),
            T::Chan(t) => format!("Chan<{}>", w(t)),
            T::Struct(n, a) => format!("{}{}", if key { n } else { short(n) }, args(a, &w)),
            T::Cap(n, a) => format!("cap {}{}", if key { n } else { short(n) }, args(a, &w)),
            T::Caps(n, _) if !key => format!("cap {}", short(n)),
            T::Caps(_, ts) => format!("cap {{{}}}", ts.iter().map(w).collect::<Vec<_>>().join(" + ")),
            T::Union(ts) => {
                let mut k: Vec<String> = ts.iter().map(w).collect();
                if key { k.sort(); }
                k.join(" | ")
            }
            T::Fn(ps, r) => format!("(fn({}) -> {})", ps.iter().map(|(m, t)| match m { Mode::Let => w(t), Mode::Inout => format!("inout {}", w(t)), Mode::Sink => format!("sink {}", w(t)) }).collect::<Vec<_>>().join(", "), w(r)),
        }
    }
    pub fn same(&self, o: &T) -> bool { self.key() == o.key() }
    /// The capabilities in a capability or bundle.
    pub fn caps(&self) -> &[T] { match self { T::Cap(..) => std::slice::from_ref(self), T::Caps(_, ts) => ts, _ => &[] } }
    pub fn is_cap(&self) -> bool { matches!(self, T::Cap(..) | T::Caps(..)) }
    /// How a bundle's member is reached: the capability's name in lower case.
    pub fn caps_id(&self) -> &str { match self { T::Cap(n, _) => n, _ => "" } }
    pub fn cap_name(&self) -> String { match self { T::Cap(n, _) => snake(short(n)), _ => String::new() } }
    pub fn is_none(&self) -> bool { matches!(self, T::Struct(n, _) if &**n == "::None") }
    pub fn members(&self) -> Vec<T> { match self { T::Union(ts) => ts.clone(), t => vec![t.clone()] } }
    pub fn union(ts: impl IntoIterator<Item = T>) -> T {
        let mut out: Vec<T> = vec![];
        for t in ts { for m in t.members() { if !matches!(m, T::Never) && !out.iter().any(|o| o.same(&m)) { out.push(m); } } }
        match out.len() { 0 => T::Never, 1 => out.pop().unwrap(), _ => T::Union(out) }
    }
    /// Held in memory and passed by address, instead of in a register.
    pub fn agg(&self) -> bool { matches!(self, T::Str | T::List(_) | T::Soa(_) | T::Array(..) | T::Simd(..) | T::Struct(..) | T::Union(_) | T::Fn(..) | T::Chan(_)) }
    /// How the IR names the lanes of a vector, and how many there are.
    pub fn lanes(&self) -> (char, usize) {
        let T::Simd(t, _) = self else { unreachable!() };
        match &**t { T::Int(8, _) => ('b', 16), T::Int(16, _) => ('h', 8), T::Int(32, _) => ('w', 4), T::F32 => ('s', 4), T::F64 => ('d', 2), _ => ('l', 2) }
    }
    pub fn class(&self) -> char { match self { T::F32 => 's', T::F64 => 'd', _ => 'l' } }
    pub fn float(&self) -> bool { matches!(self, T::F32 | T::F64) }
    pub fn int(&self) -> bool { matches!(self, T::Int(..)) }
}
impl std::fmt::Display for T { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.write(false)) } }

/// `HttpClient` and `HTTPClient` become `http_client`. A word starts at an upper-case letter that follows a lower-case letter
/// or a digit, or that ends a row of upper-case letters because a lower-case letter follows it.
fn snake(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for i in 0..c.len() {
        let starts = i > 0 && c[i].is_uppercase()
            && (c[i - 1].is_lowercase() || c[i - 1].is_numeric() || c[i - 1].is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase()));
        if starts { out.push('_'); }
        out.extend(c[i].to_lowercase());
    }
    out
}
