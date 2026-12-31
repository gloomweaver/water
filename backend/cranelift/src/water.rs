//! Water IR: what the compiler writes and every backend reads. `docs/ir.md` describes it.
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class { W, L, S, D, V }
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
pub enum Bin { Add, Sub, Mul, Div, Rem, Udiv, Urem, And, Or, Xor, Shl, Shr, Sar, Cmp(Cmp, Class), /** Whether the exact result has more than 64 bits, with or without a sign */ Over(Exact, bool) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exact { Add, Sub, Mul }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Un { Copy, Neg, Extsb, Extub, Extsh, Extuh, Extsw, Extuw, Exts, Truncd, Sltof, Ultof, Stosi, Stoui, Dtosi, Dtoui, Ctz, Clz, Popcnt, Sqrt, Floor, Ceil, Trunc, Abs }
/// How many bytes to read or write, and for reads whether to repeat the sign.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mem { B(bool), H(bool), W(bool), L, S, D, V }
/// Operations on vectors, and the lanes they work with. Those that work on all bits at once have `Lane::B`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vop { Splat, At, Shr, Sar, Add, Sub, Mul, Div, And, Or, Xor, Not, Eq, Lt, Ult, Le, Bits, Sum, Any, Sqrt, Floor, Ceil, Trunc, Abs }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lane { B, H, W, L, S, D }
#[derive(Debug)]
#[allow(dead_code)]
pub enum Ins<'a> {
    Alloc(u32, u32),
    /// The use of what `Alloc` gave begins or ends.
    Begin(u32),
    End(u32),
    Bin(u32, Class, Bin, Val<'a>, Val<'a>),
    Un(u32, Class, Un, Val<'a>),
    Vec(u32, Class, Vop, Lane, Val<'a>, Option<Val<'a>>),
    Load(u32, Class, Mem, Val<'a>),
    Store(Mem, Val<'a>, Val<'a>),
    /// From, to, bytes
    Blit(Val<'a>, Val<'a>, u32),
    Call(Option<(u32, Class)>, Val<'a>, Vec<(Class, Val<'a>)>),
}
#[derive(Debug)]
pub enum End<'a> { Ret(Option<Val<'a>>), Jmp(u32), Jnz(Val<'a>, u32, u32), Hlt }
// `label` is for debugging.
#[allow(dead_code)]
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
fn class(w: &str) -> Option<Class> { Some(match w { "w" => Class::W, "l" => Class::L, "s" => Class::S, "d" => Class::D, "v" => Class::V, _ => return None }) }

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
        // How many bytes there are at the address, which is only for LLVM
        p.blank();
        if p.peek().is_ascii_digit() { p.size()?; }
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
            let m = match m { "sb" => Mem::B(true), "ub" => Mem::B(false), "sh" => Mem::H(true), "uh" => Mem::H(false), "sw" => Mem::W(true), "uw" => Mem::W(false), "l" | "n" => Mem::L, "s" => Mem::S, "d" => Mem::D, "v" => Mem::V, _ => return p.err(format!("unknown instruction `{op}`")) };
            let r = f.def(p, n, c)?;
            ins.push(Ins::Load(r, c, m, a));
            return Ok(None);
        }
        if let Some((v, k)) = vector(op) {
            let b = if p.eat(b',') { Some(f.val(p)?) } else { None };
            if b.is_some() == matches!(v, Vop::Splat | Vop::Not | Vop::Bits | Vop::Sum | Vop::Any | Vop::Sqrt | Vop::Floor | Vop::Ceil | Vop::Trunc | Vop::Abs) { return p.err(format!("`{op}` has another number of operands")); }
            let r = f.def(p, n, c)?;
            ins.push(Ins::Vec(r, c, v, k, a, b));
            return Ok(None);
        }
        let un = match op {
            "copy" => Un::Copy, "neg" => Un::Neg, "extsb" => Un::Extsb, "extub" => Un::Extub, "extsh" => Un::Extsh, "extuh" => Un::Extuh, "extsw" => Un::Extsw, "extuw" => Un::Extuw,
            "exts" => Un::Exts, "truncd" => Un::Truncd, "sltof" => Un::Sltof, "ultof" => Un::Ultof,
            "stosi" => Un::Stosi, "stoui" => Un::Stoui, "dtosi" => Un::Dtosi, "dtoui" => Un::Dtoui, "ctz" => Un::Ctz, "clz" => Un::Clz, "popcnt" => Un::Popcnt, "sqrt" => Un::Sqrt, "floor" => Un::Floor, "ceil" => Un::Ceil, "trunc" => Un::Trunc, "abs" => Un::Abs,
            _ => {
                let bin = match op {
                    "add" => Bin::Add, "sub" => Bin::Sub, "mul" => Bin::Mul, "div" => Bin::Div, "rem" => Bin::Rem, "udiv" => Bin::Udiv, "urem" => Bin::Urem, "and" => Bin::And, "or" => Bin::Or,
                    "xor" => Bin::Xor, "shl" => Bin::Shl, "shr" => Bin::Shr, "sar" => Bin::Sar,
                    "saddo" => Bin::Over(Exact::Add, true), "ssubo" => Bin::Over(Exact::Sub, true), "smulo" => Bin::Over(Exact::Mul, true), "uaddo" => Bin::Over(Exact::Add, false), "usubo" => Bin::Over(Exact::Sub, false), "umulo" => Bin::Over(Exact::Mul, false),
                    _ => compare(op).map_or_else(|| p.err(format!("unknown instruction `{op}`")), Ok)?,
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
        op @ ("begin" | "end") => {
            let Val::Reg(r) = f.val(p)? else { return p.err(format!("`{op}` needs what `alloc8` gave")); };
            ins.push(if op == "begin" { Ins::Begin(r) } else { Ins::End(r) });
            return Ok(None);
        }
        "blit" => { let a = f.val(p)?; p.need(b',')?; let b = f.val(p)?; p.need(b',')?; let n = p.size()?; ins.push(Ins::Blit(a, b, n)); return Ok(None); }
        "ret" => { p.blank(); let v = if p.peek() == b'\n' { None } else { Some(f.val(p)?) }; if v.is_some() != ret.is_some() { return p.err("this `ret` does not fit the function"); } End::Ret(v) }
        "hlt" => End::Hlt,
        "jmp" => End::Jmp(f.target(p)?),
        "jnz" => { let c = f.val(p)?; p.need(b',')?; let a = f.target(p)?; p.need(b',')?; End::Jnz(c, a, f.target(p)?) }
        op => {
            let m = match op { "storeb" => Mem::B(false), "storeh" => Mem::H(false), "storew" => Mem::W(false), "storel" => Mem::L, "stores" => Mem::S, "stored" => Mem::D, "storev" => Mem::V, _ => return p.err(format!("unknown instruction `{op}`")) };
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
fn vector(op: &str) -> Option<(Vop, Lane)> {
    let Some((op, k)) = op.split_once('.') else { return Some((match op { "vand" => Vop::And, "vor" => Vop::Or, "vxor" => Vop::Xor, "vat" => Vop::At, "vnot" => Vop::Not, "vany" => Vop::Any, _ => return None }, Lane::B)) };
    let k = match k { "b" => Lane::B, "h" => Lane::H, "w" => Lane::W, "l" => Lane::L, "s" => Lane::S, "d" => Lane::D, _ => return None };
    let float = matches!(k, Lane::S | Lane::D);
    Some((match (op, float) {
        ("splat", _) => Vop::Splat, ("vadd", _) => Vop::Add, ("vsub", _) => Vop::Sub, ("vmul", _) => Vop::Mul, ("vdiv", true) => Vop::Div, ("vceq", _) => Vop::Eq,
        ("vcslt", false) | ("vclt", true) => Vop::Lt, ("vcult", false) => Vop::Ult, ("vshr", false) => Vop::Shr, ("vsar", false) => Vop::Sar, ("vcle", true) => Vop::Le, ("vbits", false) => Vop::Bits, ("vsum", false) => Vop::Sum,
        ("vsqrt", true) => Vop::Sqrt, ("vfloor", true) => Vop::Floor, ("vceil", true) => Vop::Ceil, ("vtrunc", true) => Vop::Trunc, ("vabs", true) => Vop::Abs, _ => return None,
    }, k))
}
fn compare(op: &str) -> Option<Bin> {
    let op = op.strip_prefix('c')?;
    let (op, c) = op.split_at_checked(op.len().checked_sub(1)?)?;
    let c = class(c)?;
    if c == Class::V { return None; }
    let float = matches!(c, Class::S | Class::D);
    let k = match (op, float) {
        ("eq", _) => Cmp::Eq, ("ne", _) => Cmp::Ne,
        ("slt", false) | ("lt", true) => Cmp::Slt, ("sle", false) | ("le", true) => Cmp::Sle, ("sgt", false) | ("gt", true) => Cmp::Sgt, ("sge", false) | ("ge", true) => Cmp::Sge,
        ("ult", false) => Cmp::Ult, ("ule", false) => Cmp::Ule, ("ugt", false) => Cmp::Ugt, ("uge", false) => Cmp::Uge,
        _ => return None,
    };
    Some(Bin::Cmp(k, c))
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
