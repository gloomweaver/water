//! `#import`: runs the C preprocessor and reads declarations out of its output.
//! Functions, structs of plain members, enum values, simple `#define` constants and names of scalar types come through.
//! Everything else is skipped, and a function that needs something unsupported says so when it is called.
use crate::ast::*;
use crate::gen::Decl;
use crate::reader::Pos;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum CTy {
    Void, Bool, F32, F64,
    /// Bits, and whether it is signed.
    Int(u8, bool),
    /// What it points to, and whether that is `const`.
    Ptr(Box<CTy>, bool),
    Fun(Box<(Vec<CTy>, CTy, bool)>),
    /// While reading, `struct tag`. Afterwards, the name of a struct in the same module.
    Struct(String),
    /// Something that Water has no type for: a description, and perhaps `, which ...`.
    Other(String, String),
}
/// `home` is the module that has the structs.
pub struct CFun { pub home: String, pub sym: String, pub params: Vec<CTy>, pub ret: CTy, pub variadic: bool }

#[derive(Clone, Debug, PartialEq)]
enum Tok { Id(String), Num(String), Str(String), Chr(String), Op(String) }

fn lex(s: &str) -> Vec<Tok> {
    let (b, mut i, mut out) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        let c = b[i];
        let from = i;
        if c.is_ascii_whitespace() { i += 1; continue; }
        if c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c >= 128 {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 128) { i += 1; }
            out.push(Tok::Id(s[from..i].into()));
        } else if c.is_ascii_digit() || c == b'.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || matches!(b[i], b'+' | b'-') && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P') && !s[from..i].starts_with("0x")) { i += 1; }
            out.push(Tok::Num(s[from..i].into()));
        } else if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c { i += 1 + (b[i] == b'\\') as usize; }
            let t = s.get(from + 1..i.min(b.len())).unwrap_or("").to_string();
            i += 1;
            out.push(if c == b'"' { Tok::Str(t) } else { Tok::Chr(t) });
        } else {
            let two = s.get(i..i + 2).unwrap_or("");
            let n = if s[i..].starts_with("...") { 3 } else if ["<<", ">>", "<=", ">=", "==", "!=", "&&", "||", "->"].contains(&two) { 2 } else { 1 };
            i += n;
            out.push(Tok::Op(s[from..i].into()));
        }
    }
    out
}

/// The bytes of a C string or character literal.
fn c_bytes(s: &str) -> Vec<u8> {
    let (b, mut i, mut out) = (s.as_bytes(), 0, vec![]);
    while i < b.len() {
        if b[i] != b'\\' || i + 1 >= b.len() { out.push(b[i]); i += 1; continue; }
        i += 2;
        match b[i - 1] {
            b'n' => out.push(10), b'r' => out.push(13), b't' => out.push(9), b'a' => out.push(7), b'b' => out.push(8), b'f' => out.push(12), b'v' => out.push(11), b'e' => out.push(27),
            b'x' => { let mut v = 0u8; while i < b.len() && b[i].is_ascii_hexdigit() { v = v.wrapping_mul(16).wrapping_add((b[i] as char).to_digit(16).unwrap() as u8); i += 1; } out.push(v); }
            b'0'..=b'7' => { let mut v = b[i - 1] - b'0'; for _ in 0..2 { if i < b.len() && (b'0'..=b'7').contains(&b[i]) { v = v.wrapping_mul(8).wrapping_add(b[i] - b'0'); i += 1; } } out.push(v); }
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct P {
    t: Vec<Tok>, p: usize,
    /// Members by `struct tag`, or why Water cannot use the struct.
    structs: HashMap<String, Result<Vec<(String, CTy)>, String>>,
    /// Whether the last declarator had `[`, and whether `#pragma pack` is on.
    array: bool, packed: bool,
    types: HashMap<String, CTy>, consts: HashMap<String, i128>, defines: HashMap<String, Vec<Tok>>, funs: HashMap<String, Rc<CFun>>,
}
type Try<T> = Option<T>;

impl P {
    fn is(&self, s: &str) -> bool { self.is_at(s, 0) }
    fn is_at(&self, s: &str, k: usize) -> bool { matches!(self.t.get(self.p + k), Some(Tok::Op(x) | Tok::Id(x)) if x == s) }
    fn eat(&mut self, s: &str) -> bool { let y = self.is(s); self.p += y as usize; y }
    fn id(&self) -> Try<String> { if let Some(Tok::Id(s)) = self.t.get(self.p) { Some(s.clone()) } else { None } }
    /// Skips a bracketed group that starts here.
    fn skip_group(&mut self) {
        let mut d = 0;
        while let Some(t) = self.t.get(self.p) {
            self.p += 1;
            if let Tok::Op(o) = t { match o.as_str() { "(" | "[" | "{" => d += 1, ")" | "]" | "}" => d -= 1, _ => {} } }
            if d <= 0 { return; }
        }
    }
    /// Attributes, `asm("name")` and similar. Returns the name.
    fn extras(&mut self) -> Option<String> {
        let mut sym = None;
        while let Some(w) = self.id() {
            match w.as_str() {
                "__attribute__" | "__attribute" | "__declspec" | "_Alignas" | "__nonnull" => { self.p += 1; if self.is("(") { self.skip_group(); } }
                "asm" | "__asm__" | "__asm" => {
                    self.p += 1;
                    let from = self.p;
                    if self.is("(") { self.skip_group(); }
                    sym = Some(self.t[from..self.p].iter().filter_map(|t| if let Tok::Str(s) = t { Some(s.as_str()) } else { None }).collect::<String>());
                }
                "__extension__" | "__restrict" | "__restrict__" | "restrict" => self.p += 1,
                _ => break,
            }
        }
        sym
    }

    /// Declaration specifiers: the type, whether it is `const`, and whether this is a `typedef`.
    fn specs(&mut self) -> Try<(CTy, bool, bool)> {
        let (mut ty, mut konst, mut typedef) = (None, false, false);
        let mut words: Vec<String> = vec![];
        loop {
            self.extras();
            let Some(w) = self.id() else { break };
            match w.as_str() {
                "typedef" => typedef = true,
                "const" | "__const" | "__const__" => konst = true,
                "extern" | "static" | "inline" | "__inline" | "__inline__" | "_Noreturn" | "register" | "volatile" | "__volatile__" | "_Thread_local" | "__thread" | "noreturn" | "auto" => {}
                "void" | "char" | "short" | "int" | "long" | "signed" | "__signed__" | "__signed" | "unsigned" | "float" | "double" | "_Bool" | "bool" | "_Complex" | "__int128" => words.push(w),
                "struct" | "union" => {
                    let from = self.p;
                    self.p += 1;
                    self.extras();
                    let name = self.id();
                    if name.is_some() { self.p += 1; }
                    let key = format!("{w} {}", name.unwrap_or_else(|| format!("#{from}")));
                    if self.is("{") {
                        let mut ms = self.members();
                        self.extras();
                        let odd = |t: &Tok| matches!(t, Tok::Id(s) if ["packed", "align", "Align", "vector_size"].iter().any(|w| s.contains(w)));
                        if w == "union" { ms = Err(", which is a union".into()); }
                        else if self.packed || self.t[from..self.p].iter().any(odd) { ms = Err(", which has an unusual layout".into()); }
                        self.structs.insert(key.clone(), ms);
                    }
                    ty = Some(CTy::Struct(key));
                    continue;
                }
                "enum" => {
                    self.p += 1;
                    self.extras();
                    if self.id().is_some() { self.p += 1; }
                    let mut t = CTy::Int(32, true);
                    if self.eat(":") { t = self.specs()?.0; }
                    if self.eat("{") { self.enumerators()?; }
                    ty = Some(t);
                    continue;
                }
                "typeof" | "__typeof__" | "__typeof" | "_Atomic" => { self.p += 1; if self.is("(") { self.skip_group(); } ty = Some(CTy::Other(w, String::new())); continue; }
                _ => {
                    if ty.is_some() || !words.is_empty() { break; }
                    let t = match self.types.get(&w) { Some(t) => t.clone(), None if w.starts_with("__builtin") || w.starts_with("_Float") || w.starts_with("__SV") || w.starts_with("__ev") => CTy::Other(w, String::new()), None => return None };
                    ty = Some(t);
                }
            }
            self.p += 1;
        }
        let has = |s: &str| words.iter().any(|w| w == s);
        if !words.is_empty() {
            let signed = !has("unsigned");
            ty = Some(if has("_Complex") || has("__int128") || has("double") && has("long") { CTy::Other(words.join(" "), String::new()) }
                else if has("void") { CTy::Void } else if has("_Bool") || has("bool") { CTy::Bool } else if has("float") { CTy::F32 } else if has("double") { CTy::F64 }
                // Plain `char` counts as signed, which matters only when it is returned.
                else if has("char") { CTy::Int(8, signed) } else if has("short") { CTy::Int(16, signed) } else if has("long") { CTy::Int(64, signed) } else { CTy::Int(32, signed) });
        }
        ty.map(|t| (t, konst, typedef))
    }
    /// The members between `{` and `}`.
    fn members(&mut self) -> Result<Vec<(String, CTy)>, String> {
        let from = self.p + 1;
        self.skip_group();
        let end = std::mem::replace(&mut self.p, from);
        let mut out = vec![];
        let r = self.member_list(end - 1, &mut out);
        self.p = end;
        match r { None => Err(", which has a member that this version cannot read".into()), Some(Err(e)) => Err(format!(", which has {e}")), Some(Ok(())) if out.is_empty() => Err(", which has no members".into()), _ => Ok(out) }
    }
    fn member_list(&mut self, end: usize, out: &mut Vec<(String, CTy)>) -> Try<Result<(), &'static str>> {
        while self.p < end {
            let (base, konst, _) = self.specs()?;
            if self.is(";") { return Some(Err("a member without a name")); }
            loop {
                self.array = false;
                let (name, ty) = self.declarator(base.clone(), konst, 0)?;
                if self.array { return Some(Err("an array")); }
                if self.is(":") { return Some(Err("a bit field")); }
                self.extras();
                out.push((name?, ty));
                if self.eat(";") { break; }
                if !self.eat(",") { return None; }
            }
        }
        Some(Ok(()))
    }
    fn enumerators(&mut self) -> Try<()> {
        let mut next = Some(0);
        while !self.eat("}") {
            let n = self.id()?;
            self.p += 1;
            self.extras();
            if self.eat("=") {
                let from = self.p;
                let mut d = 0;
                while d > 0 || !self.is(",") && !self.is("}") {
                    match self.t.get(self.p)? { Tok::Op(o) if o == "(" => d += 1, Tok::Op(o) if o == ")" => d -= 1, _ => {} }
                    self.p += 1;
                }
                next = self.eval(&self.t[from..self.p], 0);
            }
            if let Some(v) = next { self.consts.insert(n, v); }
            next = next.map(|v| v + 1);
            self.eat(",");
        }
        Some(())
    }
    /// A name, if there is one, and the type around it.
    fn declarator(&mut self, base: CTy, konst: bool, depth: u32) -> Try<(Option<String>, CTy)> {
        if depth > 50 { return None; }
        let (mut ty, mut konst) = (base, konst);
        loop {
            self.extras();
            if self.eat("*") { ty = CTy::Ptr(Box::new(ty), konst); konst = false; }
            else if self.is("^") { self.p += 1; ty = CTy::Other("block".into(), String::new()); }
            else if ["const", "__const", "volatile", "_Nullable", "_Nonnull", "_Null_unspecified", "__volatile__"].iter().any(|w| self.is(w)) { konst |= self.is("const") || self.is("__const"); self.p += 1; }
            else { break; }
        }
        // `(` starts a nested declarator, unless parameters follow at once.
        let nested = self.is("(") && (self.is_at("*", 1) || self.is_at("(", 1) || self.is_at("^", 1) || self.is_at("__attribute__", 1)
            || matches!(self.t.get(self.p + 1), Some(Tok::Id(w)) if !self.types.contains_key(w) && !["void", "char", "short", "int", "long", "signed", "unsigned", "float", "double", "_Bool", "const", "struct", "union", "enum", "volatile", "register"].contains(&w.as_str())));
        let mut inner = None;
        let mut name = None;
        if nested { inner = Some(self.p + 1); self.skip_group(); } else if let Some(n) = self.id() { self.p += 1; name = Some(n); }
        ty = self.suffix(ty, konst, depth)?;
        if let Some(i) = inner {
            let end = std::mem::replace(&mut self.p, i);
            let r = self.declarator(ty, false, depth + 1)?;
            self.p = end;
            return Some(r);
        }
        Some((name, ty))
    }
    fn suffix(&mut self, ty: CTy, konst: bool, depth: u32) -> Try<CTy> {
        if self.is("[") {
            self.array = true;
            self.skip_group();
            // Arrays appear only as parameters or behind pointers, where they act as pointers to the element.
            let e = self.suffix(ty, konst, depth)?;
            return Some(CTy::Ptr(Box::new(e), konst));
        }
        if !self.is("(") { return Some(ty); }
        self.p += 1;
        let (mut ps, mut variadic) = (vec![], false);
        if self.is("void") && self.is_at(")", 1) { self.p += 1; }
        while !self.eat(")") {
            if self.eat("...") { variadic = true; continue; }
            let (t, k, _) = self.specs()?;
            let (_, t) = self.declarator(t, k, depth + 1)?;
            self.extras();
            ps.push(if let CTy::Fun(_) = t { CTy::Ptr(Box::new(t), false) } else { t });
            if !self.eat(",") && !self.is(")") { return None; }
        }
        Some(CTy::Fun(Box::new((ps, ty, variadic))))
    }
    fn declaration(&mut self) -> Try<()> {
        if self.is("_Static_assert") || self.is("static_assert") { return None; }
        let (base, konst, typedef) = self.specs()?;
        while !self.eat(";") {
            let (name, ty) = self.declarator(base.clone(), konst, 0)?;
            let sym = self.extras();
            let name = name?;
            if typedef { self.types.insert(name, ty); }
            else if let CTy::Fun(f) = ty {
                let (params, ret, variadic) = *f;
                // An `asm` name is the linker's name, which has an extra `_` on macOS. qbe adds that one itself.
                let sym = sym.map_or(name.clone(), |s| if cfg!(target_os = "macos") { s.strip_prefix('_').unwrap_or(&s).into() } else { s });
                self.funs.insert(name, Rc::new(CFun { home: String::new(), sym, params, ret, variadic }));
            }
            if self.is("{") { self.skip_group(); return Some(()); }
            if self.is("=") { return None; }
            if !self.eat(",") && !self.is(";") { return None; }
        }
        Some(())
    }
    /// Reads all declarations, and steps over the ones it does not understand.
    fn all(&mut self) {
        while self.p < self.t.len() {
            let from = self.p;
            if self.eat(";") { continue; }
            if self.eat("__water_pack") { self.packed = self.is("on"); self.p += 1; continue; }
            if self.declaration().is_none() {
                self.p = from;
                while self.p < self.t.len() {
                    if self.eat(";") { break; }
                    let body = self.is("{");
                    if body || self.is("(") || self.is("[") { self.skip_group(); } else { self.p += 1; }
                    if body && !self.is(";") && !self.is("__attribute__") && self.id().is_none_or(|w| ["extern", "static", "typedef", "__extension__", "struct", "enum", "union"].contains(&w.as_str())) { break; }
                }
            }
        }
    }

    /// The value of an integer constant expression.
    fn eval(&self, t: &[Tok], depth: u32) -> Option<i128> {
        let mut i = 0;
        let v = self.binary(t, &mut i, 0, depth)?;
        (i == t.len()).then_some(v)
    }
    fn binary(&self, t: &[Tok], i: &mut usize, lv: usize, depth: u32) -> Option<i128> {
        const L: &[&[&str]] = &[&["||"], &["&&"], &["|"], &["^"], &["&"], &["==", "!="], &["<", ">", "<=", ">="], &["<<", ">>"], &["+", "-"], &["*", "/", "%"]];
        if depth > 60 { return None; }
        let Some(ops) = L.get(lv) else { return self.unary(t, i, depth) };
        let mut a = self.binary(t, i, lv + 1, depth)?;
        while let Some(Tok::Op(o)) = t.get(*i).filter(|x| matches!(x, Tok::Op(o) if ops.contains(&o.as_str()))) {
            *i += 1;
            let b = self.binary(t, i, lv + 1, depth)?;
            let sh = || u32::try_from(b).ok().filter(|b| *b < 64);
            a = match o.as_str() {
                "||" => (a != 0 || b != 0) as i128, "&&" => (a != 0 && b != 0) as i128, "|" => a | b, "^" => a ^ b, "&" => a & b,
                "==" => (a == b) as i128, "!=" => (a != b) as i128, "<" => (a < b) as i128, ">" => (a > b) as i128, "<=" => (a <= b) as i128, ">=" => (a >= b) as i128,
                "<<" => a << sh()?, ">>" => a >> sh()?, "+" => a + b, "-" => a - b, "*" => a.checked_mul(b)?, "/" => a.checked_div(b)?, _ => a.checked_rem(b)?,
            };
            if a.abs() >= 1 << 64 { return None; }
        }
        Some(a)
    }
    fn unary(&self, t: &[Tok], i: &mut usize, depth: u32) -> Option<i128> {
        *i += 1;
        match t.get(*i - 1)? {
            Tok::Op(o) if o == "-" => Some(-self.unary(t, i, depth + 1)?),
            Tok::Op(o) if o == "+" => self.unary(t, i, depth + 1),
            // Wide enough for an int; the type of the operand is not tracked.
            Tok::Op(o) if o == "~" => Some(!self.unary(t, i, depth + 1)?),
            Tok::Op(o) if o == "!" => Some((self.unary(t, i, depth + 1)? == 0) as i128),
            Tok::Op(o) if o == "(" => { let v = self.binary(t, i, 0, depth + 1)?; *i += 1; matches!(t.get(*i - 1), Some(Tok::Op(o)) if o == ")").then_some(v) }
            Tok::Num(n) => {
                let s = n.trim_end_matches(['u', 'U', 'l', 'L']).to_lowercase();
                if let Some(h) = s.strip_prefix("0x") { i128::from_str_radix(h, 16).ok() }
                else if let Some(b) = s.strip_prefix("0b") { i128::from_str_radix(b, 2).ok() }
                else if s.len() > 1 && s.starts_with('0') { i128::from_str_radix(&s, 8).ok() } else { s.parse().ok() }
            }
            Tok::Chr(s) => match c_bytes(s)[..] { [b] => Some(b as i8 as i128), _ => None },
            Tok::Id(n) => self.consts.get(n).copied().or_else(|| self.eval(self.defines.get(n)?, depth + 1)),
            _ => None,
        }
    }
    /// The value of a `#define` as a Water expression.
    fn constant(&self, t: &[Tok], depth: u32) -> Option<(Option<&'static str>, ExprKind)> {
        if t.is_empty() || depth > 20 { return None; }
        if let Some(v) = self.eval(t, 0) { return integer(v); }
        match t {
            [Tok::Id(n)] => self.constant(self.defines.get(n)?, depth + 1),
            [Tok::Op(a), inner @ .., Tok::Op(b)] if a == "(" && b == ")" => self.constant(inner, depth + 1),
            [Tok::Op(m), Tok::Num(n)] if m == "-" => { let (t, e) = self.constant(&[Tok::Num(n.clone())], depth)?; Some((t, ExprKind::Un("neg".into(), Box::new(Expr { pos: Pos::default(), kind: e })))) }
            [Tok::Num(n)] if !n.starts_with("0x") => { let v: f64 = n.trim_end_matches(['f', 'F', 'l', 'L']).parse().ok().filter(|v: &f64| v.is_finite())?; Some((Some("F64"), ExprKind::Num(format!("{v:?}")))) }
            _ => {
                let mut b = vec![];
                for x in t { match x { Tok::Str(s) => b.extend(c_bytes(s)), Tok::Id(n) => match self.constant(self.defines.get(n)?, depth + 1)?.1 { ExprKind::Str(s) => b.extend(crate::reader::unescape(&s).into_bytes()), _ => return None }, _ => return None } }
                let s = String::from_utf8(b).ok()?;
                let q: String = s.chars().map(|c| match c { '"' | '\\' => format!("\\{c}"), ' '..='~' => c.to_string(), _ => format!("\\u{{{:x}}}", c as u32) }).collect();
                Some((None, ExprKind::Str(format!("\"{q}\""))))
            }
        }
    }
}
fn integer(v: i128) -> Option<(Option<&'static str>, ExprKind)> {
    let num = |v: i128| ExprKind::Num(v.to_string());
    if v < i64::MIN as i128 || v > u64::MAX as i128 { None }
    else if v < 0 { Some((None, ExprKind::Un("neg".into(), Box::new(Expr { pos: Pos::default(), kind: num(-v) })))) }
    else { Some(((v > i64::MAX as i128).then_some("U64"), num(v))) }
}

/// Gives structs their Water names, and explains those that Water cannot use.
struct Names<'a> { structs: &'a HashMap<String, Result<Vec<(String, CTy)>, String>>, names: HashMap<String, String> }
impl Names<'_> {
    fn fix(&self, t: &CTy) -> CTy {
        match t {
            CTy::Struct(k) => match self.problem(k, 0) {
                Some(why) => CTy::Other(if k.contains('#') { "struct".into() } else { k.clone() }, why),
                None => CTy::Struct(self.names[k].clone()),
            },
            CTy::Ptr(t, k) => CTy::Ptr(Box::new(self.fix(t)), *k),
            CTy::Fun(f) => CTy::Fun(Box::new((f.0.iter().map(|t| self.fix(t)).collect(), self.fix(&f.1), f.2))),
            t => t.clone(),
        }
    }
    fn problem(&self, k: &str, depth: u32) -> Option<String> {
        match self.structs.get(k) {
            None => Some(", whose members the header does not show".into()),
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(ms)) => ms.iter().find_map(|(n, t)| match t {
                CTy::Struct(k) if depth < 50 => self.problem(k, depth + 1).map(|_| format!(", whose member `{n}` has no Water type")),
                t if t.water().is_some() => None,
                _ => Some(format!(", whose member `{n}` has no Water type")),
            }).or_else(|| (!self.names.contains_key(k)).then(|| ", which has no name".into())),
        }
    }
}

impl CTy {
    /// The Water name for a scalar C type.
    pub fn water(&self) -> Option<&'static str> {
        Some(match self {
            CTy::Bool => "Bool", CTy::F32 => "F32", CTy::F64 => "F64", CTy::Ptr(..) => "CPtr",
            CTy::Int(8, true) => "I8", CTy::Int(16, true) => "I16", CTy::Int(32, true) => "I32", CTy::Int(_, true) => "Int",
            CTy::Int(8, _) => "U8", CTy::Int(16, _) => "U16", CTy::Int(32, _) => "U32", CTy::Int(..) => "U64",
            _ => return None,
        })
    }
}

/// The declarations in a header. `flags` may hold `-I` directories.
pub fn import(header: &str, dir: &Path, flags: &[String], home: &str, pos: Pos) -> Result<HashMap<String, Decl>, String> {
    let cc = std::env::var("CC").unwrap_or("cc".into());
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let mut c = Command::new(&cc).args(["-E", "-dD", "-x", "c"]).arg("-I").arg(dir).args(flags.iter().filter(|f| f.starts_with("-I"))).arg("-")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("cannot run {cc}: {e}"))?;
    let _ = c.stdin.take().unwrap().write_all(format!("#include \"{header}\"\n").as_bytes());
    let out = c.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() { return Err(format!("cannot read C header: {}", String::from_utf8_lossy(&out.stderr).lines().find(|l| l.contains("error")).unwrap_or("the preprocessor failed"))); }
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut p, mut code) = (P::default(), String::new());
    let mut order = vec![];
    for l in text.lines() {
        if let Some(d) = l.strip_prefix("#define ") {
            let n = d.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(d.len());
            if !d[n..].starts_with('(') { p.defines.insert(d[..n].into(), lex(&d[n..])); order.push(d[..n].to_string()); }
        } else if let Some(n) = l.strip_prefix("#undef ") { p.defines.remove(n.trim()); }
        else if let Some(a) = l.strip_prefix("#pragma pack").map(|a| a.trim().trim_start_matches('(').trim_end_matches(')')) {
            code.push_str(if a.is_empty() || a.starts_with("pop") { "__water_pack off\n" } else { "__water_pack on\n" });
        }
        else if !l.starts_with('#') { code.push_str(l); code.push('\n'); }
    }
    p.t = lex(&code);
    p.all();
    let mut out = HashMap::new();
    let at = |kind| Expr { pos, kind };
    let ty = |n: &str| Ty::Path(pos, n.into(), vec![], 0);
    let mut names: HashMap<String, String> = HashMap::new();
    let mut types: Vec<_> = p.types.iter().collect();
    types.sort_by_key(|t| t.0);
    for k in p.structs.keys() {
        let tag = k.split(' ').nth(1).unwrap();
        // `typedef struct { ... } name;` gives an anonymous struct its name. Struct tags may equal other names in C.
        if tag.starts_with('#') { if let Some((n, _)) = types.iter().find(|(_, t)| **t == CTy::Struct(k.clone())) { names.insert(k.clone(), n.to_string()); } }
        else {
            let taken = p.funs.contains_key(tag) || p.consts.contains_key(tag) || p.types.get(tag).is_some_and(|t| *t != CTy::Struct(k.clone()));
            names.insert(k.clone(), if taken { format!("struct_{tag}") } else { tag.into() });
        }
    }
    let names = Names { structs: &p.structs, names };
    for (k, ms) in &p.structs {
        let (Ok(ms), CTy::Struct(n)) = (ms, names.fix(&CTy::Struct(k.clone()))) else { continue };
        let fields = ms.iter().map(|(f, t)| {
            let t = match names.fix(t) { CTy::Struct(s) => ty(&s), t => ty(t.water().unwrap()) };
            Field { name: Name { s: f.clone(), mark: 0, pos }, ty: t, default: None }
        }).collect();
        out.insert(n, Decl::Struct(Rc::new((vec![], fields, HashMap::new()))));
    }
    for (n, t) in &types {
        let w = match names.fix(t) { CTy::Struct(s) if s == **n => continue, CTy::Struct(s) => s, t => match t.water() { Some(w) => w.into(), None => continue } };
        out.insert(n.to_string(), Decl::Alias(Rc::new((vec![], ty(&w)))));
    }
    let funs: HashMap<String, Rc<CFun>> = p.funs.iter().map(|(n, f)| (n.clone(), Rc::new(CFun { home: home.into(), sym: f.sym.clone(), params: f.params.iter().map(|t| names.fix(t)).collect(), ret: names.fix(&f.ret), variadic: f.variadic }))).collect();
    for (n, v) in &p.consts { if let Some((t, e)) = integer(*v) { out.insert(n.clone(), Decl::Const(Rc::new((t.map(ty), at(e))))); } }
    for n in &order {
        let Some(d) = p.defines.get(n) else { continue };
        if let Some((t, e)) = p.constant(d, 0) { out.insert(n.clone(), Decl::Const(Rc::new((t.map(ty), at(e))))); }
        else if let [Tok::Id(f)] = &d[..] { if let Some(f) = funs.get(f) { out.insert(n.clone(), Decl::C(f.clone())); } }
    }
    for (n, f) in funs { out.insert(n, Decl::C(f)); }
    Ok(out)
}
