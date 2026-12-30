//! The core grammar's tree, and the notation from section 3 of docs/syntax.md.
use crate::reader::{Node, Pos};

#[derive(Clone, Debug, PartialEq)]
pub struct Name { pub s: String, pub mark: u32, pub pos: Pos }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode { Let, Inout, Sink }

#[derive(Clone, Debug)]
pub enum Ty {
    /// The number is the hygiene mark.
    Path(Pos, String, Vec<Ty>, u32),
    Num(String),
    /// A macro call: the name and its parentheses.
    MacroCall(Name, Node),
    Cap(Box<Ty>),
    Slice(Box<Ty>),
    Unit,
    Fn(Vec<(Option<Mode>, Ty)>, Box<Ty>),
    Union(Vec<Ty>),
}

/// `ty` is None for a bare `self`.
#[derive(Clone, Debug)]
pub struct Param { pub name: Name, pub mode: Option<Mode>, pub ty: Option<Ty> }

#[derive(Clone, Debug)]
pub struct Fun { pub name: Name, pub generics: Vec<Name>, pub params: Vec<Param>, pub ret: Ty, pub body: Vec<Stmt> }

#[derive(Clone, Debug)]
pub struct Field { pub name: Name, pub ty: Ty, pub default: Option<Expr> }

#[derive(Clone, Debug)]
pub enum Member { Field(Field), Fun(Fun) }

#[derive(Clone, Debug)]
pub enum Item {
    Import(Pos, String, Option<Name>),
    CImport(Pos, String, Option<Name>),
    Fun(Fun),
    Struct(Name, Vec<Name>, Vec<Member>),
    /// The functions of a capability have empty bodies.
    Cap(Name, Vec<Name>, Vec<Fun>),
    /// `cap Service = Clock + Log`: a name for several capabilities. The number is the hygiene mark.
    Bundle(Name, Vec<(Pos, String, u32)>),
    Alias(Name, Vec<Name>, Ty),
    Const(Name, Option<Ty>, Expr),
    Macro(Name, Vec<Name>, Vec<Stmt>),
    Test(Pos, String, Vec<Param>, Vec<Stmt>),
    MacroCall(Node),
}

#[derive(Clone, Debug)]
pub struct Stmt { pub pos: Pos, pub kind: StmtKind }

#[derive(Clone, Debug)]
pub enum StmtKind {
    Let { var: bool, name: Name, ty: Option<Ty>, value: Expr },
    /// `op` is `=`, or an operator followed by `=`.
    Assign(String, Expr, Expr),
    Return(Option<Expr>),
    Break,
    Continue,
    While(Expr, Vec<Stmt>),
    For(Name, Expr, Vec<Stmt>),
    Arena(Name, Vec<Stmt>),
    With(Name, Ty, Vec<Fun>),
    /// `with name: Cap = value`
    WithValue(Name, Ty, Expr),
    MacroCall(Node),
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Expr { pub pos: Pos, pub kind: ExprKind }

#[derive(Clone, Debug)]
pub struct Arg { pub label: Option<String>, pub value: Expr }

#[derive(Clone, Debug)]
pub enum ExprKind {
    Id(Name),
    Num(String),
    Str(String),
    Char(String),
    Bool(bool),
    Unit,
    List(Vec<Expr>),
    Bin(String, Box<Expr>, Box<Expr>),
    /// `not`, `neg`, `~` or `&`
    Un(&'static str, Box<Expr>),
    Field(Box<Expr>, String),
    Call(Box<Expr>, Vec<Arg>),
    Index(Box<Expr>, Box<Expr>),
    Inst(Box<Expr>, Vec<Ty>),
    Try(Box<Expr>),
    If(Box<Expr>, Vec<Stmt>, Option<Box<Else>>),
    Match(Box<Expr>, Vec<Arm>),
    Lambda(Box<Fun>),
    /// The quoted tree, and the `$` expressions in it in reading order. True marks `$..`.
    Quote(Node, Vec<(bool, Expr)>),
    /// The number is unique to this place in the program.
    Comptime(u32, Box<Expr>),
    /// A block used as a value: from `comptime:` or a macro.
    Do(Vec<Stmt>),
}

#[derive(Clone, Debug)]
pub enum Else { Block(Vec<Stmt>), If(Expr) }

#[derive(Clone, Debug)]
pub struct Arm { pub pos: Pos, pub pat: Pat, pub guard: Option<Expr>, pub body: ArmBody }

#[derive(Clone, Debug)]
pub enum ArmBody { Expr(Expr), Block(Vec<Stmt>) }

#[derive(Clone, Debug)]
pub enum Pat { Any, Lits(Vec<Expr>), Bind(Name, Option<Ty>), Is(Ty) }

// ------------------------------------------------------------- test notation

fn s(head: &str, xs: Vec<String>) -> String {
    let mut o = format!("({head}");
    for x in xs.iter().filter(|x| !x.is_empty()) { o.push(' '); o += x; }
    o + ")"
}
fn names(ns: &[Name]) -> String { if ns.is_empty() { String::new() } else { s("generics", ns.iter().map(|n| n.s.clone()).collect()) } }
fn block(b: &[Stmt]) -> String { s("do", b.iter().map(|x| x.show()).collect()) }

impl Ty {
    pub fn show(&self) -> String {
        match self {
            Ty::Path(_, p, a, _) if a.is_empty() => p.clone(),
            Ty::Path(_, p, a, _) => s("inst", std::iter::once(p.clone()).chain(a.iter().map(Ty::show)).collect()),
            Ty::Num(n) => n.clone(),
            Ty::MacroCall(n, a) => format!("(typecall {} {a})", n.s),
            Ty::Cap(t) => s("cap", vec![t.show()]),
            Ty::Slice(t) => s("slice", vec![t.show()]),
            Ty::Unit => "()".into(),
            Ty::Fn(ps, r) => format!("(fntype ({}) {})", ps.iter().map(|(m, t)| moded(*m, t)).collect::<Vec<_>>().join(" "), r.show()),
            Ty::Union(ts) => s("union", ts.iter().map(Ty::show).collect()),
        }
    }
}
fn moded(m: Option<Mode>, t: &Ty) -> String {
    match m { None => t.show(), Some(Mode::Let) => s("let", vec![t.show()]), Some(Mode::Inout) => s("inout", vec![t.show()]), Some(Mode::Sink) => s("sink", vec![t.show()]) }
}
fn params(ps: &[Param]) -> String {
    s("params", ps.iter().map(|p| match &p.ty { None => "(self)".into(), Some(t) => format!("({} {})", p.name.s, moded(p.mode, t)) }).collect())
}
impl Fun {
    pub fn show(&self, sig: bool) -> String {
        s("fn", vec![self.name.s.clone(), names(&self.generics), params(&self.params), self.ret.show(), if sig { String::new() } else { block(&self.body) }])
    }
}
fn decl(n: &Name, t: &Option<Ty>, e: &Expr) -> Vec<String> {
    vec![n.s.clone(), t.as_ref().map_or(String::new(), |t| s(":", vec![t.show()])), e.show()]
}
fn macrocall(g: &Node) -> String {
    let mut head = g.clone();
    let blk = head.kids.pop().unwrap();
    let name = head.kids.remove(0);
    format!("(macrocall {name} {head} {blk})")
}

impl Item {
    pub fn show(&self) -> String {
        let as_ = |n: &Option<Name>| n.as_ref().map_or(String::new(), |n| format!("as {}", n.s));
        match self {
            Item::Import(_, p, a) => s("import", vec![p.clone(), as_(a)]),
            Item::CImport(_, p, a) => s("cimport", vec![p.clone(), as_(a)]),
            Item::Fun(f) => f.show(false),
            Item::Struct(n, g, ms) => s("struct", [n.s.clone(), names(g)].into_iter().chain(ms.iter().map(|m| match m {
                Member::Field(f) => s("field", vec![f.name.s.clone(), f.ty.show(), f.default.as_ref().map_or(String::new(), Expr::show)]),
                Member::Fun(f) => f.show(false),
            })).collect()),
            Item::Cap(n, g, fs) => s("capdecl", vec![n.s.clone(), names(g), s("sigs", fs.iter().map(|f| f.show(true)).collect())]),
            Item::Bundle(n, ms) => s("capbundle", std::iter::once(n.s.clone()).chain(ms.iter().map(|m| m.1.clone())).collect()),
            Item::Alias(n, g, t) => s("type", vec![n.s.clone(), names(g), t.show()]),
            Item::Const(n, t, e) => s("const", decl(n, t, e)),
            Item::Macro(n, ps, b) => format!("(macro {} ({}) {})", n.s, ps.iter().map(|p| p.s.clone()).collect::<Vec<_>>().join(" "), block(b)),
            Item::Test(_, n, ps, b) => s("test", vec![n.clone(), params(ps), block(b)]),
            Item::MacroCall(g) => macrocall(g),
        }
    }
}

impl Stmt {
    pub fn show(&self) -> String {
        use StmtKind::*;
        match &self.kind {
            Let { var, name, ty, value } => s(if *var { "var" } else { "let" }, decl(name, ty, value)),
            Assign(op, a, b) => s(op, vec![a.show(), b.show()]),
            Return(e) => s("return", e.iter().map(|e| e.show()).collect()),
            Break => "(break)".into(),
            Continue => "(continue)".into(),
            While(c, b) => s("while", vec![c.show(), block(b)]),
            For(n, e, b) => s("for", vec![n.s.clone(), e.show(), block(b)]),
            Arena(n, b) => s("arena", vec![n.s.clone(), block(b)]),
            With(n, c, fs) => s("with", [n.s.clone(), c.show()].into_iter().chain(fs.iter().map(|f| f.show(false))).collect()),
            WithValue(n, c, e) => s("with", vec![n.s.clone(), c.show(), e.show()]),
            MacroCall(g) => macrocall(g),
            Expr(e) => e.show(),
        }
    }
}

impl Expr {
    pub fn show(&self) -> String {
        use ExprKind::*;
        match &self.kind {
            Id(n) => n.s.clone(),
            Num(t) | Str(t) | Char(t) => t.clone(),
            Bool(b) => b.to_string(),
            Unit => "()".into(),
            List(xs) => s("list", xs.iter().map(Expr::show).collect()),
            Bin(o, a, b) => s(o, vec![a.show(), b.show()]),
            Un(o, a) => s(o, vec![a.show()]),
            Field(a, n) => s(".", vec![a.show(), n.clone()]),
            Call(f, xs) => s("call", std::iter::once(f.show()).chain(xs.iter().map(|a| match &a.label {
                Some(l) => s(":", vec![l.clone(), a.value.show()]), None => a.value.show(),
            })).collect()),
            Index(a, i) => s("index", vec![a.show(), i.show()]),
            Inst(a, ts) => s("inst", std::iter::once(a.show()).chain(ts.iter().map(Ty::show)).collect()),
            Try(a) => s("?", vec![a.show()]),
            If(c, b, e) => s("if", vec![c.show(), block(b), match e.as_deref() { None => String::new(), Some(Else::Block(b)) => block(b), Some(Else::If(e)) => e.show() }]),
            Match(e, arms) => s("match", std::iter::once(e.show()).chain(arms.iter().map(Arm::show)).collect()),
            Lambda(f) => s("lambda", vec![params(&f.params), f.ret.show(), block(&f.body)]),
            Quote(b, _) => s("quote", vec![b.to_string()]),
            Comptime(_, e) => s("comptime", vec![e.show()]),
            Do(b) => block(b),
        }
    }
}

impl Arm {
    fn show(&self) -> String {
        let pat = match &self.pat {
            Pat::Any => "_".into(),
            Pat::Lits(l) if l.len() == 1 => lit(&l[0]),
            Pat::Lits(l) => s("alt", l.iter().map(lit).collect()),
            Pat::Bind(n, t) => s("bind", vec![n.s.clone(), t.as_ref().map_or("_".into(), Ty::show)]),
            Pat::Is(t) => s("is", vec![t.show()]),
        };
        s("arm", vec![pat, self.guard.as_ref().map_or(String::new(), |g| s("when", vec![g.show()])), match &self.body { ArmBody::Expr(e) => e.show(), ArmBody::Block(b) => block(b) }])
    }
}
fn lit(e: &Expr) -> String { e.show() }
