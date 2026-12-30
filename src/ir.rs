//! Water IR: what the compiler writes and every backend reads. `docs/ir.md` describes it.
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class { W, L, S, D }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Val<'a> {
    Reg(u32),
    /// A number, or the bits of a floating point number.
    Num(i64),
    Sym(&'a str),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp { Eq, Ne, Slt, Sle, Sgt, Sge, Ult, Ule, Ugt, Uge }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin { Add, Sub, Mul, Div, Rem, Udiv, Urem, And, Or, Xor, Shl, Shr, Sar, Cmp(Cmp, Class) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Un { Copy, Neg, Extsb, Extub, Extsh, Extuh, Extsw, Extuw, Exts, Truncd, Sltof, Ultof, Stosi, Stoui, Dtosi, Dtoui }
/// How many bytes to read or write, and for reads whether to repeat the sign.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mem { B(bool), H(bool), W(bool), L, S, D }
#[derive(Debug)]
pub enum Ins<'a> {
    Alloc(u32, u32),
    Bin(u32, Class, Bin, Val<'a>, Val<'a>),
    Un(u32, Class, Un, Val<'a>),
    Load(u32, Class, Mem, Val<'a>),
    Store(Mem, Val<'a>, Val<'a>),
    /// From, to, bytes
    Blit(Val<'a>, Val<'a>, u32),
    Call(Option<(u32, Class)>, Val<'a>, Vec<(Class, Val<'a>)>),
}
#[derive(Debug)]
pub enum End<'a> { Ret(Option<Val<'a>>), Jmp(u32), Jnz(Val<'a>, u32, u32), Hlt }
#[derive(Debug)]
pub struct Block<'a> { pub label: &'a str, pub ins: Vec<Ins<'a>>, pub end: End<'a> }
#[derive(Debug)]
pub struct Fun<'a> {
    pub name: &'a str, pub export: bool, pub ret: Option<Class>, pub params: Vec<(Class, u32)>, pub blocks: Vec<Block<'a>>,
    /// The name and class of each register.
    pub regs: Vec<(&'a str, Class)>,
}
#[derive(Debug, PartialEq)]
pub enum Item<'a> { Bytes(Vec<u8>), Long(i64), Sym(&'a str), Zeros(usize) }
#[derive(Debug)]
pub struct Data<'a> { pub name: &'a str, pub align: u32, pub items: Vec<Item<'a>> }
#[derive(Debug, Default)]
pub struct Module<'a> { pub data: Vec<Data<'a>>, pub funs: Vec<Fun<'a>> }

/// The lines of C that go with a program, without their mark.
pub fn c_part(ir: &str) -> String { ir.lines().filter_map(|l| l.strip_prefix("c ")).fold(String::new(), |o, l| o + l + "\n") }

/// The program for QBE. It has no lines of C, and on x86-64 it leaves open what a float gives that does not fit an integer.
pub fn qbe(ir: &str) -> String {
    let mut o = String::with_capacity(ir.len());
    for l in ir.split_inclusive('\n') {
        if l.starts_with("c ") { continue; }
        if cfg!(target_arch = "x86_64") {
            if let Some((to, op, x)) = ["stosi", "stoui", "dtosi", "dtoui"].iter().find_map(|op| l.split_once(&format!("=l {op} ")).map(|(to, x)| (to, op, x))) {
                writeln!(o, "{to}=l call $rt_{op}({} {})", &op[..1], x.trim_end()).unwrap();
                continue;
            }
        }
        // Nothing may write to it, as with the other backends.
        if cfg!(target_os = "linux") && l.starts_with("data ") { o.push_str("section \".data.rel.ro\" \"aw\"\n"); }
        o.push_str(l);
    }
    o
}

struct P<'a> { s: &'a str, i: usize, line: usize }
type R<X> = Result<X, String>;

impl<'a> P<'a> {
    fn err<X>(&self, m: impl std::fmt::Display) -> R<X> { Err(format!("IR line {}: {m}", self.line)) }
    fn blank(&mut self) { let b = self.s.as_bytes(); while self.i < b.len() && (b[self.i] == b' ' || b[self.i] == b'\t') { self.i += 1; } }
    fn peek(&self) -> u8 { self.s.as_bytes().get(self.i).copied().unwrap_or(0) }
    fn eat(&mut self, c: u8) -> bool { self.blank(); if self.peek() == c { self.i += 1; self.line += (c == b'\n') as usize; true } else { false } }
    fn need(&mut self, c: u8) -> R<()> { if self.eat(c) { Ok(()) } else { let e = c.escape_ascii().to_string(); self.err(format!("expected `{e}`")) } }
    /// Letters, digits, `_`, `.` and `-`
    fn word(&mut self) -> &'a str {
        self.blank();
        let (b, from) = (self.s.as_bytes(), self.i);
        while self.i < b.len() && (b[self.i].is_ascii_alphanumeric() || matches!(b[self.i], b'_' | b'.' | b'-')) { self.i += 1; }
        &self.s[from..self.i]
    }
    fn name(&mut self, mark: u8) -> R<&'a str> { self.need(mark)?; let w = self.word(); if w.is_empty() { self.err("a name is missing") } else { Ok(w) } }
    fn int(&mut self) -> R<i64> {
        let w = self.word();
        // Unsigned numbers above the signed range stand for the same bits.
        w.parse::<i64>().or_else(|_| w.parse::<u64>().map(|n| n as i64)).or_else(|_| self.err(format!("`{w}` is not a number")))
    }
    fn size(&mut self) -> R<u32> { let n = self.int()?; u32::try_from(n).or_else(|_| self.err("this size is out of range")) }
    fn class(&mut self) -> R<Class> { let w = self.word(); class(w).map_or_else(|| self.err(format!("`{w}` is not a class")), Ok) }
}
fn class(w: &str) -> Option<Class> { Some(match w { "w" => Class::W, "l" => Class::L, "s" => Class::S, "d" => Class::D, _ => return None }) }

struct F<'a> { regs: Vec<(&'a str, Class)>, known: HashMap<&'a str, u32>, defined: Vec<bool>, labels: HashMap<&'a str, u32>, placed: Vec<&'a str>, wanted: Vec<(&'a str, usize)> }
impl<'a> F<'a> {
    fn reg(&mut self, n: &'a str) -> u32 {
        if let Some(r) = self.known.get(n) { return *r; }
        let r = self.regs.len() as u32;
        self.known.insert(n, r); self.regs.push((n, Class::L)); self.defined.push(false);
        r
    }
    fn def(&mut self, p: &P<'a>, n: &'a str, c: Class) -> R<u32> {
        let r = self.reg(n);
        if std::mem::replace(&mut self.defined[r as usize], true) { return p.err(format!("%{n} is set twice")); }
        self.regs[r as usize].1 = c;
        Ok(r)
    }
    fn val(&mut self, p: &mut P<'a>) -> R<Val<'a>> {
        p.blank();
        Ok(match p.peek() { b'%' => { let n = p.name(b'%')?; Val::Reg(self.reg(n)) } b'$' => Val::Sym(p.name(b'$')?), _ => Val::Num(p.int()?) })
    }
    fn target(&mut self, p: &mut P<'a>) -> R<u32> {
        let n = p.name(b'@')?;
        let k = self.wanted.len() as u32;
        let id = *self.labels.entry(n).or_insert(k);
        if id == k { self.wanted.push((n, p.line)); }
        Ok(id)
    }
}

pub fn parse(s: &str) -> R<Module<'_>> {
    let (mut p, mut m) = (P { s, i: 0, line: 1 }, Module::default());
    while p.i < s.len() {
        if p.eat(b'\n') { continue; }
        match p.word() {
            "c" => { while p.i < s.len() && p.peek() != b'\n' { p.i += 1; } }
            "data" => { let d = data(&mut p)?; m.data.push(d); }
            "export" => { if p.word() != "function" { return p.err("expected `function`"); } let f = function(&mut p, true)?; m.funs.push(f); }
            "function" => { let f = function(&mut p, false)?; m.funs.push(f); }
            w => return p.err(format!("unexpected `{w}`")),
        }
        p.need(b'\n')?;
    }
    Ok(m)
}

fn data<'a>(p: &mut P<'a>) -> R<Data<'a>> {
    let name = p.name(b'$')?;
    p.need(b'=')?;
    let align = match p.word() { "align" => p.size()?, "" => 1, w => return p.err(format!("unexpected `{w}`")) };
    p.need(b'{')?;
    let mut items = vec![];
    loop {
        match p.word() {
            "b" if p.eat(b'"') => {
                let (b, mut o) = (p.s.as_bytes(), vec![]);
                loop {
                    match p.peek() {
                        b'"' => { p.i += 1; break; }
                        b'\\' => {
                            let Some(n) = p.s.get(p.i + 1..p.i + 4).and_then(|d| u8::from_str_radix(d, 8).ok()) else { return p.err("a `\\` needs three octal digits") };
                            o.push(n); p.i += 4;
                        }
                        0 | b'\n' => return p.err("this text has no end"),
                        _ => { o.push(b[p.i]); p.i += 1; }
                    }
                }
                items.push(Item::Bytes(o));
            }
            "b" => { let n = p.int()?; items.push(Item::Bytes(vec![n as u8])); }
            "l" => { p.blank(); items.push(if p.peek() == b'$' { Item::Sym(p.name(b'$')?) } else { Item::Long(p.int()?) }); }
            "z" => items.push(Item::Zeros(p.size()? as usize)),
            w => return p.err(format!("`{w}` cannot be in data")),
        }
        if !p.eat(b',') { break; }
    }
    p.need(b'}')?;
    Ok(Data { name, align, items })
}

fn function<'a>(p: &mut P<'a>, export: bool) -> R<Fun<'a>> {
    p.blank();
    let ret = if p.peek() == b'$' { None } else { Some(p.class()?) };
    let name = p.name(b'$')?;
    let mut f = F { regs: vec![], known: HashMap::new(), defined: vec![], labels: HashMap::new(), placed: vec![], wanted: vec![] };
    let mut params = vec![];
    p.need(b'(')?;
    while !p.eat(b')') {
        if !params.is_empty() { p.need(b',')?; }
        let c = p.class()?;
        let n = p.name(b'%')?;
        params.push((c, f.def(p, n, c)?));
    }
    p.need(b'{')?;
    p.need(b'\n')?;
    // Labels get numbers in the order in which something names them, and `order` turns those into positions.
    let (mut blocks, mut order): (Vec<Block>, Vec<u32>) = (vec![], vec![]);
    let mut open: Option<(&str, Vec<Ins>)> = None;
    loop {
        p.blank();
        if p.eat(b'}') { break; }
        if p.peek() == b'@' {
            let at = p.i;
            let n = p.name(b'@')?;
            p.i = at;
            let id = f.target(p)?;
            if order.contains(&id) && f.placed.contains(&n) { return p.err(format!("@{n} is placed twice")); }
            f.placed.push(n);
            order.push(id);
            if let Some((label, ins)) = open.take() { blocks.push(Block { label, ins, end: End::Jmp(id) }); }
            open = Some((n, vec![]));
            p.need(b'\n')?;
            continue;
        }
        let Some((_, ins)) = &mut open else { return p.err("an instruction needs a label before it") };
        if let Some(e) = instruction(p, &mut f, ins, ret, blocks.is_empty())? { let (label, ins) = open.take().unwrap(); blocks.push(Block { label, ins, end: e }); }
        p.need(b'\n')?;
    }
    if open.is_some() { return p.err(format!("${name} runs past its end")); }
    if blocks.is_empty() { return p.err(format!("${name} is empty")); }
    let mut at = vec![u32::MAX; f.wanted.len()];
    for (i, id) in order.iter().enumerate() { at[*id as usize] = i as u32; }
    if let Some(i) = at.iter().position(|a| *a == u32::MAX) { return Err(format!("IR line {}: there is no @{}", f.wanted[i].1, f.wanted[i].0)); }
    for b in &mut blocks { match &mut b.end { End::Jmp(a) => *a = at[*a as usize], End::Jnz(_, a, b) => { *a = at[*a as usize]; *b = at[*b as usize]; } _ => {} } }
    if let Some(i) = f.defined.iter().position(|d| !d) { return p.err(format!("${name} never sets %{}", f.regs[i].0)); }
    Ok(Fun { name, export, ret, params, blocks, regs: f.regs })
}

fn instruction<'a>(p: &mut P<'a>, f: &mut F<'a>, ins: &mut Vec<Ins<'a>>, ret: Option<Class>, first: bool) -> R<Option<End<'a>>> {
    p.blank();
    if p.peek() == b'%' {
        let n = p.name(b'%')?;
        p.need(b'=')?;
        let c = p.class()?;
        let op = p.word();
        if op == "call" { let (to, args) = call(p, f)?; let r = f.def(p, n, c)?; ins.push(Ins::Call(Some((r, c)), to, args)); return Ok(None); }
        if op == "alloc8" {
            if !first || c != Class::L { return p.err("`alloc8` belongs in the first block and gives an `l`"); }
            let r = f.def(p, n, c)?;
            ins.push(Ins::Alloc(r, p.size()?));
            return Ok(None);
        }
        let a = f.val(p)?;
        if let Some(m) = op.strip_prefix("load") {
            let m = match m { "sb" => Mem::B(true), "ub" => Mem::B(false), "sh" => Mem::H(true), "uh" => Mem::H(false), "sw" => Mem::W(true), "uw" => Mem::W(false), "l" => Mem::L, "s" => Mem::S, "d" => Mem::D, _ => return p.err(format!("unknown instruction `{op}`")) };
            let r = f.def(p, n, c)?;
            ins.push(Ins::Load(r, c, m, a));
            return Ok(None);
        }
        let un = match op {
            "copy" => Un::Copy, "neg" => Un::Neg, "extsb" => Un::Extsb, "extub" => Un::Extub, "extsh" => Un::Extsh, "extuh" => Un::Extuh, "extsw" => Un::Extsw, "extuw" => Un::Extuw,
            "exts" => Un::Exts, "truncd" => Un::Truncd, "sltof" => Un::Sltof, "ultof" => Un::Ultof,
            "stosi" => Un::Stosi, "stoui" => Un::Stoui, "dtosi" => Un::Dtosi, "dtoui" => Un::Dtoui,
            _ => {
                let bin = match op {
                    "add" => Bin::Add, "sub" => Bin::Sub, "mul" => Bin::Mul, "div" => Bin::Div, "rem" => Bin::Rem, "udiv" => Bin::Udiv, "urem" => Bin::Urem, "and" => Bin::And, "or" => Bin::Or,
                    "xor" => Bin::Xor, "shl" => Bin::Shl, "shr" => Bin::Shr, "sar" => Bin::Sar, _ => compare(op).map_or_else(|| p.err(format!("unknown instruction `{op}`")), Ok)?,
                };
                p.need(b',')?;
                let b = f.val(p)?;
                let r = f.def(p, n, c)?;
                ins.push(Ins::Bin(r, c, bin, a, b));
                return Ok(None);
            }
        };
        let r = f.def(p, n, c)?;
        ins.push(Ins::Un(r, c, un, a));
        return Ok(None);
    }
    Ok(Some(match p.word() {
        "call" => { let (to, args) = call(p, f)?; ins.push(Ins::Call(None, to, args)); return Ok(None); }
        "blit" => { let a = f.val(p)?; p.need(b',')?; let b = f.val(p)?; p.need(b',')?; let n = p.size()?; ins.push(Ins::Blit(a, b, n)); return Ok(None); }
        "ret" => { p.blank(); let v = if p.peek() == b'\n' { None } else { Some(f.val(p)?) }; if v.is_some() != ret.is_some() { return p.err("this `ret` does not fit the function"); } End::Ret(v) }
        "hlt" => End::Hlt,
        "jmp" => End::Jmp(f.target(p)?),
        "jnz" => { let c = f.val(p)?; p.need(b',')?; let a = f.target(p)?; p.need(b',')?; End::Jnz(c, a, f.target(p)?) }
        op => {
            let m = match op { "storeb" => Mem::B(false), "storeh" => Mem::H(false), "storew" => Mem::W(false), "storel" => Mem::L, "stores" => Mem::S, "stored" => Mem::D, _ => return p.err(format!("unknown instruction `{op}`")) };
            let a = f.val(p)?;
            p.need(b',')?;
            let b = f.val(p)?;
            ins.push(Ins::Store(m, a, b));
            return Ok(None);
        }
    }))
}
fn call<'a>(p: &mut P<'a>, f: &mut F<'a>) -> R<(Val<'a>, Vec<(Class, Val<'a>)>)> {
    let to = f.val(p)?;
    let mut args = vec![];
    p.need(b'(')?;
    while !p.eat(b')') {
        if !args.is_empty() { p.need(b',')?; }
        let c = p.class()?;
        args.push((c, f.val(p)?));
    }
    Ok((to, args))
}
fn compare(op: &str) -> Option<Bin> {
    let op = op.strip_prefix('c')?;
    let (op, c) = op.split_at_checked(op.len().checked_sub(1)?)?;
    let c = class(c)?;
    let float = matches!(c, Class::S | Class::D);
    let k = match (op, float) {
        ("eq", _) => Cmp::Eq, ("ne", _) => Cmp::Ne,
        ("slt", false) | ("lt", true) => Cmp::Slt, ("sle", false) | ("le", true) => Cmp::Sle, ("sgt", false) | ("gt", true) => Cmp::Sgt, ("sge", false) | ("ge", true) => Cmp::Sge,
        ("ult", false) => Cmp::Ult, ("ule", false) => Cmp::Ule, ("ugt", false) => Cmp::Ugt, ("uge", false) => Cmp::Uge,
        _ => return None,
    };
    Some(Bin::Cmp(k, c))
}

/// Checks the rules that parsing alone does not: classes, signatures, names, and that each register is set on every way to its use.
pub fn verify(m: &Module) -> R<()> {
    let mut sigs: HashMap<&str, (Vec<Class>, Option<Class>, bool)> = HashMap::new();
    for f in &m.funs { if sigs.insert(f.name, (f.params.iter().map(|p| p.0).collect(), f.ret, true)).is_some() { return Err(format!("${} is there twice", f.name)); } }
    let mut names: std::collections::HashSet<&str> = sigs.keys().copied().collect();
    for d in &m.data { if !names.insert(d.name) { return Err(format!("${} is there twice", d.name)); } }
    for f in &m.funs {
        let bad = |b: &Block, why: String| -> R<()> { Err(format!("${} @{}: {why}", f.name, b.label)) };
        let set = defined(f);
        for (bi, b) in f.blocks.iter().enumerate() {
            let Some(mut now) = set[bi].clone() else { continue };
            // A `w` may be the lower half of an `l`. Numbers fit everywhere.
            let ok = |now: &[bool], v: &Val, c: Class| match v {
                Val::Num(_) => Ok(()),
                Val::Sym(s) => if c == Class::L { Ok(()) } else { Err(format!("${s} is an `l`")) },
                Val::Reg(r) => {
                    let (n, have) = f.regs[*r as usize];
                    if !now[*r as usize] { Err(format!("%{n} is not always set here")) } else if have == c || c == Class::W && have == Class::L { Ok(()) } else { Err(format!("%{n} has class {have:?}, not {c:?}")) }
                }
            };
            let int = |c: Class| matches!(c, Class::W | Class::L);
            for i in &b.ins {
                let r = (|| -> R<Option<u32>> {
                    Ok(match i {
                        Ins::Alloc(r, _) => Some(*r),
                        Ins::Bin(r, c, op, x, y) => {
                            let (want, second) = match op { Bin::Cmp(_, k) => { if !int(*c) { return Err("a comparison gives a `w` or `l`".into()); } (*k, *k) } Bin::Shl | Bin::Shr | Bin::Sar => (*c, Class::W), _ => (*c, *c) };
                            if !int(*c) && !matches!(op, Bin::Add | Bin::Sub | Bin::Mul | Bin::Div) { return Err(format!("{op:?} needs integers")); }
                            ok(&now, x, want)?; ok(&now, y, second)?;
                            Some(*r)
                        }
                        Ins::Un(r, c, op, x) => {
                            let (from, fine) = match op {
                                Un::Copy | Un::Neg => (*c, true), Un::Exts => (Class::S, *c == Class::D), Un::Truncd => (Class::D, *c == Class::S), Un::Sltof | Un::Ultof => (Class::L, !int(*c)), Un::Stosi | Un::Stoui => (Class::S, *c == Class::L), Un::Dtosi | Un::Dtoui => (Class::D, *c == Class::L),
                                Un::Extsw | Un::Extuw => (Class::W, *c == Class::L), _ => (Class::W, int(*c)),
                            };
                            if !fine { return Err(format!("{op:?} cannot give a {c:?}")); }
                            ok(&now, x, from)?;
                            Some(*r)
                        }
                        Ins::Load(r, c, m, a) => {
                            if !match m { Mem::B(_) | Mem::H(_) | Mem::W(_) => int(*c), Mem::L => *c == Class::L, Mem::S => *c == Class::S, Mem::D => *c == Class::D } { return Err(format!("{m:?} cannot give a {c:?}")); }
                            ok(&now, a, Class::L)?;
                            Some(*r)
                        }
                        Ins::Store(m, v, a) => { ok(&now, v, match m { Mem::B(_) | Mem::H(_) | Mem::W(_) => Class::W, Mem::L => Class::L, Mem::S => Class::S, Mem::D => Class::D })?; ok(&now, a, Class::L)?; None }
                        Ins::Blit(a, b, _) => { ok(&now, a, Class::L)?; ok(&now, b, Class::L)?; None }
                        Ins::Call(r, to, args) => {
                            ok(&now, to, Class::L)?;
                            for (c, a) in args { ok(&now, a, *c)?; }
                            if let Val::Sym(s) = to {
                                let have = (args.iter().map(|a| a.0).collect::<Vec<_>>(), r.map(|r| r.1));
                                let want = sigs.entry(s).or_insert((have.0.clone(), have.1, false));
                                // A result may stay unused.
                                if want.0 != have.0 || have.1.is_some() && want.1.is_some() && want.1 != have.1 || want.2 && have.1.is_some() && want.1.is_none() { return Err(format!("this call of ${s} passes {have:?}, but another place has {:?}", (&want.0, want.1))); }
                                if want.1.is_none() { want.1 = have.1; }
                            }
                            r.map(|r| r.0)
                        }
                    })
                })();
                match r { Ok(Some(r)) => now[r as usize] = true, Ok(None) => {} Err(e) => return bad(b, format!("{e}, in {i:?}")) }
            }
            let r = match &b.end { End::Ret(Some(v)) => ok(&now, v, f.ret.unwrap()), End::Jnz(v, ..) => ok(&now, v, Class::W), _ => Ok(()) };
            if let Err(e) = r { return bad(b, format!("{e}, at its end")); }
        }
    }
    Ok(())
}
/// Which registers are set at the start of each block, on every way there. None for blocks that nothing reaches.
fn defined(f: &Fun) -> Vec<Option<Vec<bool>>> {
    let mut set: Vec<Option<Vec<bool>>> = vec![None; f.blocks.len()];
    let mut start = vec![false; f.regs.len()];
    for (_, r) in &f.params { start[*r as usize] = true; }
    set[0] = Some(start);
    let mut todo = vec![0u32];
    while let Some(b) = todo.pop() {
        let mut now = set[b as usize].clone().unwrap();
        for i in &f.blocks[b as usize].ins { if let Ins::Alloc(r, _) | Ins::Bin(r, ..) | Ins::Un(r, ..) | Ins::Load(r, ..) | Ins::Call(Some((r, _)), ..) = i { now[*r as usize] = true; } }
        let next = match f.blocks[b as usize].end { End::Jmp(a) => vec![a], End::Jnz(_, a, b) => vec![a, b], _ => vec![] };
        for n in next {
            match &mut set[n as usize] {
                s @ None => { *s = Some(now.clone()); todo.push(n); }
                Some(old) => { let mut less = false; for (o, n) in old.iter_mut().zip(&now) { if *o && !n { *o = false; less = true; } } if less { todo.push(n); } }
            }
        }
    }
    set
}

/// Bytes as `parse` and assemblers read them.
pub fn quote(s: &[u8]) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for b in s { match b { b' '..=b'~' if !matches!(b, b'"' | b'\\') => o.push(*b as char), _ => write!(o, "\\{b:03o}").unwrap() } }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(body: &str) -> R<()> { verify(&parse(body)?) }
    #[test]
    fn good() {
        let ir = "c int x;\ndata $a = align 8 { l $b, l -1, b \"a\\042\\000\", b 7, z 3 }\nfunction l $f(l %a, w %b) {\n@start\n\t%s =l alloc8 16\n\tjnz %b, @x, @y\n@x\n\t%c =l add %a, 18446744073709551615\n\tret %c\n@y\n\thlt\n}\n";
        let m = parse(ir).unwrap();
        verify(&m).unwrap();
        assert_eq!(m.data[0].items, [Item::Sym("b"), Item::Long(-1), Item::Bytes(b"a\"\0".to_vec()), Item::Bytes(vec![7]), Item::Zeros(3)]);
        assert_eq!(m.funs[0].blocks.len(), 3);
        assert_eq!((c_part(ir), qbe(ir).contains("data")), ("int x;\n".into(), true));
    }
    #[test]
    fn bad() {
        for (body, why) in [
            ("\tret %x\n", "never sets %x"), ("\t%x =l copy 1\n\t%x =l copy 1\n\tret %x\n", "twice"), ("\tjmp @a\n", "there is no @a"), ("\t%x =l copy 1\n", "past its end"),
            ("\t%x =w copy 1\n\tret %x\n", "class W"), ("\tjnz %p, @a, @b\n@a\n\t%x =l copy 1\n\tjmp @b\n@b\n\tret %x\n", "not always set"), ("\tret\n", "does not fit"),
            ("\t%x =l call $f()\n\tret %x\n", "another place"), ("\t%x =d and 1, 2\n\tret 0\n", "needs integers"), ("\t%x =l blah 1\n\tret %x\n", "unknown"),
        ] {
            let e = check(&format!("function l $f(l %p) {{\n@start\n{body}}}\n")).unwrap_err();
            assert!(e.contains(why), "{body}: {e}");
        }
    }
}
