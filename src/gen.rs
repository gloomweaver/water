//! Type checking and code generation in one pass: the core grammar to QBE IR.
//!
//! Memory rules this file enforces:
//! * Every block of heap memory has one owner: a variable, a part of one, or a temporary. `Fx::cleanups` lists the
//!   owners of the function being compiled, and every way out of a scope frees what the scope owns.
//! * Reading a variable borrows its memory (`V::shared`). Storing a borrowed value copies it. A borrow ends before
//!   its owner does, and before anything changes or frees the owner.
//! * The owner frees only memory that is marked as heap memory at run time (see rt.c), so text in the program and
//!   memory in arenas need no special care here.
//! * A value's `reg` (region) says what else it may point to: n + 1 is the arena at nesting depth n, and
//!   1 is an arena outside the handler being compiled. Values from an arena cannot leave it (E103).
use crate::ast::*;
use crate::cimport::{CFun, CTy};
use crate::parser::hole_at;
use crate::reader::{err, unescape, Kind, Node, Pos, Res};
use crate::types::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::rc::Rc;

type Map = HashMap<String, T>;
macro_rules! o { ($s:expr, $($a:tt)*) => {{ let l = format!($($a)*); let f = $s.fx(); f.body.push_str("\t"); f.body.push_str(&l); f.body.push('\n'); }}; }

#[derive(Clone)]
pub enum Decl {
    Fun(Rc<Fun>),
    /// A function from a C header.
    C(Rc<CFun>),
    Struct(Rc<(Vec<Name>, Vec<Field>, HashMap<String, Rc<Fun>>)>),
    Cap(Rc<(Vec<Name>, Vec<Fun>)>),
    /// Where each member is named, its path and its mark.
    Bundle(Rc<Vec<(Pos, String, u32)>>),
    Alias(Rc<(Vec<Name>, Ty)>),
    Const(Rc<(Option<Ty>, Expr)>),
}
#[derive(Default, Clone)]
pub struct Module { pub name: String, pub decls: HashMap<String, Decl>, pub imports: HashMap<String, usize>, pub tests: Vec<(Pos, String, Vec<Param>, Vec<Stmt>)> }

/// Names in scope for types: the module, type parameters and `Self`.
#[derive(Clone, Default)]
struct Env { module: usize, tvars: Rc<Map>, own: Option<T> }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Root { No, Var(usize, u32), Ext }

/// `life` and `whole` are as in `V`. `own` is set when the variable itself is the owner, and `gives` when it is a
/// capability that calls may use without naming it. `task` marks what a handler for `Scope` was asked to run.
#[derive(Clone)]
struct Local { name: String, mark: u32, addr: String, t: T, mutable: bool, root: Root, reg: u32, life: usize, whole: bool, own: bool, id: usize, lent: Lent, gives: bool, task: bool }

/// What `with` handlers do with a variable around them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lent { No, Reads, Changes }

/// Whose memory a value uses: its own (or none, or static data), that of something that cannot change, or that of
/// something that can.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Share { No, Fixed, Var }

/// A value. `r` is a register or constant, or the address of the value when `t.agg()`. `life` is the cleanup that
/// frees its memory, or 0 if that is none of this function's business. `whole` is set when this value is all that
/// the cleanup would free, so that skipping the cleanup moves the value.
#[derive(Clone)]
struct V { t: T, r: String, reg: u32, shared: Share, life: usize, whole: bool }

/// A place in memory. `row` is set for a whole element of an SoA, which has no single address.
struct Loc { t: T, addr: String, reg: u32, root: Root, mutable: bool, share: Share, row: Option<(String, String)>, life: usize, whole: bool, lent: Lent }
impl Loc {
    fn part(self, t: T, addr: String, row: Option<(String, String)>) -> Loc { Loc { t, addr, row, whole: false, share: self.share.max(Share::Fixed), ..self } }
}

#[derive(Clone, Copy, PartialEq)]
enum Outer { None, ByRef, ByVal, Task }
#[derive(Clone)]
struct Capture { local: Local, from: Local, off: usize }
#[derive(Clone)]
enum Held {
    Arena(String),
    /// The tasks of a `Scope.default()`.
    Scope(String),
    /// Something at an address that owns heap memory.
    Value(T, String),
    /// Copies of strings that C code received. The slot exists once there are any.
    CText(Rc<RefCell<Option<String>>>),
}
/// Ids grow along the list.
#[derive(Clone)]
struct Cleanup { id: usize, held: Held }
/// Variables that were passed to `sink`, and where.
type Moved = HashMap<usize, Pos>;
/// `before` holds what was moved when the loop began, and `after` what `break` adds.
struct Loop { brk: String, cont: String, cleanups: usize, broke: bool, before: Moved, after: Moved, locals: usize }

struct Fx {
    body: String, allocs: String, locals: Vec<Local>, cleanups: Vec<Cleanup>, loops: Vec<Loop>, ret: T, dead: bool, depth: u32,
    outer: Outer, captures: Vec<Capture>, cap_size: usize, env: Env, closed: Option<&'static str>,
    moved: Moved,
    /// For each expression with several parts around the current one: the names that more than one part uses.
    multi: Vec<HashSet<(String, u32)>>,
    /// Cleanups that a `match` or `for` around the current code still needs.
    pins: Vec<usize>,
    /// Where the variables of each open block start in `locals`.
    blocks: Vec<usize>,
    /// How the open blocks use variables.
    uses: Vec<Uses>,
}
/// For one open block: the last statement that mentions each name, and how often it does. `at` is the statement being
/// compiled. `tail` is set when nothing in that statement runs after the blocks in it, and none of them runs twice.
struct Uses { last: HashMap<(String, u32), (usize, usize)>, at: usize, tail: bool, start: usize }
/// What the surrounding code wants from an expression.
#[derive(Clone)]
enum W { Any, Ty(T), Drop }

#[derive(Clone)]
struct FnRef { module: usize, own: Option<T>, own_vars: Vec<(String, T)>, fun: Rc<Fun> }

/// A `comptime` expression, once for each version of a generic function around it.
pub struct Site { pub key: String, pub ty: T, pub pos: Pos, sym: String }
/// What to put in the program besides its functions.
pub enum Entry<'a> { Main, Tests, Check, Macro(usize, &'a str) }
pub struct Output { pub ir: String, pub sites: Vec<Site> }

/// Where a capability comes from. Every parameter, handler and scope has a number, and the numbers grow inwards: of two that
/// are visible at the same place, the one with the smaller number lives longer.
enum Origin {
    /// Member `at` of the capabilities that a function takes. `frame` is empty if not every call can be seen.
    Param { frame: String, at: usize },
    /// A handler with the capabilities it uses, and a changing variable that it uses.
    Handler { name: String, uses: Vec<usize>, var: Option<String> },
    Scope,
}
/// For each member of a capability or bundle, where it may come from.
type From = Vec<Vec<usize>>;
/// What tasks need from capabilities: that several threads can use one, and that one outlives another.
#[derive(Clone)]
enum Need { Shared(usize), Outlive(usize, usize) }

pub struct Gen {
    mods: Vec<Module>, out: String, fs: Vec<Fx>, n: usize, tags: HashMap<String, usize>,
    insts: HashMap<String, String>, queue: VecDeque<(String, FnRef, Rc<Map>, bool)>,
    helpers: HashMap<String, String>, helper_queue: VecDeque<(String, &'static str, T)>,
    mark_mods: HashMap<u32, usize>, sites: Vec<Site>, results: Option<HashMap<String, (T, Vec<u8>)>>, made: HashMap<String, String>, release: bool,
    checked: HashSet<String>, vregs: Vec<u32>, vnext: usize, changed: bool, files: Vec<String>,
    /// The hygiene mark of the call being compiled.
    call_mark: u32,
    /// The origins of capabilities, and whether each is a `Scope`.
    origins: Vec<(Origin, bool)>,
    /// By the register or the address that holds the capability
    origin: HashMap<String, From>,
    /// Capabilities passed in direct calls, by function.
    passed: HashMap<String, Vec<(From, Pos)>>,
    /// Functions used as values, and where.
    valued: HashMap<String, Pos>,
    needs: Vec<(Need, String, Pos)>,
    /// The function literal that `Scope.spawn` is about to get, and what the last one used.
    task: Option<*const Fun>, task_uses: Vec<(String, From)>,
    /// The function behind a function value that captures nothing, by the value's address.
    code: HashMap<String, String>,
    /// Definitions of C structs for QBE, and their names by type.
    /// Lines of C that go with the program, and the names of what they define.
    cdefs: String, cnames: HashMap<String, String>,
    /// Function values that the C call being compiled lends: a slot, a number and the value.
    lent_fns: Vec<(String, usize, String)>,
    /// Whether the next read of a `Local.task` is allowed.
    task_ok: bool,
}

/// Arrays live on the stack, which often has only 8 MiB, and 512 KiB in a thread on macOS.
const MAX_ARRAY: usize = 65536;

fn has_ptr(g: &Gen, t: &T) -> bool {
    match t {
        T::Str | T::List(_) | T::Soa(_) | T::Fn(..) | T::Cap(..) | T::Caps(..) | T::Arena => true,
        T::Array(t, _) => has_ptr(g, t),
        T::Struct(..) => g.fields(t).iter().any(|(_, t, _)| has_ptr(g, t)),
        T::Union(ts) => ts.iter().any(|t| has_ptr(g, t)),
        _ => false,
    }
}
/// Whether a value of this type may own heap memory.
fn has_heap(g: &Gen, t: &T) -> bool {
    match t {
        T::Str | T::List(_) | T::Soa(_) | T::Fn(..) | T::Chan(_) => true,
        T::Array(t, _) => has_heap(g, t),
        T::Struct(..) => g.fields(t).iter().any(|(_, t, _)| has_heap(g, t)),
        T::Union(ts) => ts.iter().any(|t| has_heap(g, t)),
        _ => false,
    }
}
fn holds_chan(g: &Gen, t: &T) -> bool {
    match t {
        T::Chan(_) => true,
        T::List(t) => !matches!(**t, T::Struct(..)) && holds_chan(g, t),
        T::Array(t, _) => holds_chan(g, t),
        T::Struct(..) => g.fields(t).iter().any(|(_, t, _)| holds_chan(g, t)),
        T::Union(ts) => ts.iter().any(|t| holds_chan(g, t)),
        _ => false,
    }
}
/// Capabilities and arenas are bound to a scope, so they cannot be stored or returned.
fn scoped(g: &Gen, t: &T) -> bool {
    match t {
        T::Cap(..) | T::Caps(..) | T::Arena => true,
        T::List(t) | T::Soa(t) => !matches!(**t, T::Struct(..)) && scoped(g, t),
        T::Array(t, _) => scoped(g, t),
        T::Union(ts) => ts.iter().any(|t| scoped(g, t)),
        _ => false,
    }
}
/// The key and value types of a `Map`.
fn map_types(t: &T) -> Option<(&T, &T)> { match t { T::Struct(id, a) if &**id == "::Map" => Some((&a[0], &a[1])), _ => None } }
/// The bytes of a text, with a zero after them.
fn data_str(s: &[u8]) -> String { format!("b {}", crate::ir::quote(&[s, &[0]].concat())) }
/// Whether a C function takes and returns single values only, few enough for registers. Other calls go through the C compiler.
fn c_direct(params: &[CTy], ret: &CTy, variadic: bool) -> bool { !variadic && params.len() <= 6 && !params.iter().chain([ret]).any(|c| matches!(c, CTy::Struct(_))) }
fn root_name(e: &Expr) -> Option<&Name> {
    match &e.kind { ExprKind::Id(n) => Some(n), ExprKind::Field(a, _) | ExprKind::Index(a, _) => root_name(a), _ => None }
}
fn is_range(e: &Expr) -> bool { matches!(&e.kind, ExprKind::Bin(o, ..) if o.starts_with("..")) }
fn is_lit(e: &Expr) -> bool { match &e.kind { ExprKind::Num(_) => true, ExprKind::Un("neg", a) => is_lit(a), _ => false } }

/// Finds the variables from outside that a piece of code uses. `f` also learns whether the code changes them.
struct Walk<'a, 'f> { bound: Vec<(&'a str, u32)>, f: &'f mut dyn FnMut(&Name, bool) }
impl<'a> Walk<'a, '_> {
    fn name(&mut self, n: &Name, change: bool) { if !self.bound.contains(&(n.s.as_str(), n.mark)) { (self.f)(n, change); } }
    fn exprs(&mut self, xs: impl IntoIterator<Item = &'a Expr>) { for x in xs { self.expr(x); } }
    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Id(n) => self.name(n, false),
            ExprKind::List(xs) => self.exprs(xs),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => { self.expr(a); self.expr(b); }
            ExprKind::Un(o, a) => {
                let mut call = a;
                while let ExprKind::Try(x) = &call.kind { call = x; }
                let place = match &call.kind { ExprKind::Call(f, _) => if let ExprKind::Field(b, _) = &f.kind { root_name(b) } else { None }, _ => root_name(a) };
                if let (Some(n), "&") = (place, *o) { self.name(n, true); }
                self.expr(a);
            }
            ExprKind::Field(a, _) | ExprKind::Inst(a, _) | ExprKind::Try(a) | ExprKind::Comptime(_, a) => self.expr(a),
            ExprKind::Call(f, xs) => { self.expr(f); self.exprs(xs.iter().map(|x| &x.value)); }
            ExprKind::If(c, b, els) => {
                self.expr(c);
                self.block(b);
                match els.as_deref() { Some(Else::Block(b)) => self.block(b), Some(Else::If(e)) => self.expr(e), None => {} }
            }
            ExprKind::Match(s, arms) => { self.expr(s); for a in arms { self.arm(a); } }
            ExprKind::Lambda(f) => self.fun(f),
            ExprKind::Quote(_, hs) => self.exprs(hs.iter().map(|h| &h.1)),
            ExprKind::Do(b) => self.block(b),
            ExprKind::Num(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Bool(_) | ExprKind::Unit => {}
        }
    }
    fn arm(&mut self, a: &'a Arm) {
        let k = self.bound.len();
        if let Pat::Bind(n, _) = &a.pat { self.bound.push((&n.s, n.mark)); }
        self.exprs(&a.guard);
        match &a.body { ArmBody::Expr(e) => self.expr(e), ArmBody::Block(b) => self.block(b) }
        self.bound.truncate(k);
    }
    fn fun(&mut self, f: &'a Fun) {
        let k = self.bound.len();
        self.bound.extend(f.params.iter().map(|p| (p.name.s.as_str(), p.name.mark)));
        self.block(&f.body);
        self.bound.truncate(k);
    }
    fn block(&mut self, b: &'a [Stmt]) {
        let k = self.bound.len();
        for s in b {
            match &s.kind {
                StmtKind::Let { name, value, .. } => { self.expr(value); self.bound.push((&name.s, name.mark)); }
                StmtKind::Assign(_, a, b) => { if let Some(n) = root_name(a) { self.name(n, true); } self.expr(a); self.expr(b); }
                StmtKind::Return(e) => self.exprs(e),
                StmtKind::While(c, b) => { self.expr(c); self.block(b); }
                StmtKind::For(n, e, b) => { self.expr(e); let k = self.bound.len(); self.bound.push((&n.s, n.mark)); self.block(b); self.bound.truncate(k); }
                StmtKind::Arena(_, b) => self.block(b),
                StmtKind::WithValue(n, _, e) => { self.expr(e); self.bound.push((&n.s, n.mark)); }
                StmtKind::With(n, _, fs) => { for f in fs { self.fun(f); } self.bound.push((&n.s, n.mark)); }
                StmtKind::Expr(e) => self.expr(e),
                StmtKind::Break | StmtKind::Continue | StmtKind::MacroCall(_) => {}
            }
        }
        self.bound.truncate(k);
    }
}
/// Whether the code that `go` visits changes the variable `n`.
fn changes<'a>(n: &Name, go: impl FnOnce(&mut Walk<'a, '_>)) -> bool {
    let mut hit = false;
    go(&mut Walk { bound: vec![], f: &mut |k, c| hit |= c && k.s == n.s && k.mark == n.mark });
    hit
}

fn covers(have: &T, need: &T) -> bool { need.is_cap() && need.caps().iter().all(|n| have.caps().iter().any(|h| h.same(n))) }
/// `Chan<T>`. The errors of `recv` and `try_recv` could not be told from such values.
fn chan_of(t: &T, pos: Pos) -> Res<T> {
    if let Some(m) = t.members().iter().find(|m| matches!(m, T::Struct(id, _) if matches!(&**id, "::ClosedErr" | "::EmptyErr"))) {
        return err("E114", pos, format!("a channel cannot carry `{m}`, because `recv` and `try_recv` use it to report the state of the channel; put it in a struct"));
    }
    Ok(T::Chan(Rc::new(t.clone())))
}
/// A bundle's member with this name, and its position.
fn member(t: &T, name: &str) -> Option<(usize, T)> { match t { T::Caps(_, ts) => ts.iter().position(|t| t.cap_name() == name).map(|i| (i, ts[i].clone())), _ => None } }
fn list(ts: &[T]) -> String { ts.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(", ") }
/// Whether a call with `n` arguments is complete, or leaves out only capabilities at the end.
fn fits(n: usize, ps: &[(Mode, T)]) -> bool { n <= ps.len() && ps[n..].iter().all(|(m, t)| *m != Mode::Inout && t.is_cap()) }
/// The mark of the name that a call starts with.
fn head_mark(e: &Expr) -> u32 {
    match &e.kind {
        ExprKind::Id(n) => n.mark,
        ExprKind::Field(a, _) | ExprKind::Index(a, _) | ExprKind::Call(a, _) | ExprKind::Inst(a, _) | ExprKind::Try(a) | ExprKind::Un(_, a) => head_mark(a),
        _ => 0,
    }
}
/// Whether evaluating a simple expression calls anything.
fn calls(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Id(_) | ExprKind::Num(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Bool(_) | ExprKind::Unit => false,
        ExprKind::Un(_, a) | ExprKind::Field(a, _) => calls(a),
        ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) => calls(a) || calls(b),
        _ => true,
    }
}

impl Gen {
    /// Without `results`, `comptime` code is collected instead of used, and the output is a program that runs it.
    pub fn new(mods: Vec<Module>, files: Vec<String>, mark_mods: HashMap<u32, usize>, results: Option<HashMap<String, (T, Vec<u8>)>>, release: bool) -> Gen {
        Gen { mods, files, mark_mods, results, release, sites: vec![], made: HashMap::new(), out: String::new(), fs: vec![], n: 0, tags: HashMap::new(), insts: HashMap::new(), queue: VecDeque::new(), helpers: HashMap::new(),
            helper_queue: VecDeque::new(), checked: HashSet::new(), vregs: vec![], vnext: 0, changed: false, call_mark: 0,
            origins: vec![], origin: HashMap::new(), passed: HashMap::new(), valued: HashMap::new(), needs: vec![], task: None, task_uses: vec![], task_ok: false,
            code: HashMap::new(), cdefs: String::new(), cnames: HashMap::new(), lent_fns: vec![] }
    }
    fn fx(&mut self) -> &mut Fx { self.fs.last_mut().unwrap() }
    fn env(&self) -> Env { self.fs.last().unwrap().env.clone() }
    fn id(&mut self) -> usize { self.n += 1; self.n }
    fn tmp(&mut self) -> String { format!("%t{}", self.id()) }
    fn label(&mut self) -> String { format!("@l{}", self.id()) }
    fn place_label(&mut self, l: &str) { let f = self.fx(); f.body.push_str(l); f.body.push('\n'); }
    fn op(&mut self, class: char, rest: String) -> String { let t = self.tmp(); o!(self, "{t} ={class} {rest}"); t }
    fn flag(&mut self, cmp: String) -> String { let c = self.op('w', cmp); self.op('l', format!("extuw {c}")) }
    fn slot(&mut self, size: usize) -> String {
        let t = self.tmp();
        writeln!(self.fx().allocs, "\t{t} =l alloc8 {}", size.max(8).next_multiple_of(8)).unwrap();
        t
    }
    fn jmp(&mut self, l: &str) { o!(self, "jmp {l}"); }
    fn jnz(&mut self, c: &str, a: &str, b: &str) { o!(self, "jnz {c}, {a}, {b}"); }
    /// After a jump out: code that follows is unreachable, but still needs a block to live in.
    fn die(&mut self) { let l = self.label(); self.place_label(&l); self.fx().dead = true; }
    fn text(&mut self, s: &[u8]) -> String { let d = format!("$d{}", self.id()); writeln!(self.out, "data {d} = {{ {} }}", data_str(s)).unwrap(); d }
    fn str_const(&mut self, s: &str) -> String {
        let (d, h) = (self.text(s.as_bytes()), format!("$d{}", self.id()));
        writeln!(self.out, "data {h} = align 8 {{ l {d}, l {}, l 0 }}", s.len()).unwrap();
        h
    }
    fn at(&mut self, p: Pos) -> String { let s = format!("{}:{}:{}", self.files[p.file as usize], p.line, p.col); self.text(s.as_bytes()) }
    fn tag(&mut self, t: &T) -> usize { let n = self.tags.len() + 1; *self.tags.entry(t.key()).or_insert(n) }

    // -------------------------------------------------------- layout

    pub fn fields(&self, t: &T) -> Vec<(String, T, Option<Expr>)> {
        let T::Struct(id, args) = t else { return vec![] };
        if t.is_none() { return vec![]; }
        let (m, d) = self.decl(id);
        let Decl::Struct(s) = d else { unreachable!() };
        let env = Env { module: m, tvars: Rc::new(s.0.iter().map(|n| n.s.clone()).zip(args.iter().cloned()).collect()), own: Some(t.clone()) };
        s.1.iter().map(|f| (f.name.s.clone(), self.resolve(&f.ty, &env).expect("checked when the type was first used"), f.default.clone())).collect()
    }
    fn decl(&self, id: &str) -> (usize, Decl) {
        let (m, n) = id.split_once("::").unwrap();
        let m = self.mods.iter().position(|x| x.name == m).unwrap();
        (m, self.mods[m].decls[n].clone())
    }
    fn size_align(&self, t: &T) -> (usize, usize) {
        match t {
            T::Int(b, _) => (*b as usize / 8, *b as usize / 8),
            T::Bool => (1, 1), T::Char | T::F32 => (4, 4), T::Unit | T::Never => (0, 1),
            T::Array(t, n) => { let (s, a) = self.size_align(t); (s * n, a) }
            T::Simd(..) => (16, 8),
            T::Fn(..) => (16, 8), T::Str | T::List(_) | T::Soa(_) => (24, 8),
            T::Struct(..) => {
                let (mut s, mut a) = (0usize, 1);
                for (_, f, _) in self.fields(t) { let (fs, fa) = self.size_align(&f); s = s.next_multiple_of(fa) + fs; a = a.max(fa); }
                (s.next_multiple_of(a), a)
            }
            // The tag, then the payload at offset 8. Tags are the same in every union, so widening keeps them.
            T::Union(ts) => (8 + ts.iter().map(|t| self.size(t)).max().unwrap().next_multiple_of(8), 8),
            _ => (8, 8),
        }
    }
    fn size(&self, t: &T) -> usize { self.size_align(t).0 }
    fn field(&self, t: &T, name: &str) -> Option<(usize, T)> {
        let mut s = 0usize;
        for (n, f, _) in self.fields(t) { let (fs, fa) = self.size_align(&f); s = s.next_multiple_of(fa); if n == name { return Some((s, f)); } s += fs; }
        None
    }
    fn offsets(&self, t: &T) -> Vec<(String, T, usize)> { self.fields(t).into_iter().map(|(n, f, _)| { let o = self.field(t, &n).unwrap().0; (n, f, o) }).collect() }
    /// Offset of a column in an SoA, in bytes for each unit of capacity.
    fn column(&self, t: &T, name: &str) -> Option<(usize, T)> {
        let mut s = 0;
        for (n, f, _) in self.fields(t) { if n == name { return Some((s, f)); } s += self.size(&f); }
        None
    }
    fn check_finite(&self, t: &T, seen: &mut Vec<String>, pos: Pos) -> Res<()> {
        match t {
            T::Struct(..) => {
                let k = t.key();
                if seen.contains(&k) { return err("E110", pos, format!("`{t}` contains itself, so it has no finite size; hold it in a list")); }
                seen.push(k);
                for (_, f, _) in self.fields(t) { self.check_finite(&f, seen, pos)?; }
                seen.pop();
            }
            T::Array(t, _) => self.check_finite(t, seen, pos)?,
            T::Union(ts) => for t in ts { self.check_finite(t, seen, pos)?; },
            _ => {}
        }
        Ok(())
    }

    // -------------------------------------------------------- types

    /// Finds a declaration. Names that a macro introduced belong to the macro's module, unless the same expansion
    /// declared them.
    fn lookup_decl(&self, module: usize, name: &str, mark: u32) -> Option<(usize, String, Decl)> {
        if mark > 0 {
            let own = format!("{name}'{mark}");
            for m in [module, self.home(module, mark)] { if let Some(d) = self.mods[m].decls.get(&own) { return Some((m, own, d.clone())); } }
        }
        let module = self.home(module, mark);
        let (m, n) = match name.split_once('.') {
            Some((a, n)) => (*self.mods[module].imports.get(a)?, n),
            None => (module, name),
        };
        // The system's side of each capability must stay out of reach: calling it would need no token.
        if module != 0 && n.starts_with("native_") { return self.mods[m].decls.get(n).filter(|_| m != 0).map(|d| (m, n.to_string(), d.clone())); }
        for m in [m, 0] { if let Some(d) = self.mods[m].decls.get(n) { return Some((m, n.to_string(), d.clone())); } }
        None
    }
    fn home(&self, module: usize, mark: u32) -> usize { self.mark_mods.get(&mark).copied().unwrap_or(module) }
    /// Lists the capabilities in a bundle, including those of the bundles in it. `open` holds the bundles around it.
    fn bundle(&self, m: usize, n: &str, open: &mut Vec<(usize, String)>, out: &mut Vec<T>) -> Res<()> {
        let Decl::Bundle(ms) = &self.mods[m].decls[n] else { unreachable!() };
        open.push((m, n.into()));
        for (pos, path, mark) in ms.iter() {
            match self.lookup_decl(m, path, *mark) {
                Some((k, n, Decl::Cap(c))) => {
                    if !c.0.is_empty() { return err("E111", *pos, format!("`{path}` takes type arguments, so it cannot be in a bundle")); }
                    let t = T::Cap(format!("{}::{n}", self.mods[k].name).into(), vec![]);
                    if out.iter().any(|o| o.same(&t)) { return err("E122", *pos, format!("this puts `{t}` into the bundle twice")); }
                    if out.iter().any(|o| o.cap_name() == t.cap_name()) { return err("E122", *pos, format!("two members of the bundle would be called `{}`", t.cap_name())); }
                    out.push(t);
                }
                Some((k, n, Decl::Bundle(_))) => {
                    if open.contains(&(k, n.clone())) { return err("E110", *pos, format!("the bundle `{n}` contains itself")); }
                    // An error inside the other bundle is reported there. A clash between the two is reported here.
                    let mut inner = vec![];
                    self.bundle(k, &n, open, &mut inner)?;
                    for t in inner {
                        if out.iter().any(|o| o.same(&t)) { return err("E122", *pos, format!("this puts `{t}` into the bundle twice")); }
                        if out.iter().any(|o| o.cap_name() == t.cap_name()) { return err("E122", *pos, format!("two members of the bundle would be called `{}`", t.cap_name())); }
                        out.push(t);
                    }
                }
                _ => return err("E101", *pos, format!("no capability named `{path}`")),
            }
        }
        open.pop();
        Ok(())
    }
    fn resolve(&self, ty: &Ty, env: &Env) -> Res<T> {
        let zero = Pos::default();
        Ok(match ty {
            Ty::Unit => T::Unit,
            Ty::MacroCall(..) => unreachable!("expanded by the parser"),
            Ty::Num(n) => return err("E111", zero, format!("a number (`{n}`) is not a type argument here")),
            Ty::Slice(t) => T::List(Rc::new(self.resolve(t, env)?)),
            Ty::Union(ts) => T::union(ts.iter().map(|t| self.resolve(t, env)).collect::<Res<Vec<_>>>()?),
            Ty::Fn(ps, r) => T::Fn(ps.iter().map(|(m, t)| Ok((m.unwrap_or(Mode::Let), self.resolve(t, env)?))).collect::<Res<_>>()?, Rc::new(self.resolve(r, env)?)),
            Ty::Cap(t) => {
                let Ty::Path(pos, n, a, mark) = &**t else { unreachable!() };
                match self.lookup_decl(env.module, n, *mark) {
                    Some((m, n, Decl::Cap(c))) => {
                        if c.0.len() != a.len() { return err("E111", *pos, format!("`{n}` takes {} type argument(s)", c.0.len())); }
                        T::Cap(format!("{}::{n}", self.mods[m].name).into(), a.iter().map(|t| self.resolve(t, env)).collect::<Res<_>>()?)
                    }
                    Some((m, n, Decl::Bundle(_))) => {
                        if !a.is_empty() { return err("E111", *pos, format!("`{n}` takes 0 type argument(s)")); }
                        let mut ts = vec![];
                        self.bundle(m, &n, &mut vec![], &mut ts)?;
                        ts.sort_by_key(T::key);
                        T::Caps(format!("{}::{n}", self.mods[m].name).into(), Rc::new(ts))
                    }
                    _ => return err("E101", *pos, format!("no capability named `{n}`")),
                }
            }
            Ty::Path(pos, n, a, _) if n == "Array" => {
                let [t, Ty::Num(k)] = &a[..] else { return err("E111", *pos, "write `Array<Type, 16>`, with a number") };
                let k = k.replace('_', "");
                let k = match k.get(..2) { Some("0x") => usize::from_str_radix(&k[2..], 16), Some("0b") => usize::from_str_radix(&k[2..], 2), Some("0o") => usize::from_str_radix(&k[2..], 8), _ => k.parse() }.unwrap_or(usize::MAX);
                if k == 0 || k > MAX_ARRAY { return err("E111", *pos, format!("an array holds between 1 and {MAX_ARRAY} values")); }
                T::Array(Rc::new(self.resolve(t, env)?), k)
            }
            Ty::Path(pos, n, a, _) if n == "Simd" || n == "Mask" => {
                let [t, Ty::Num(k)] = &a[..] else { return err("E111", *pos, format!("write `{n}<Type, 16>`, with a number")) };
                let t = self.resolve(t, env)?;
                if !t.int() && !t.float() { return err("E111", *pos, format!("`{n}` holds integers or floats, not `{t}`")); }
                let t = T::Simd(Rc::new(t), n == "Mask");
                if *k != t.lanes().1.to_string() { let T::Simd(e, _) = &t else { unreachable!() }; return err("E111", *pos, format!("a vector has 128 bits, so `{n}` of `{e}` has {} values", t.lanes().1)); }
                t
            }
            Ty::Path(pos, n, a, mark) => {
                let args = a.iter().map(|t| self.resolve(t, env)).collect::<Res<Vec<_>>>()?;
                if args.is_empty() {
                    if let Some(t) = env.tvars.get(n) { return Ok(t.clone()); }
                    if let Some(t) = prim(n) { return Ok(t); }
                    if n == "Self" { if let Some(t) = &env.own { return Ok(t.clone()); } }
                }
                if let ("SoA", [t]) = (n.as_str(), &args[..]) {
                    if !matches!(t, T::Struct(..)) { return err("E111", *pos, "`SoA<T>` needs a struct"); }
                    return Ok(T::Soa(Rc::new(t.clone())));
                }
                if let ("Chan", [t]) = (n.as_str(), &args[..]) { return chan_of(t, *pos); }
                let Some((m, n, d)) = self.lookup_decl(env.module, n, *mark) else { return err("E101", *pos, format!("no type named `{n}`")); };
                let arity = |k: usize| if k != args.len() { err("E111", *pos, format!("`{n}` takes {k} type argument(s)")) } else { Ok(()) };
                match d {
                    Decl::Struct(s) => { arity(s.0.len())?; T::Struct(format!("{}::{n}", self.mods[m].name).into(), args) }
                    Decl::Alias(al) => {
                        arity(al.0.len())?;
                        let tvars = al.0.iter().map(|n| n.s.clone()).zip(args).collect();
                        self.resolve(&al.1, &Env { module: m, tvars: Rc::new(tvars), own: None })?
                    }
                    Decl::Cap(_) | Decl::Bundle(_) => return err("E105", *pos, format!("`{n}` is a capability; write `cap {n}`")),
                    _ => return err("E101", *pos, format!("`{n}` is not a type")),
                }
            }
        })
    }
    /// Resolves a type written in the program and checks it once.
    fn ty(&mut self, ty: &Ty, pos: Pos) -> Res<T> { let env = self.env(); self.ty_in(ty, &env, pos) }
    fn ty_in(&mut self, ty: &Ty, env: &Env, pos: Pos) -> Res<T> {
        let t = self.resolve(ty, env).map_err(|mut e| { if e.pos.line == 0 { e.pos = pos; } e })?;
        self.check_type(&t, pos)?;
        Ok(t)
    }
    fn check_type(&mut self, t: &T, pos: Pos) -> Res<()> {
        if !self.checked.insert(t.key()) { return Ok(()); }
        match t {
            T::Struct(id, args) => {
                if let Some((k, _)) = map_types(t) { self.check_type(k, pos)?; if let Some(why) = self.no_key(k, &mut vec![]) { return err("E111", pos, format!("`{k}` cannot be the key of a map, because {why}")); } }
                if !t.is_none() {
                    let (m, Decl::Struct(s)) = self.decl(id) else { unreachable!() };
                    let env = Env { module: m, tvars: Rc::new(s.0.iter().map(|n| n.s.clone()).zip(args.iter().cloned()).collect()), own: Some(t.clone()) };
                    for f in &s.1 {
                        let ft = self.ty_in(&f.ty, &env, f.name.pos)?;
                        if scoped(self, &ft) { return err("E105", f.name.pos, format!("a struct cannot hold `{ft}`")); }
                    }
                }
                self.check_finite(t, &mut vec![], pos)?;
            }
            T::List(e) | T::Soa(e) => { self.check_type(e, pos)?; if scoped(self, e) { return err("E105", pos, format!("a list cannot hold `{e}`")); } }
            T::Array(e, n) => {
                self.check_type(e, pos)?;
                if scoped(self, e) { return err("E105", pos, format!("an array cannot hold `{e}`")); }
                self.check_finite(t, &mut vec![], pos)?;
                if self.size(e) * n > MAX_ARRAY { return err("E111", pos, format!("`{t}` takes more than {MAX_ARRAY} bytes; use a list, because arrays live on the stack")); }
            }
            T::Union(ts) => for t in ts { self.check_type(t, pos)?; },
            T::Chan(e) => { self.check_type(e, pos)?; if scoped(self, e) { return err("E105", pos, format!("a channel cannot hold `{e}`")); } }
            T::Fn(ps, r) => { for (_, t) in ps { self.check_type(t, pos)?; } self.check_type(r, pos)?; }
            _ => {}
        }
        Ok(())
    }

    // -------------------------------------------------------- values

    fn unit(&self) -> V { self.val(T::Unit, "0", 0) }
    fn never(&self) -> V { self.val(T::Never, "0", 0) }
    fn val(&self, t: T, r: impl Into<String>, reg: u32) -> V { let reg = if has_ptr(self, &t) { reg } else { 0 }; V { t, r: r.into(), reg, shared: Share::No, life: 0, whole: false } }
    /// A value that uses memory of something else.
    fn lent(&self, t: T, r: impl Into<String>, reg: u32, shared: Share, life: usize, whole: bool) -> V {
        let v = self.val(t, r, reg);
        if has_heap(self, &v.t) { V { shared, life, whole, ..v } } else { v }
    }

    // -------------------------------------------------------- owners

    fn hold(&mut self, held: Held) -> usize { let id = self.id(); self.fx().cleanups.push(Cleanup { id, held }); id }
    /// Registers a new value as a temporary, which is freed at the end of the statement unless something takes it.
    fn temp(&mut self, v: V) -> V {
        if !has_heap(self, &v.t) { return V { shared: Share::No, life: 0, whole: false, ..v }; }
        let life = self.hold(Held::Value(v.t.clone(), v.r.clone()));
        V { shared: Share::No, life, whole: true, ..v }
    }
    /// The caller of this now has to free the value.
    fn take(&mut self, v: &V) { if v.shared == Share::No && v.life > 0 { self.fx().cleanups.retain(|c| c.id != v.life); } }
    /// Makes a value own its memory, so that it can be stored.
    fn own(&mut self, v: V) -> V { if v.shared == Share::No { v } else { let v = self.copy(v); self.temp(v) } }
    /// `own` for the value of `e`. A variable that nothing uses afterwards gives its value away instead of copying it.
    fn own_of(&mut self, v: V, e: &Expr) -> V {
        if v.shared != Share::No && v.whole { if let ExprKind::Id(n) = &e.kind { if self.last_use(n, &v) { return self.move_out(v, n); } } }
        self.own(v)
    }
    fn last_use(&mut self, n: &Name, v: &V) -> bool {
        let f = self.fx();
        let Some(i) = f.locals.iter().rposition(|l| l.name == n.s && l.mark == n.mark) else { return false };
        let l = &f.locals[i];
        if !l.own || l.id == 0 || l.life != v.life || l.lent != Lent::No || f.pins.contains(&l.life) || f.locals.iter().any(|x| x.life == l.life && x.id != l.id) { return false; }
        let k = (n.s.clone(), n.mark);
        for (depth, u) in f.uses.iter().rev().enumerate() {
            let Some((at, count)) = u.last.get(&k) else { return false };
            if *at != u.at || depth == 0 && *count != 1 || depth > 0 && !u.tail { return false; }
            if u.start <= i { return true; }
        }
        // A parameter
        true
    }
    /// Takes the value out of a variable. Its cleanup still runs, and must find nothing to free.
    fn move_out(&mut self, v: V, n: &Name) -> V {
        let l = self.fx().locals.iter().rev().find(|l| l.name == n.s && l.mark == n.mark).cloned().unwrap();
        let s = self.slot(self.size(&v.t));
        self.store(&v.t, &v.r, &s);
        let n = self.size(&l.t);
        // A constant stays: it owns nothing, and the next call of this function needs it.
        if !l.addr.starts_with('$') { o!(self, "call $memset(l {}, w 0, l {n})", l.addr); }
        self.temp(V { r: s, ..v })
    }
    fn copy(&mut self, v: V) -> V {
        if !has_heap(self, &v.t) { return V { shared: Share::No, life: 0, whole: false, ..v }; }
        let s = self.slot(self.size(&v.t));
        self.copy_part(&v.t, &s, &v.r);
        V { r: s, shared: Share::No, life: 0, whole: false, ..v }
    }
    /// Turns a borrow of something changeable into a safe one. `place` is the borrowed expression, and `go` visits
    /// the code that runs while the borrow lasts.
    fn settle<'a>(&mut self, v: V, place: &Expr, go: impl FnOnce(&mut Walk<'a, '_>)) -> V {
        if v.shared != Share::Var { return v; }
        if let Some(n) = root_name(place) { if !changes(n, go) { return V { shared: Share::Fixed, ..v }; } }
        self.own(v)
    }
    fn drop_at(&mut self, t: &T, addr: &str) {
        if !has_heap(self, t) { return; }
        let f = match t { T::Str => "$rt_str_drop".into(), T::Chan(_) => "$rt_chan_drop".into(), T::Fn(..) => "$rt_fn_drop".into(), _ => self.helper("drop", t) };
        o!(self, "call {f}(l {addr})");
    }
    /// Leaves the cleanups from index `from` on. `v` is a value that must outlive them.
    fn close(&mut self, from: usize, mut v: V) -> V {
        if self.fx().dead { self.fx().cleanups.truncate(from); return v; }
        let Some(first) = self.fx().cleanups.get(from).map(|c| c.id) else { return v };
        let (inside, mut skip) = (v.life >= first, 0);
        if inside { if v.whole { skip = v.life; } else { v = self.copy(v); } }
        self.cleanup(from, skip);
        self.fx().cleanups.truncate(from);
        if inside { self.temp(v) } else { v }
    }

    fn load(&mut self, t: &T, addr: &str) -> String {
        if t.agg() { return addr.into(); }
        let op = match t {
            T::Unit | T::Never => return "0".into(),
            T::Int(8, true) => "loadsb", T::Int(8, _) | T::Bool => "loadub", T::Int(16, true) => "loadsh", T::Int(16, _) => "loaduh",
            T::Int(32, true) => "loadsw", T::Int(32, _) | T::Char => "loaduw", T::F32 => "loads", T::F64 => "loadd", _ => "loadl",
        };
        let r = self.op(t.class(), format!("{op} {addr}"));
        if t.is_cap() { let o = self.origin_of(t, addr); self.origin.insert(r.clone(), o); }
        r
    }
    /// Copies the bytes of a value to an address.
    fn store(&mut self, t: &T, r: &str, addr: &str) {
        let op = match t {
            T::Unit | T::Never => return,
            T::Simd(..) => { let v = self.op('v', format!("loadv {r}")); o!(self, "storev {v}, {addr}"); return; }
            t if t.agg() => { let n = self.size(t); if n > 256 { o!(self, "call $memmove(l {addr}, l {r}, l {n})"); } else if n > 0 { o!(self, "blit {r}, {addr}, {n}"); } return; }
            T::Int(8, _) | T::Bool => "storeb", T::Int(16, _) => "storeh", T::Int(32, _) | T::Char => "storew", T::F32 => "stores", T::F64 => "stored", _ => "storel",
        };
        o!(self, "{op} {r}, {addr}");
        if t.is_cap() {
            let new = self.origin_of(t, r);
            let old = self.origin.entry(addr.into()).or_insert_with(|| vec![vec![]; new.len()]);
            for (o, n) in old.iter_mut().zip(new) { for k in n { if !o.contains(&k) { o.push(k); } } }
        }
    }
    /// Where a capability in a register comes from. Anything unknown counts as a parameter of an unknown function.
    fn origin_of(&mut self, t: &T, r: &str) -> From {
        if let Some(f) = self.origin.get(r) { return f.clone(); }
        t.caps().iter().map(|c| vec![self.new_origin(Origin::Param { frame: String::new(), at: 0 }, c)]).collect()
    }
    fn new_origin(&mut self, o: Origin, c: &T) -> usize {
        self.origins.push((o, matches!(c, T::Cap(id, _) if &**id == "::Scope")));
        self.origins.len() - 1
    }
    fn add(&mut self, a: &str, off: usize) -> String { if off == 0 { a.into() } else { self.op('l', format!("add {a}, {off}")) } }
    fn helper(&mut self, kind: &'static str, t: &T) -> String {
        let k = format!("{kind} {}", t.key());
        if let Some(s) = self.helpers.get(&k) { return s.clone(); }
        let s = format!("$h_{kind}{}", self.id());
        self.helpers.insert(k, s.clone());
        self.helper_queue.push_back((s.clone(), kind, t.clone()));
        s
    }
    /// Makes a value safe to hand to the caller, who will have to free it.
    fn outlive(&mut self, v: V, pos: Pos, what: &str) -> Res<V> {
        if v.reg >= 2 { return err("E103", pos, format!("this value lives in an arena that ends before {what}")); }
        // Memory in an arena outside a handler is copied even if this value is its only user.
        if v.reg == 1 { let v = self.copy(v); return Ok(V { reg: 0, ..v }); }
        Ok(v)
    }
    /// Whether every part of a type passes `ok`. `ok` decides about types without parts.
    fn all_parts(&self, t: &T, seen: &mut Vec<String>, ok: &dyn Fn(&T) -> bool) -> bool {
        match t {
            T::List(e) | T::Array(e, _) => ok(t) && self.all_parts(e, seen, ok),
            T::Struct(..) => {
                let k = t.key();
                // A struct that contains itself in a list is as good as its other parts.
                if seen.contains(&k) { return true; }
                seen.push(k);
                self.fields(t).iter().all(|f| self.all_parts(&f.1, seen, ok))
            }
            T::Union(ts) => ts.iter().all(|t| self.all_parts(t, seen, ok)),
            T::Soa(e) => ok(t) && self.all_parts(e, seen, ok),
            _ => ok(t),
        }
    }
    fn can_compare(&self, t: &T) -> bool { self.all_parts(t, &mut vec![], &|t| !matches!(t, T::Fn(..) | T::Chan(_) | T::Cap(..) | T::Caps(..) | T::Arena)) }
    /// Why a type cannot be the key of a map.
    fn no_key(&self, t: &T, seen: &mut Vec<String>) -> Option<String> {
        match t {
            T::F32 | T::F64 => Some("a float can be unequal to itself".into()),
            T::Fn(..) | T::Chan(_) | T::Cap(..) | T::Caps(..) | T::Arena | T::Ast | T::Soa(_) | T::Simd(..) => Some(format!("a `{t}` has no hash")),
            T::List(e) | T::Array(e, _) => self.no_key(e, seen),
            T::Union(ts) => ts.iter().find_map(|t| self.no_key(t, seen)),
            T::Struct(..) => {
                if map_types(t).is_some() { return Some(format!("a `{t}` has no hash")); }
                if seen.contains(&t.key()) { return None; }
                seen.push(t.key());
                self.fields(t).iter().find_map(|f| self.no_key(&f.1, seen))
            }
            _ => None,
        }
    }
    /// Converts to a wider union, or checks that the types agree.
    fn conv(&mut self, v: V, t: &T, pos: Pos) -> Res<V> {
        if matches!(v.t, T::Never) { return Ok(V { t: t.clone(), ..v }); }
        if v.t.same(t) { return Ok(V { t: t.clone(), ..v }); }
        if v.t.is_cap() && covers(&v.t, t) { return Ok(self.project(&v, t)); }
        if let T::Union(ts) = t {
            if v.t.members().iter().all(|m| ts.iter().any(|t| t.same(m))) {
                let n = self.size(t);
                let s = self.slot(n);
                if matches!(v.t, T::Union(_)) { self.store(&v.t, &v.r, &s); }
                else {
                    let tag = self.tag(&v.t);
                    o!(self, "storel {tag}, {s}");
                    let p = self.add(&s, 8);
                    self.store(&v.t, &v.r, &p);
                }
                if v.shared == Share::No && v.life > 0 {
                    if let Some(c) = self.fx().cleanups.iter_mut().find(|c| c.id == v.life) { c.held = Held::Value(t.clone(), s.clone()); }
                }
                return Ok(V { t: t.clone(), r: s, ..v });
            }
        }
        err("E100", pos, format!("expected `{t}`, found `{}`", v.t))
    }
    fn as_want(&mut self, v: V, w: &W, pos: Pos) -> Res<V> {
        match w { W::Any => Ok(v), W::Drop | W::Ty(T::Unit) if !matches!(v.t, T::Never) && matches!(w, W::Drop) => Ok(self.unit()), W::Drop => Ok(v), W::Ty(t) => { let t = t.clone(); self.conv(v, &t, pos) } }
    }
    fn expr_ty(&mut self, e: &Expr, t: &T) -> Res<V> { let v = self.expr(e, &W::Ty(t.clone()))?; self.conv(v, t, e.pos) }

    // -------------------------------------------------------- names and places

    fn lookup(&mut self, level: usize, name: &str, mark: u32) -> Res<Option<Local>> {
        let f = &self.fs[level];
        let hit = |l: &&Local| l.name == name && l.mark == mark;
        if let Some(l) = f.locals.iter().rev().find(hit) { return Ok(Some(l.clone())); }
        if let Some(c) = f.captures.iter().find(|c| c.local.name == name && c.local.mark == mark) { return Ok(Some(c.local.clone())); }
        let outer = f.outer;
        if outer == Outer::None { return Ok(None); }
        let Some(from) = self.lookup(level - 1, name, mark)? else { return Ok(None) };
        self.still_here(level - 1, &from, Pos::default())?;
        let (sz, by_ref) = (self.size(&from.t), outer == Outer::ByRef);
        if by_ref { self.lend(level - 1, name, mark, Lent::Reads); }
        let in_task = outer == Outer::Task && (from.t.is_cap() || from.task);
        if !by_ref && !in_task && (scoped(self, &from.t) || from.task) {
            if from.task { return self.task_only(name, Pos::default()); }
            return err("E105", Pos::default(), format!("a function value cannot use `{name}`: its type would not show that it needs `{}`", from.t));
        }
        let f = &mut self.fs[level];
        let off = f.cap_size;
        let words = if let T::Caps(_, ts) = &from.t { ts.len() } else { 1 };
        f.cap_size += if by_ref { 8 } else { sz.max(8 * words).next_multiple_of(8) };
        self.n += 1;
        let a = format!("%c{}", self.n);
        let f = &mut self.fs[level];
        writeln!(f.allocs, "\t{a} =l add %env, {off}").unwrap();
        let mut addr = a.clone();
        if by_ref { addr = format!("{a}p"); writeln!(f.allocs, "\t{addr} =l loadl {a}").unwrap(); }
        // A task has its own copy of a bundle's list, because the original may be gone by then.
        if !by_ref && matches!(from.t, T::Caps(..)) { addr = format!("{a}p"); writeln!(f.allocs, "\t{addr} =l alloc8 8\n\tstorel {a}, {addr}").unwrap(); }
        if let Some(o) = self.origin.get(&from.addr).cloned() { self.origin.insert(addr.clone(), o); }
        let f = &mut self.fs[level];
        let reg = if matches!(from.t, T::Arena) { 1 } else { 0 };
        let local = Local { addr, mutable: by_ref && from.mutable, root: Root::Ext, reg, life: 0, whole: false, own: false, id: 0, ..from.clone() };
        f.captures.push(Capture { local: local.clone(), from, off });
        Ok(Some(local))
    }
    fn local(&mut self, n: &Name) -> Res<Option<Local>> {
        let level = self.fs.len() - 1;
        self.lookup(level, &n.s, n.mark).map_err(|mut e| { if e.pos.line == 0 { e.pos = n.pos; } e })
    }
    fn task_only<X>(&self, name: &str, pos: Pos) -> Res<X> {
        err("E105", pos, format!("a handler for `Scope` can only call `{name}` or pass it to another `spawn`, because the task may use capabilities that end with their block"))
    }
    /// Records what handlers do with a variable.
    fn lend(&mut self, level: usize, name: &str, mark: u32, how: Lent) {
        let f = &mut self.fs[level];
        let hit = |l: &&mut Local| l.name == name && l.mark == mark;
        if let Some(l) = f.locals.iter_mut().rev().find(hit).or_else(|| f.captures.iter_mut().map(|c| &mut c.local).find(|l| hit(&l))) { l.lent = l.lent.max(how); }
    }
    fn still_here(&self, level: usize, l: &Local, pos: Pos) -> Res<()> {
        match self.fs[level].moved.get(&l.id) {
            Some(p) if l.id > 0 => err("E107", pos, format!("`{}` was passed to a `sink` parameter at {}:{}, so it has no value here", l.name, p.line, p.col)),
            _ => Ok(()),
        }
    }
    fn bind(&mut self, n: &Name, t: T, addr: String, mutable: bool, root: Root, reg: u32) -> &mut Local {
        let reg = if has_ptr(self, &t) { reg } else { 0 };
        let ls = &mut self.fx().locals;
        ls.push(Local { name: n.s.clone(), mark: n.mark, addr, t, mutable, root, reg, life: 0, whole: false, own: false, id: 0, lent: Lent::No, gives: false, task: false });
        ls.last_mut().unwrap()
    }
    /// Binds a borrowed or simple value to a name that never changes.
    fn bind_value(&mut self, n: &Name, v: V) {
        if n.s == "_" { return; }
        let s = self.slot(self.size(&v.t));
        self.store(&v.t, &v.r, &s);
        let id = self.id();
        let l = self.bind(n, v.t, s, false, Root::No, v.reg);
        (l.id, l.life, l.whole) = (id, v.life, v.whole);
    }
    /// `let` and `var`: ends the statement that began at cleanup `from`, and gives its value to a variable.
    fn declare(&mut self, n: &Name, v: V, from: usize, var: bool) {
        let v = self.close(from, v);
        if n.s == "_" { let unit = self.unit(); self.close(from, unit); return; }
        if v.shared != Share::No { return self.bind_value(n, v); }
        // A temporary already has a place of its own.
        let addr = if v.life > 0 { self.take(&v); v.r.clone() } else { let s = self.slot(self.size(&v.t)); self.store(&v.t, &v.r, &s); s };
        let own = has_heap(self, &v.t) && (var || v.life > 0);
        let life = if own { self.hold(Held::Value(v.t.clone(), addr.clone())) } else { 0 };
        let (root, reg) = if var { let id = self.new_var(v.reg); (Root::Var(id, self.fx().depth), 0) } else { (Root::No, v.reg) };
        let id = self.id();
        let l = self.bind(n, v.t, addr, var, root, reg);
        (l.id, l.life, l.whole, l.own) = (id, life, own, own);
    }
    fn is_module(&mut self, e: &Expr) -> Res<Option<usize>> {
        if let ExprKind::Id(n) = &e.kind { if self.local(n)?.is_none() { let m = self.home(self.env().module, n.mark); return Ok(self.mods[m].imports.get(&n.s).copied()); } }
        Ok(None)
    }

    /// Finds a place. Its indexes are computed first, because they may run code that moves the place.
    fn loc(&mut self, e: &Expr) -> Res<Loc> {
        let mut ixs = vec![];
        // Only variables can move. Constants are computed where they are used.
        if let Some(n) = root_name(e) { if self.local(n)?.is_some() { self.indexes(e, &mut ixs)?; } }
        self.loc_at(e, &mut ixs.into_iter())
    }
    fn indexes(&mut self, e: &Expr, out: &mut Vec<V>) -> Res<()> {
        match &e.kind {
            ExprKind::Field(b, _) => self.indexes(b, out),
            ExprKind::Index(b, i) if !is_range(i) => {
                self.indexes(b, out)?;
                let key = self.type_of_place(b).ok().and_then(|t| map_types(&t).map(|m| m.0.clone())).unwrap_or(INT);
                let v = self.expr_ty(i, &key)?;
                out.push(v);
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn loc_at(&mut self, e: &Expr, ixs: &mut std::vec::IntoIter<V>) -> Res<Loc> {
        match &e.kind {
            ExprKind::Id(n) => if let Some(l) = self.local(n)? {
                self.still_here(self.fs.len() - 1, &l, n.pos)?;
                if l.task && !std::mem::take(&mut self.task_ok) { return self.task_only(&n.s, n.pos); }
                let reg = if let Root::Var(id, _) = l.root { if has_ptr(self, &l.t) { self.vregs[id] } else { 0 } } else { l.reg };
                return Ok(Loc { t: l.t, addr: l.addr, reg, root: l.root, mutable: l.mutable, share: if l.mutable { Share::Var } else { Share::Fixed }, row: None, life: l.life, whole: l.whole, lent: l.lent });
            },
            ExprKind::Field(b, n) if self.is_module(b)?.is_none() => {
                let b = self.loc_at(b, ixs)?;
                let missing = || err("E101", e.pos, format!("`{}` has no field `{n}`", b.t));
                if let T::Caps(..) = &b.t {
                    let Some((i, t)) = member(&b.t, n) else { return missing() };
                    let rec = self.load(&b.t, &b.addr);
                    let addr = self.add(&rec, 8 * i);
                    let from = vec![self.origin_of(&b.t, &rec).swap_remove(i)];
                    self.origin.insert(addr.clone(), from);
                    return Ok(b.part(t, addr, None));
                }
                if !matches!(b.t, T::Struct(..)) { return missing(); }
                if let Some((l, i)) = &b.row {
                    let Some((col, t)) = self.column(&b.t, n) else { return missing() };
                    let p = self.op('l', format!("loadl {l}"));
                    let capp = self.add(l, 16);
                    let cap = self.op('l', format!("loadl {capp}"));
                    let cap = self.op('l', format!("shr {cap}, 1"));
                    let c = self.op('l', format!("mul {cap}, {col}"));
                    let k = self.op('l', format!("mul {i}, {}", self.size(&t)));
                    let p = self.op('l', format!("add {p}, {c}"));
                    let addr = self.op('l', format!("add {p}, {k}"));
                    return Ok(b.part(t, addr, None));
                }
                let Some((off, t)) = self.field(&b.t, n) else { return missing() };
                let addr = self.add(&b.addr, off);
                return Ok(b.part(t, addr, None));
            }
            ExprKind::Index(b, i) if !is_range(i) => {
                let b = self.loc_at(b, ixs)?;
                let key = map_types(&b.t).map_or(INT, |m| m.0.clone());
                let i = match ixs.next() { Some(v) => v, None => self.expr_ty(i, &key)? };
                if map_types(&b.t).is_some() { return self.map_place(b, i, e.pos); }
                let i = i.r;
                let n = match &b.t { T::Array(_, n) => *n, T::Simd(_, false) => b.t.lanes().1, _ => 0 };
                let b = if n > 0 { Loc { addr: self.view(&b.addr, n), ..b } } else { b };
                let lenp = self.add(&b.addr, 8);
                let len = self.op('l', format!("loadl {lenp}"));
                let c = self.op('w', format!("cultl {i}, {len}"));
                let (ok, bad) = (self.label(), self.label());
                self.jnz(&c, &ok, &bad);
                self.place_label(&bad);
                let at = self.at(e.pos);
                o!(self, "call $rt_oob(l {at}, l {i}, l {len})");
                o!(self, "hlt");
                self.place_label(&ok);
                let t = match &b.t {
                    T::Str => T::Int(8, false),
                    T::List(t) | T::Array(t, _) | T::Simd(t, false) => (**t).clone(),
                    T::Soa(t) => { let (t, row) = ((**t).clone(), Some((b.addr.clone(), i))); return Ok(b.part(t, String::new(), row)); }
                    t => return err("E100", e.pos, format!("`{t}` cannot be indexed")),
                };
                let p = self.op('l', format!("loadl {}", b.addr));
                let k = self.op('l', format!("mul {i}, {}", self.size(&t)));
                let addr = self.op('l', format!("add {p}, {k}"));
                let mutable = b.mutable && !matches!(b.t, T::Str);
                return Ok(Loc { mutable, ..b.part(t, addr, None) });
            }
            _ => {}
        }
        let v = self.value(e, &W::Any)?;
        let addr = if v.t.agg() { v.r.clone() } else { let s = self.slot(8); self.store(&v.t, &v.r, &s); s };
        Ok(Loc { t: v.t, addr, reg: v.reg, root: Root::No, mutable: false, share: v.shared, row: None, life: v.life, whole: v.whole, lent: Lent::No })
    }
    /// `m[key]`: the value of a key that the map has.
    fn map_place(&mut self, m: Loc, key: V, pos: Pos) -> Res<Loc> {
        let k = self.map_call(&m.t, "find", &[m.addr.clone(), key.r.clone()]);
        let c = self.op('w', format!("csgel {k}, 0"));
        let (ok, bad) = (self.label(), self.label());
        self.jnz(&c, &ok, &bad);
        self.place_label(&bad);
        o!(self, "call $rt_show_begin()");
        self.show_lit("the map has no key ");
        self.show(&key, true);
        let at = self.at(pos);
        o!(self, "call $rt_show_fail(l {at})");
        o!(self, "hlt");
        self.place_label(&ok);
        let T::List(entry) = self.field(&m.t, "entries").unwrap().1 else { unreachable!() };
        let (off, t) = self.field(&entry, "value").unwrap();
        let addr = self.element(&m.addr, &k, self.size(&entry));
        let addr = self.add(&addr, off);
        Ok(m.part(t, addr, None))
    }
    /// Calls a function of `Map` in the prelude that returns a number.
    fn map_call(&mut self, t: &T, name: &str, args: &[String]) -> String {
        let f = self.struct_fn(t, name).unwrap();
        let ps = &f.fun.params;
        let (kt, _) = map_types(t).unwrap();
        let xs: Vec<(T, String)> = ps.iter().zip(args).map(|(p, a)| (if p.ty.is_none() || p.name.s == "other" { t.clone() } else { kt.clone() }, a.clone())).collect();
        let vars = f.own_vars.iter().cloned().collect();
        let sym = self.instance(f, vars);
        self.emit_call(&sym, None, &xs, &INT)
    }
    fn read(&mut self, l: &Loc) -> V {
        let r = if l.row.is_some() {
            let s = self.slot(self.size(&l.t));
            for (_, t, a, off) in self.row_cells(l) { let v = self.load(&t, &a); let d = self.add(&s, off); self.store(&t, &v, &d); }
            s
        } else { self.load(&l.t, &l.addr) };
        let v = self.lent(l.t.clone(), r, l.reg, l.share, l.life, l.whole);
        // Any call may run a handler that changes this variable, so a borrow could end at any time.
        if l.lent == Lent::Changes { self.own(v) } else { v }
    }
    fn row_cells(&mut self, l: &Loc) -> Vec<(String, T, String, usize)> {
        let (list, i) = l.row.clone().unwrap();
        let p = self.op('l', format!("loadl {list}"));
        let capp = self.add(&list, 16);
        let cap = self.op('l', format!("loadl {capp}"));
        let cap = self.op('l', format!("shr {cap}, 1"));
        self.offsets(&l.t).into_iter().map(|(n, t, off)| {
            let col = self.column(&l.t, &n).unwrap().0;
            let c = self.op('l', format!("mul {cap}, {col}"));
            let k = self.op('l', format!("mul {i}, {}", self.size(&t)));
            let q = self.op('l', format!("add {p}, {c}"));
            (n, t, self.op('l', format!("add {q}, {k}")), off)
        }).collect()
    }
    /// Checks that memory in `reg` may be stored under `root`, and records it there.
    fn join(&mut self, root: Root, reg: u32, pos: Pos) -> Res<()> {
        match root {
            Root::Var(id, depth) => {
                if reg >= 2 && reg - 1 > depth { return err("E103", pos, "this value lives in an arena that ends before the variable it is stored in"); }
                if reg > self.vregs[id] { self.vregs[id] = reg; self.changed = true; }
                Ok(())
            }
            _ if reg >= 2 => err("E103", pos, "this value lives in an arena, and would escape to the caller"),
            _ => Ok(()),
        }
    }
    /// Prepares a value for storage inside a variable: checks regions and makes it own its memory. The caller has
    /// to store it right away.
    fn keep(&mut self, v: V, root: Root, e: &Expr) -> Res<V> {
        let pos = e.pos;
        let v = if root == Root::Ext { self.outlive(v, pos, "the caller's variable does")? } else { v };
        self.join(root, v.reg, pos)?;
        let v = self.own_of(v, e);
        self.take(&v);
        Ok(v)
    }
    fn write(&mut self, l: &Loc, v: V, e: &Expr) -> Res<()> {
        let v = self.conv(v, &l.t.clone(), e.pos)?;
        let v = self.keep(v, l.root, e)?;
        if l.row.is_some() {
            for (_, t, a, off) in self.row_cells(l) { self.drop_at(&t, &a); let s = self.add(&v.r, off); let x = self.load(&t, &s); self.store(&t, &x, &a); }
        } else { self.drop_at(&l.t, &l.addr); self.store(&l.t, &v.r, &l.addr); }
        Ok(())
    }

    // -------------------------------------------------------- statements

    fn block(&mut self, b: &[Stmt], w: &W) -> Res<V> {
        let (n, from) = (self.fx().locals.len(), self.fx().cleanups.len());
        self.fx().blocks.push(n);
        self.hold(Held::CText(Default::default()));
        let v = self.stmts(b, w)?;
        self.fx().blocks.pop();
        if scoped(self, &v.t) && self.fx().locals[n..].iter().any(|l| l.gives) { return err("E105", b.last().unwrap().pos, format!("`{}` cannot leave a block that binds a handler", v.t)); }
        let v = self.close(from, v);
        self.fx().locals.truncate(n);
        Ok(v)
    }
    fn stmts(&mut self, b: &[Stmt], w: &W) -> Res<V> {
        let mut last: HashMap<(String, u32), (usize, usize)> = HashMap::new();
        for (i, s) in b.iter().enumerate() {
            Walk { bound: vec![], f: &mut |n, _| { let e = last.entry((n.s.clone(), n.mark)).or_default(); *e = (i, if e.0 == i { e.1 + 1 } else { 1 }); } }.block(std::slice::from_ref(s));
        }
        let start = self.fx().blocks.last().copied().unwrap_or(0);
        self.fx().uses.push(Uses { last, at: 0, tail: false, start });
        let v = self.stmts_in(b, w);
        self.fx().uses.pop();
        v
    }
    fn stmts_in(&mut self, b: &[Stmt], w: &W) -> Res<V> {
        for (i, s) in b.iter().enumerate() {
            let u = self.fx().uses.last_mut().unwrap();
            u.at = i;
            u.tail = match &s.kind { StmtKind::Expr(e) | StmtKind::Return(Some(e)) | StmtKind::Let { value: e, .. } => matches!(e.kind, ExprKind::If(..) | ExprKind::Match(..)), _ => false };
            let last = i + 1 == b.len();
            let from = self.fx().cleanups.len();
            let w = if last { w } else { &W::Drop };
            let v = self.stmt(s, w, &b[i + 1..])?;
            let v = if self.fx().dead { self.never() } else if last { self.as_want(v, w, s.pos)? } else { v };
            // Declarations have ended their statement already, and their cleanups last as long as the block.
            let v = if matches!(s.kind, StmtKind::Let { .. } | StmtKind::WithValue(..)) && !self.fx().dead { v } else { self.close(from, v) };
            if last { return Ok(v); }
        }
        Ok(self.unit())
    }
    /// Frees what the cleanups from index `from` on own, except for `skip`.
    fn cleanup(&mut self, from: usize, skip: usize) {
        for c in self.fx().cleanups[from..].iter().rev().cloned().collect::<Vec<_>>() {
            let (f, s) = match c.held {
                Held::Arena(s) => ("arena_free", s),
                Held::Scope(s) => ("scope_end", s),
                Held::Value(t, a) => { if c.id != skip { self.drop_at(&t, &a); } continue; }
                Held::CText(s) => { if let Some(s) = &*s.borrow() { o!(self, "call $rt_c_free(l {s})"); } continue; }
            };
            let p = self.op('l', format!("loadl {s}"));
            o!(self, "call $rt_{f}(l {p})");
        }
    }
    fn ret(&mut self, v: V, pos: Pos) -> Res<()> {
        let t = self.fx().ret.clone();
        let v = self.conv(v, &t, pos)?;
        let v = self.outlive(v, pos, "the function returns")?;
        // Returning a whole variable moves it.
        let v = if v.shared == Share::No || v.whole { v } else { self.copy(v) };
        self.cleanup(0, v.life);
        if t.agg() { self.store(&t, &v.r, "%ret"); o!(self, "ret"); }
        else if matches!(t, T::Unit | T::Never) { o!(self, "ret"); }
        else { o!(self, "ret {}", v.r); }
        self.die();
        Ok(())
    }
    fn new_var(&mut self, reg: u32) -> usize {
        let id = self.vnext;
        self.vnext += 1;
        if self.vregs.len() <= id { self.vregs.push(0); }
        self.vregs[id] = self.vregs[id].max(reg);
        id
    }

    /// `rest` is what follows in the same block.
    fn stmt(&mut self, s: &Stmt, w: &W, rest: &[Stmt]) -> Res<V> {
        let from = self.fx().cleanups.len();
        match &s.kind {
            StmtKind::Expr(e) => return self.expr(e, w),
            StmtKind::Let { var, name, ty, value } => {
                let v = match ty {
                    Some(t) => { let t = self.ty(t, name.pos)?; self.expr_ty(value, &t)? }
                    None => self.expr(value, &W::Any)?,
                };
                if matches!(v.t, T::Never) { return Ok(self.never()); }
                if matches!(v.t, T::Arena) { return err("E105", value.pos, "an arena cannot be stored"); }
                if *var && scoped(self, &v.t) { return err("E105", value.pos, format!("`{}` cannot be stored in a `var`", v.t)); }
                let v = if *var { self.own_of(v, value) } else { self.settle(v, value, |w| w.block(rest)) };
                self.declare(name, v, from, *var);
            }
            StmtKind::Assign(op, target, value) => {
                let t = self.type_of_place(target)?;
                // The value comes first, but its type may come from the target.
                let mut v = self.expr_ty(value, &t)?;
                if let (ExprKind::Id(n), "=") = (&target.kind, op.as_str()) { if let Some(l) = self.local(n)? { self.fx().moved.remove(&l.id); } }
                let l = self.loc(target)?;
                if !l.mutable { return err("E104", s.pos, match root_name(target) { Some(n) => format!("`{}` cannot change; declare it with `var`, or take it as `inout`", n.s), None => "this cannot change".into() }); }
                if op != "=" {
                    if op == "+=" && matches!(t, T::Str) { o!(self, "call $rt_str_append(l {}, l {})", l.addr, v.r); return Ok(self.unit()); }
                    let old = self.read(&l);
                    v = self.arith(&op[..op.len() - 1], old, v, s.pos)?;
                }
                self.write(&l, v, value)?;
            }
            StmtKind::Return(e) => {
                let t = self.fx().ret.clone();
                if let Some(c) = self.fx().closed { return err("E112", s.pos, format!("{c} cannot return")); }
                let v = match e { Some(e) => self.expr_ty(e, &t)?, None => self.unit() };
                self.ret(v, e.as_ref().map_or(s.pos, |e| e.pos))?;
                return Ok(self.never());
            }
            StmtKind::Break | StmtKind::Continue => {
                let brk = matches!(s.kind, StmtKind::Break);
                let Some(l) = self.fx().loops.last_mut() else { return err("E112", s.pos, "this is not inside a loop") };
                l.broke |= brk;
                let (to, c) = (if brk { l.brk.clone() } else { l.cont.clone() }, l.cleanups);
                if brk { let m = self.fx().moved.clone(); self.fx().loops.last_mut().unwrap().after.extend(m); } else { self.next_round()?; }
                self.cleanup(c, 0);
                self.jmp(&to);
                self.die();
                return Ok(self.never());
            }
            StmtKind::While(c, b) => {
                let (top, body, end) = (self.label(), self.label(), self.label());
                self.jmp(&top);
                self.place_label(&top);
                let (before, locals) = (self.fx().moved.clone(), self.fx().locals.len());
                let cv = self.expr_ty(c, &T::Bool)?;
                self.close(from, cv.clone());
                self.jnz(&cv.r, &body, &end);
                self.place_label(&body);
                let broke = self.loop_body(&end, &top, before, locals, |g| g.block(b, &W::Drop))?;
                self.jmp(&top);
                self.place_label(&end);
                self.fx().dead = matches!(c.kind, ExprKind::Bool(true)) && !broke;
                if self.fx().dead { return Ok(self.never()); }
            }
            StmtKind::For(n, e, b) => self.for_loop(n, e, b)?,
            StmtKind::Arena(n, b) => {
                let slot = self.slot(8);
                let a = self.op('l', "call $rt_arena_new()".into());
                o!(self, "storel {a}, {slot}");
                self.hold(Held::Arena(slot.clone()));
                self.fx().depth += 1;
                let (k, depth) = (self.fx().locals.len(), self.fx().depth);
                self.bind(n, T::Arena, slot, false, Root::No, depth + 1);
                let v = self.scope_end(from, b, w, s.pos)?;
                self.fx().locals.truncate(k);
                return Ok(v);
            }
            StmtKind::With(n, c, fs) => self.handler(n, c, fs)?,
            StmtKind::WithValue(n, c, e) => {
                let t = self.ty(&Ty::Cap(Box::new(c.clone())), n.pos)?;
                let v = if self.default_scope(e)? { let v = self.new_scope(); self.conv(v, &t, e.pos)? } else { let v = self.expr_ty(e, &t)?; self.close(from, v) };
                self.bind_value(n, v);
                if n.s != "_" { self.fx().locals.last_mut().unwrap().gives = true; }
            }
            StmtKind::MacroCall(_) => unreachable!("expanded by the parser"),
        }
        Ok(self.unit())
    }
    /// Runs the body of an arena, then its cleanup.
    fn scope_end(&mut self, from: usize, b: &[Stmt], w: &W, pos: Pos) -> Res<V> {
        let v = self.block(b, w)?;
        let depth = self.fx().depth;
        if v.reg > depth && !matches!(v.t, T::Never) { return err("E103", b.last().map_or(pos, |s| s.pos), "this value lives in the arena that ends here"); }
        let v = self.close(from, v);
        self.fx().depth -= 1;
        Ok(v)
    }
    fn loop_body(&mut self, brk: &str, cont: &str, before: Moved, locals: usize, f: impl FnOnce(&mut Gen) -> Res<V>) -> Res<bool> {
        let (cleanups, after) = (self.fx().cleanups.len(), self.fx().moved.clone());
        self.fx().loops.push(Loop { brk: brk.into(), cont: cont.into(), cleanups, broke: false, before, after, locals });
        f(self)?;
        if !self.fx().dead { self.next_round()?; }
        self.fx().dead = false;
        let l = self.fx().loops.pop().unwrap();
        self.fx().moved = l.after;
        Ok(l.broke)
    }
    /// Checks that the next round of the innermost loop finds every variable that this one found.
    fn next_round(&mut self) -> Res<()> {
        let f = self.fx();
        let l = f.loops.last().unwrap();
        for x in &f.locals[..l.locals] {
            if let (Some(p), None) = (f.moved.get(&x.id), l.before.get(&x.id)) { return err("E107", *p, format!("`{}` is passed to a `sink` parameter in a loop, so the next round would find no value in it", x.name)); }
        }
        Ok(())
    }
    fn for_loop(&mut self, n: &Name, e: &Expr, b: &[Stmt]) -> Res<()> {
        let (top, body, next, end) = (self.label(), self.label(), self.label(), self.label());
        let k = self.slot(8);
        let mark = self.fx().locals.len();
        if let ExprKind::Bin(o, lo, hi) = &e.kind { if o.starts_with("..") {
            let (lo, hi) = if is_lit(lo) && !is_lit(hi) { let h = self.expr(hi, &W::Any)?; (self.expr_ty(lo, &h.t.clone())?, h) }
                else { let l = self.expr(lo, &W::Any)?; let t = l.t.clone(); (l, self.expr_ty(hi, &t)?) };
            let T::Int(_, signed) = lo.t else { return err("E100", e.pos, "a range needs integers") };
            let c = if signed { 's' } else { 'u' };
            // Test before the first round and step only when another round follows, so the last value cannot overflow.
            let cmp = if o == ".." { "lt" } else { "le" };
            o!(self, "storel {}, {k}", lo.r);
            let x = self.op('w', format!("c{c}{cmp}l {}, {}", lo.r, hi.r));
            self.jnz(&x, &body, &end);
            self.place_label(&body);
            let i = self.op('l', format!("loadl {k}"));
            let v = self.val(lo.t.clone(), i, 0);
            self.bind_value(n, v);
            let before = self.fx().moved.clone();
            self.loop_body(&end, &next, before, mark, |g| g.block(b, &W::Drop))?;
            self.jmp(&next);
            self.place_label(&next);
            let i = self.op('l', format!("loadl {k}"));
            let last = if o == ".." { self.op('l', format!("sub {}, 1", hi.r)) } else { hi.r.clone() };
            let i2 = self.op('l', format!("add {i}, 1"));
            o!(self, "storel {i2}, {k}");
            let x = self.op('w', format!("c{c}ltl {i}, {last}"));
            self.jnz(&x, &body, &end);
            self.place_label(&end);
            self.fx().locals.truncate(mark);
            return Ok(());
        } }
        let mut l = self.loc(e)?;
        if l.share == Share::Var {
            // Loop over a copy when something may change the list meanwhile.
            let v = self.read(&l);
            let v = self.settle(v, e, |w| w.block(b));
            l = Loc { addr: v.r, share: v.shared, life: v.life, whole: v.whole, lent: Lent::No, ..l };
        }
        if map_types(&l.t).is_some() { let (addr, t) = (l.addr.clone(), self.field(&l.t, "entries").unwrap().1); l = l.part(t, addr, None); }
        self.fx().pins.push(l.life);
        let head = self.slot(24);
        match &l.t { T::List(_) | T::Soa(_) | T::Array(..) => {} T::Str => return err("E100", e.pos, "loop over `s.lines()`, or over `0..s.len()` for bytes"), t => return err("E100", e.pos, format!("cannot loop over `{t}`")) }
        if let T::Array(_, n) = &l.t { self.list_head(&head, &l.addr, &n.to_string()); } else { self.store(&l.t, &l.addr, &head); }
        let et = match &l.t { T::List(t) | T::Soa(t) | T::Array(t, _) => (**t).clone(), _ => unreachable!() };
        o!(self, "storel 0, {k}");
        self.jmp(&top);
        self.place_label(&top);
        let i = self.op('l', format!("loadl {k}"));
        let lenp = self.add(&head, 8);
        let len = self.op('l', format!("loadl {lenp}"));
        let c = self.op('w', format!("cultl {i}, {len}"));
        self.jnz(&c, &body, &end);
        self.place_label(&body);
        let el = if matches!(l.t, T::Soa(_)) { l.part(et, String::new(), Some((head.clone(), i))) } else {
            let p = self.op('l', format!("loadl {head}"));
            let off = self.op('l', format!("mul {i}, {}", self.size(&et)));
            let addr = self.op('l', format!("add {p}, {off}"));
            l.part(et, addr, None)
        };
        let v = self.read(&el);
        self.bind_value(n, v);
        let before = self.fx().moved.clone();
        self.loop_body(&end, &next, before, mark, |g| g.block(b, &W::Drop))?;
        self.fx().pins.pop();
        self.jmp(&next);
        self.place_label(&next);
        let i = self.op('l', format!("loadl {k}"));
        let i = self.op('l', format!("add {i}, 1"));
        o!(self, "storel {i}, {k}");
        self.jmp(&top);
        self.place_label(&end);
        self.fx().locals.truncate(mark);
        Ok(())
    }
    /// The type of an assignment target, without running it.
    fn type_of_place(&mut self, e: &Expr) -> Res<T> {
        match &e.kind {
            ExprKind::Id(n) => match self.local(n)? { Some(l) => Ok(l.t), None => err("E101", e.pos, format!("no variable named `{}`", n.s)) },
            ExprKind::Field(b, n) => {
                let t = self.type_of_place(b)?;
                match self.field(&t, n).or_else(|| member(&t, n)) { Some((_, t)) => Ok(t), None => err("E101", e.pos, format!("`{t}` has no field `{n}`")) }
            }
            ExprKind::Index(b, _) => match self.type_of_place(b)? { T::List(t) | T::Soa(t) | T::Array(t, _) | T::Simd(t, false) => Ok((*t).clone()), t if map_types(&t).is_some() => Ok(map_types(&t).unwrap().1.clone()), t => err("E100", e.pos, format!("cannot assign to an element of `{t}`")) },
            _ => err("G013", e.pos, "this cannot be assigned to"),
        }
    }

    // -------------------------------------------------------- expressions

    fn expr(&mut self, e: &Expr, w: &W) -> Res<V> { let v = self.value(e, w)?; if self.fx().dead { return Ok(self.never()); } Ok(v) }

    fn value(&mut self, e: &Expr, w: &W) -> Res<V> {
        let want = if let W::Ty(t) = w { Some(t.clone()) } else { None };
        match &e.kind {
            ExprKind::Unit => Ok(self.unit()),
            ExprKind::Bool(b) => Ok(self.val(T::Bool, if *b { "1" } else { "0" }, 0)),
            ExprKind::Num(n) => self.number(n, &want, e.pos),
            ExprKind::Char(c) => { let c = unescape(c).chars().next().unwrap() as u32; Ok(self.val(T::Char, c.to_string(), 0)) }
            ExprKind::Str(s) => { let r = self.str_const(&unescape(s)); Ok(self.val(T::Str, r, 0)) }
            ExprKind::Id(n) => self.name(n),
            ExprKind::Field(b, n) => {
                if let Some(m) = self.is_module(b)? {
                    if let Some(Decl::Const(c)) = self.mods[m].decls.get(n).cloned() { return self.const_value(m, &c); }
                    if let Some(Decl::Fun(f)) = self.mods[m].decls.get(n).filter(|_| m != 0 || !n.starts_with("native_")).cloned() { return self.fun_value(m, f, n, e.pos); }
                    return err("E101", e.pos, format!("no value named `{n}` in that module"));
                }
                let l = self.loc(e)?;
                Ok(self.read(&l))
            }
            ExprKind::Index(b, i) => {
                if let ExprKind::Bin(o, lo, hi) = &i.kind { if o.starts_with("..") { return self.slice(b, lo, hi, o == "..=", e.pos); } }
                let l = self.loc(e)?;
                Ok(self.read(&l))
            }
            ExprKind::List(xs) => {
                let lists: Vec<T> = want.as_ref().map_or(vec![], |t| t.members().iter().filter_map(|m| if let T::List(t) = m { Some((**t).clone()) } else { None }).collect());
                // In a union with several lists, the first element decides.
                let mut et = if lists.len() > 1 && !xs.is_empty() { None } else { lists.first().cloned() };
                if lists.is_empty() { if let Some(t) = want.iter().flat_map(|t| t.members()).find(|m| matches!(m, T::Array(..))) { return self.array(&t, xs, e.pos); } }
                self.parts(xs.iter())?;
                let mut vs = vec![];
                for x in xs {
                    let v = match &et { Some(t) => self.expr_ty(x, &t.clone())?, None => {
                        let v = self.expr(x, &W::Any)?;
                        let t = lists.iter().find(|t| t.same(&v.t)).or(lists.iter().find(|t| t.members().iter().any(|m| m.same(&v.t)))).or(lists.first()).cloned();
                        match t { Some(t) => { et = Some(t.clone()); self.conv(v, &t, x.pos)? } None => { et = Some(v.t.clone()); v } }
                    } };
                    vs.push(self.own_of(v, x));
                }
                let Some(et) = et else { return err("E113", e.pos, "the element type of `[]` is not clear here; give the variable a type") };
                self.check_type(&T::List(Rc::new(et.clone())), e.pos)?;
                let (n, sz) = (xs.len(), self.size(&et));
                let l = self.slot(24);
                o!(self, "call $rt_list_new(l {l}, l {n}, l {sz})");
                let p = self.op('l', format!("loadl {l}"));
                let mut reg = 0;
                for (i, v) in vs.iter().enumerate() { self.take(v); let a = self.add(&p, i * sz); self.store(&et, &v.r, &a); reg = reg.max(v.reg); }
                self.fx().multi.pop();
                let v = self.val(T::List(Rc::new(et)), l, reg);
                Ok(self.temp(v))
            }
            ExprKind::Un(o, a) => match *o {
                "not" => { let v = self.expr_ty(a, &T::Bool)?; let r = self.op('l', format!("xor {}, 1", v.r)); Ok(self.val(T::Bool, r, 0)) }
                "neg" => {
                    if let ExprKind::Num(n) = &a.kind { return self.number(&format!("-{n}"), &want, e.pos); }
                    let v = self.expr(a, w)?;
                    if !v.t.int() && !v.t.float() { return err("E100", e.pos, format!("`-` needs a number, not `{}`", v.t)); }
                    let r = self.op(v.t.class(), format!("neg {}", v.r));
                    let r = self.wrap(&v.t, r);
                    Ok(self.val(v.t, r, 0))
                }
                "~" => {
                    let v = self.expr(a, w)?;
                    if !v.t.int() { return err("E100", e.pos, format!("`~` needs an integer, not `{}`", v.t)); }
                    let r = self.op('l', format!("xor {}, -1", v.r));
                    let r = self.wrap(&v.t, r);
                    Ok(self.val(v.t, r, 0))
                }
                "&" => match &a.kind {
                    ExprKind::Call(f, args) => self.call(f, args, true, &want, a.pos),
                    // `&r.next()?` is `(&r.next())?`.
                    ExprKind::Try(x) => {
                        let inner = Expr { kind: ExprKind::Un("&", x.clone()), ..e.clone() };
                        self.expr(&Expr { kind: ExprKind::Try(Box::new(inner)), ..(**a).clone() }, w)
                    }
                    _ => err("E104", e.pos, "`&` marks an argument or a receiver that a call changes"),
                },
                _ => unreachable!(),
            },
            ExprKind::Bin(o, a, b) => {
                self.parts([&**a, &**b])?;
                let v = self.binary(o, a, b, &want, e.pos);
                self.fx().multi.pop();
                v
            }
            ExprKind::Call(f, args) => self.call(f, args, false, &want, e.pos),
            ExprKind::Inst(..) => err("E100", e.pos, "type arguments need a call after them"),
            ExprKind::Try(a) => self.try_(a, e.pos),
            ExprKind::If(c, b, els) => {
                let from = self.fx().cleanups.len();
                let c = self.expr_ty(c, &T::Bool)?;
                let c = self.close(from, c);
                if els.is_none() { if let W::Ty(t) = w { if !t.members().iter().any(|m| matches!(m, T::Unit)) { return err("E100", e.pos, format!("this `if` needs an `else` to give a `{t}`")); } } }
                let w = if els.is_none() { &W::Drop } else { w };
                let (yes, no, end) = (self.label(), self.label(), self.label());
                self.jnz(&c.r, &yes, &no);
                self.place_label(&yes);
                self.branches(vec![(Some(no), Box::new(|g: &mut Gen| g.block(b, w))), (None, Box::new(|g: &mut Gen| match els.as_deref() {
                    None => Ok(g.unit()), Some(Else::Block(b)) => g.block(b, w), Some(Else::If(e)) => g.expr(e, w),
                }))], &end, w, e.pos)
            }
            ExprKind::Match(s, arms) => self.match_(s, arms, w, e.pos),
            ExprKind::Lambda(f) => self.lambda(f),
            ExprKind::Do(b) => self.block(b, w),
            ExprKind::Quote(n, holes) => self.quote(n, holes),
            ExprKind::Comptime(id, a) => self.comptime(*id, a, w, e.pos),
        }
    }

    /// Runs alternatives that end at the same point, and merges their values. Each entry holds the label to
    /// place after it.
    #[allow(clippy::type_complexity)]
    fn branches<'b>(&mut self, bs: Vec<(Option<String>, Box<dyn FnOnce(&mut Gen) -> Res<V> + 'b>)>, end: &str, w: &W, pos: Pos) -> Res<V> {
        let pre = std::mem::take(&mut self.fx().body);
        let mut done = vec![];
        let (cleanups, moved) = (self.fx().cleanups.clone(), self.fx().moved.clone());
        let mut moved_after = moved.clone();
        for (after, f) in bs {
            self.fx().dead = false;
            let v = f(self)?;
            let dead = self.fx().dead || matches!(v.t, T::Never);
            let v = if matches!(w, W::Drop) && !dead { self.unit() } else { v };
            let v = self.close(cleanups.len(), v);
            if !dead { let m = self.fx().moved.clone(); moved_after.extend(m); }
            self.fx().cleanups = cleanups.clone();
            self.fx().moved = moved.clone();
            done.push((std::mem::take(&mut self.fx().body), v, dead, after));
        }
        self.fx().moved = moved_after;
        let t = match w {
            W::Ty(t) => t.clone(),
            W::Drop => T::Unit,
            W::Any => T::union(done.iter().filter(|d| !d.2).map(|d| d.1.t.clone())),
        };
        let all_dead = done.iter().all(|d| d.2);
        let slot = if matches!(t, T::Unit | T::Never) { "0".into() } else { let n = self.size(&t); self.slot(n) };
        self.fx().body = pre;
        let mut reg = 0;
        // The result is a borrow only if no branch has a value of its own.
        let live = || done.iter().filter(|d| !d.2).map(|d| &d.1);
        let fresh = live().any(|v| v.shared == Share::No && v.life > 0);
        let (shared, life) = (live().fold(Share::No, |a, v| a.max(v.shared)), live().map(|v| v.life).max().unwrap_or(0));
        for (body, v, dead, after) in done {
            self.fx().body.push_str(&body);
            if !dead && !matches!(t, T::Unit | T::Never) {
                let v = self.conv(v, &t, pos)?;
                let v = if fresh && v.shared != Share::No { self.copy(v) } else { v };
                reg = reg.max(v.reg);
                self.store(&t, &v.r, &slot);
            }
            self.jmp(end);
            if let Some(l) = after { self.place_label(&l); }
        }
        self.place_label(end);
        self.fx().dead = all_dead;
        if all_dead { return Ok(self.never()); }
        let r = if matches!(t, T::Unit) { "0".into() } else { self.load(&t, &slot) };
        if fresh { let v = self.val(t, r, reg); Ok(self.temp(v)) } else { Ok(self.lent(t, r, reg, shared, life, false)) }
    }

    fn number(&mut self, n: &str, want: &Option<T>, pos: Pos) -> Res<V> {
        let text = n.replace('_', "");
        let (neg, digits) = match text.strip_prefix('-') { Some(d) => (true, d), None => (false, &text[..]) };
        let float = !digits.starts_with("0x") && digits.contains(['.', 'e', 'E']);
        let ms = want.as_ref().map_or(vec![], |t| t.members());
        let t = ms.iter().find(|t| if float { t.float() } else { t.int() }).or(ms.iter().find(|t| t.float())).cloned().unwrap_or(if float { T::F64 } else { INT });
        if t.float() {
            let v: f64 = match digits.parse() { Ok(v) if f64::is_finite(v) => v, _ => return err("E115", pos, "this number does not fit") };
            let v = if neg { -v } else { v };
            let r = if matches!(t, T::F32) { (v as f32).to_bits() as u64 } else { v.to_bits() };
            // A constant cannot always be an operand, so give it a register.
            let r = self.op(t.class(), format!("copy {r}"));
            return Ok(self.val(t, r, 0));
        }
        let radix = match digits.get(..2) { Some("0x") => 16, Some("0o") => 8, Some("0b") => 2, _ => 10 };
        let v = i128::from_str_radix(if radix == 10 { digits } else { &digits[2..] }, radix).unwrap_or(i128::MAX / 2);
        let v = if neg { -v } else { v };
        let T::Int(b, signed) = t else { unreachable!() };
        let (lo, hi) = if signed { (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1) } else { (0, (1i128 << b) - 1) };
        if v < lo || v > hi { return err("E115", pos, format!("{text} does not fit in `{t}`")); }
        Ok(self.val(t, (v as i64).to_string(), 0))
    }
    /// Brings a 64-bit result back into range for a smaller integer.
    fn wrap(&mut self, t: &T, r: String) -> String {
        match t { T::Int(64, _) => r, T::Int(b, s) => { let op = format!("ext{}{}", if *s { 's' } else { 'u' }, match b { 8 => 'b', 16 => 'h', _ => 'w' }); self.op('l', format!("{op} {r}")) } _ => r }
    }

    fn name(&mut self, n: &Name) -> Res<V> {
        if let Some(l) = self.local(n)? {
            if matches!(l.t, T::Arena) { return err("E105", n.pos, format!("the arena `{}` only works as `in: {}`", n.s, n.s)); }
            let e = Expr { pos: n.pos, kind: ExprKind::Id(n.clone()) };
            let l = self.loc(&e)?;
            return Ok(self.read(&l));
        }
        if n.s == "None" { return Ok(self.val(prim("None").unwrap(), "0", 0)); }
        let m = self.env().module;
        match self.lookup_decl(m, &n.s, n.mark) {
            Some((m, _, Decl::Const(c))) => self.const_value(m, &c),
            Some((m, _, Decl::Fun(f))) => self.fun_value(m, f, &n.s, n.pos),
            Some((_, _, Decl::C(_))) => err("E132", n.pos, format!("the C function `{}` can only be called, not used as a value", n.s)),
            Some(_) => err("E101", n.pos, format!("`{}` is a type, not a value", n.s)),
            None => err("E101", n.pos, format!("no variable or function named `{}`", n.s)),
        }
    }
    /// The function `f` of module `m` as a value.
    fn fun_value(&mut self, m: usize, f: Rc<Fun>, name: &str, pos: Pos) -> Res<V> {
        if !f.generics.is_empty() { return err("E113", pos, format!("`{name}` is generic, so it cannot be used as a value")); }
        let env = Env { module: m, ..Default::default() };
        let ps = f.params.iter().map(|p| Ok((p.mode.unwrap_or(Mode::Let), self.ty_in(p.ty.as_ref().unwrap(), &env, p.name.pos)?))).collect::<Res<_>>()?;
        let r = self.ty_in(&f.ret, &env, f.name.pos)?;
        let sym = self.by_address(FnRef { module: m, own: None, own_vars: vec![], fun: f });
        self.valued.entry(sym.clone()).or_insert(pos);
        let s = self.slot(16);
        o!(self, "storel {sym}, {s}");
        let e = self.add(&s, 8);
        o!(self, "storel 0, {e}");
        self.code.insert(s.clone(), sym);
        Ok(self.val(T::Fn(ps, Rc::new(r)), s, 0))
    }
    fn constant(&mut self, m: usize, c: &Rc<(Option<Ty>, Expr)>, want: Option<&T>) -> Res<V> {
        // Constants are evaluated where they are used, seeing only their own module.
        let env = std::mem::replace(&mut self.fx().env, Env { module: m, ..Default::default() });
        let (locals, outer) = (std::mem::take(&mut self.fx().locals), std::mem::replace(&mut self.fx().outer, Outer::None));
        let (blocks, uses) = (std::mem::take(&mut self.fx().blocks), std::mem::take(&mut self.fx().uses));
        let caps = std::mem::take(&mut self.fx().captures);
        if self.fs.len() > 100 { return err("E116", c.1.pos, "this constant depends on itself"); }
        let r = match &c.0 { None if want.is_some() => self.const_guard(c, |g| g.expr_ty(&c.1, want.unwrap())), Some(t) => { let t = self.ty(t, c.1.pos)?; self.const_guard(c, |g| g.expr_ty(&c.1, &t)) } None => self.const_guard(c, |g| g.expr(&c.1, &W::Any)) };
        let f = self.fx();
        f.env = env; f.blocks = blocks; f.uses = uses; f.locals = locals; f.outer = outer; f.captures = caps;
        r
    }
    fn const_value(&mut self, m: usize, c: &Rc<(Option<Ty>, Expr)>) -> Res<V> {
        let v = self.constant(m, c, None)?;
        if holds_chan(self, &v.t) { return err("E116", c.1.pos, "a constant is computed again at every use, so it cannot hold a channel"); }
        Ok(v)
    }
    fn const_guard(&mut self, c: &Rc<(Option<Ty>, Expr)>, f: impl FnOnce(&mut Gen) -> Res<V>) -> Res<V> {
        let k = format!("const {:p}", Rc::as_ptr(c));
        if !self.checked.insert(k.clone()) { return err("E116", c.1.pos, "this constant depends on itself"); }
        let r = f(self);
        self.checked.remove(&k);
        r
    }

    // -------------------------------------------------------- compile time

    /// Builds a syntax tree at run time from a template in the program's data.
    fn quote(&mut self, n: &Node, holes: &[(bool, Expr)]) -> Res<V> {
        let slot = self.slot(8 * holes.len());
        let vs = holes.iter().map(|(many, e)| Ok((*many, e.pos, self.expr(e, &W::Any)?))).collect::<Res<Vec<_>>>()?;
        for (i, (many, pos, v)) in vs.into_iter().enumerate() {
            let r = match (&v.t, many) {
                (T::Ast, false) => v.r,
                (T::List(t), true) if matches!(**t, T::Ast) => v.r,
                (T::Int(..), false) => self.op('l', format!("call $rt_ast_int(l {})", v.r)),
                (T::Bool, false) => self.op('l', format!("call $rt_ast_bool(l {})", v.r)),
                (T::Str, false) => self.op('l', format!("call $rt_ast_str(l {})", v.r)),
                (t, false) => return err("E100", pos, format!("`$` inserts an `Ast`, `Int`, `Bool` or `Str`, not `{t}`")),
                (t, true) => return err("E100", pos, format!("`$..` inserts a `[Ast]`, not `{t}`")),
            };
            let a = self.add(&slot, 8 * i);
            o!(self, "storel {r}, {a}");
        }
        let mut bytes = vec![];
        encode(n, Some(&mut 0), &mut bytes);
        let d = self.text(&bytes);
        let r = self.op('l', format!("call $rt_quote(l {d}, l {slot})"));
        Ok(self.val(T::Ast, r, 0))
    }
    fn ast_static(&mut self, m: &str, args: &[Arg], pos: Pos) -> Res<V> {
        let argc = |k: usize| if args.len() == k { Ok(()) } else { err("E118", pos, format!("`Ast.{m}` takes {k} argument(s)")) };
        let kind = match m { "block" => 10, "group" => 11, "parens" => 6, "brackets" => 7, "braces" => 8, _ => 0 };
        if kind > 0 {
            argc(1)?;
            let v = self.expr_ty(&args[0].value, &T::List(Rc::new(T::Ast)))?;
            let r = self.op('l', format!("call $rt_ast_list(l {kind}, l {})", v.r));
            return Ok(self.val(T::Ast, r, 0));
        }
        match m {
            "ident" => {
                let at_call = match args { [_] => 0, [_, Arg { label: Some(l), value: Expr { kind: ExprKind::Id(n), .. } }] if l == "ctx" && n.s == "call_site" => 1, _ => return err("E118", pos, "write `Ast.ident(name)` or `Ast.ident(name, ctx: call_site)`") };
                let v = self.expr_ty(&args[0].value, &T::Str)?;
                let at = self.at(pos);
                let r = self.op('l', format!("call $rt_ast_ident(l {at}, l {}, l {at_call})", v.r));
                Ok(self.val(T::Ast, r, 0))
            }
            "error" => {
                argc(2)?;
                let (a, b) = (self.expr_ty(&args[0].value, &T::Ast)?, self.expr_ty(&args[1].value, &T::Str)?);
                o!(self, "call $rt_ast_error(l {}, l {})", a.r, b.r);
                o!(self, "hlt");
                self.die();
                Ok(self.never())
            }
            _ => err("E101", pos, format!("`Ast` has no function `{m}`")),
        }
    }
    fn ast_method(&mut self, a: &str, m: &str, args: &[Arg], pos: Pos) -> Res<V> {
        let n = (m == "at") as usize;
        if args.len() != n { return err("E118", pos, format!("`{m}` takes {n} argument(s)")); }
        let at = self.at(pos);
        Ok(match m {
            "len" => { let r = self.op('l', format!("call $rt_ast_len(l {a})")); self.val(INT, r, 0) }
            "at" => { let i = self.expr_ty(&args[0].value, &INT)?; let r = self.op('l', format!("call $rt_ast_at(l {at}, l {a}, l {})", i.r)); self.val(T::Ast, r, 0) }
            "block" => { let r = self.op('l', format!("call $rt_ast_block(l {at}, l {a})")); self.val(T::Ast, r, 0) }
            "groups" => { let s = self.slot(24); o!(self, "call $rt_ast_groups(l {s}, l {at}, l {a})"); self.lent(T::List(Rc::new(T::Ast)), s, 0, Share::Fixed, 0, false) }
            "kind" => { let s = self.slot(24); o!(self, "call $rt_ast_kind(l {s}, l {a})"); self.val(T::Str, s, 0) }
            "text" => { let s = self.slot(24); o!(self, "call $rt_ast_text(l {s}, l {at}, l {a})"); let v = self.val(T::Str, s, 0); self.temp(v) }
            _ => return err("E101", pos, format!("`Ast` has no function `{m}`")),
        })
    }

    fn comptime(&mut self, id: u32, e: &Expr, w: &W, pos: Pos) -> Res<V> {
        let env = self.env();
        let mut k: Vec<String> = env.tvars.iter().map(|(k, v)| format!("{k}={}", v.key())).collect();
        k.sort();
        let key = format!("{id} {}", k.join(","));
        if let Some((t, bytes)) = self.results.as_ref().and_then(|rs| rs.get(&key)).cloned() { return Ok(self.materialize(&t, &bytes, &key)); }
        // The code sees constants, functions and type parameters, but not the variables around it.
        let sym = format!("$comptime{}", self.id());
        let mut fx = self.new_fx(T::Unit, env.clone(), Outer::None);
        fx.closed = Some("`comptime`");
        self.fs.push(fx);
        let w = if matches!(w, W::Drop) { W::Any } else { w.clone() };
        let v = self.expr(e, &w)?;
        let v = if matches!(v.t, T::Never) { self.unit() } else { self.as_want(v, &w, pos)? };
        if !self.can_dump(&v.t) { return err("E131", pos, format!("a `{}` cannot be the result of `comptime`", v.t)); }
        if !self.fx().dead {
            let v = self.own(v.clone());
            self.cleanup(0, v.life);
            if self.size(&v.t) > 0 { self.store(&v.t, &v.r, "%out"); }
            o!(self, "ret");
        }
        self.finish(&sym, "l %out", &T::Unit);
        let n = self.size(&v.t).max(8);
        if !self.sites.iter().any(|s| s.key == key) {
            let fx = self.new_fx(T::Unit, env, Outer::None);
            self.fs.push(fx);
            let s = self.slot(n);
            o!(self, "call {sym}(l {s})");
            o!(self, "call $rt_ct_begin()");
            self.dump_part(&v.t, &s);
            o!(self, "call $rt_ct_end()");
            o!(self, "ret");
            self.finish(&format!("{sym}s"), "", &T::Unit);
            self.sites.push(Site { key, ty: v.t.clone(), pos, sym: format!("{sym}s") });
        }
        // Other `comptime` code may run through here, so this also computes the value.
        let s = self.slot(n);
        o!(self, "call {sym}(l {s})");
        let r = self.load(&v.t, &s);
        let v = self.val(v.t, r, 0);
        Ok(self.temp(v))
    }
    /// `[a, b]` where an array is expected.
    fn array(&mut self, t: &T, xs: &[Expr], pos: Pos) -> Res<V> {
        let T::Array(e, n) = t else { unreachable!() };
        if xs.len() != *n { return err("E100", pos, format!("`{t}` needs {n} value(s), found {}; `{t}.new(x)` repeats one", xs.len())); }
        self.parts(xs.iter())?;
        let mut vs = vec![];
        for x in xs { let v = self.expr_ty(x, e)?; vs.push(self.own_of(v, x)); }
        let (s, sz) = (self.slot(self.size(t)), self.size(e));
        let mut reg = 0;
        for (i, v) in vs.iter().enumerate() { self.take(v); let a = self.add(&s, i * sz); self.store(e, &v.r, &a); reg = reg.max(v.reg); }
        self.fx().multi.pop();
        let v = self.val(t.clone(), s, reg);
        Ok(self.temp(v))
    }
    /// The head of a list that shows the values of an array.
    fn view(&mut self, addr: &str, n: usize) -> String { let s = self.slot(24); self.list_head(&s, addr, &n.to_string()); s }
    fn can_dump(&self, t: &T) -> bool {
        self.all_parts(t, &mut vec![], &|t| !matches!(t, T::Soa(_) | T::Fn(..) | T::Cap(..) | T::Caps(..) | T::Chan(_) | T::Arena | T::Ast | T::Ptr))
    }
    fn dump_part(&mut self, t: &T, a: &str) {
        if t.agg() && !matches!(t, T::Simd(..)) { let h = self.helper("dump", t); o!(self, "call {h}(l {a})"); }
        else { let n = self.size(t); if n > 0 { o!(self, "call $rt_dump(l {a}, l {n})"); } }
    }
    /// Turns the bytes that a `dump` helper wrote into static data.
    fn materialize(&mut self, t: &T, bytes: &[u8], key: &str) -> V {
        let d = match self.made.get(key) { Some(d) => d.clone(), None => {
            let mut cells = vec![];
            self.cells(t, &mut &bytes[..], &mut cells);
            let d = format!("$d{}", self.id());
            writeln!(self.out, "data {d} = align 8 {{ {}b 0 }}", cells.concat()).unwrap();
            self.made.insert(key.into(), d.clone());
            d
        } };
        let r = self.load(t, &d);
        self.lent(t.clone(), r, 0, Share::Fixed, 0, false)
    }
    /// Appends the memory image of one value: exactly `size(t)` bytes.
    fn cells(&mut self, t: &T, b: &mut &[u8], out: &mut Vec<String>) {
        fn take<'a>(b: &mut &'a [u8], n: usize) -> &'a [u8] { let (x, y) = b.split_at(n); *b = y; x }
        fn int(b: &mut &[u8]) -> usize { u64::from_le_bytes(take(b, 8).try_into().unwrap()) as usize }
        if let T::Array(e, n) = t { for _ in 0..*n { self.cells(e, b, out); } return; }
        let raw = |x: &[u8]| if x.is_empty() { String::new() } else { format!("b {}, ", crate::ir::quote(x)) };
        match t {
            T::Str => { let n = int(b); let d = self.text(take(b, n)); out.push(format!("l {d}, l {n}, l 0, ")); }
            T::Struct(..) => {
                let mut at = 0;
                for (_, f, off) in self.offsets(t) { if off > at { out.push(format!("z {}, ", off - at)); } self.cells(&f, b, out); at = off + self.size(&f); }
                if self.size(t) > at { out.push(format!("z {}, ", self.size(t) - at)); }
            }
            T::Union(ts) => {
                let m = ts[int(b)].clone();
                let tag = self.tag(&m);
                out.push(format!("l {tag}, "));
                self.cells(&m, b, out);
                let pad = self.size(t) - 8 - self.size(&m);
                if pad > 0 { out.push(format!("z {pad}, ")); }
            }
            T::List(e) => {
                let n = int(b);
                let mut xs = vec![];
                for _ in 0..n { self.cells(e, b, &mut xs); }
                let d = format!("$d{}", self.id());
                writeln!(self.out, "data {d} = align 8 {{ {}b 0 }}", xs.concat()).unwrap();
                out.push(format!("l {d}, l {n}, l 0, "));
            }
            _ => { let n = self.size(t); out.push(raw(take(b, n))); }
        }
    }
    fn fields_of(&mut self, t: &T, pos: Pos) -> Res<V> {
        if !matches!(t, T::Struct(..)) { return err("E100", pos, format!("`fields_of` needs a struct, not `{t}`")); }
        let fs = self.offsets(t);
        let mut b = (fs.len() as u64).to_le_bytes().to_vec();
        for (n, f, off) in fs {
            for s in [n, f.to_string()] { b.extend((s.len() as u64).to_le_bytes()); b.extend(s.as_bytes()); }
            for k in [off, self.size(&f)] { b.extend((k as u64).to_le_bytes()); }
        }
        let info = T::List(Rc::new(T::Struct("::TypeInfo".into(), vec![])));
        self.check_type(&info, pos)?;
        Ok(self.materialize(&info, &b, &format!("fields {}", t.key())))
    }

    /// The head of a list that owns nothing: an empty list, or a view of another list.
    fn list_head(&mut self, l: &str, p: &str, n: &str) {
        for (i, x) in [p, n, "0"].into_iter().enumerate() { let a = self.add(l, 8 * i); o!(self, "storel {x}, {a}"); }
    }
    fn slice(&mut self, b: &Expr, lo: &Expr, hi: &Expr, incl: bool, pos: Pos) -> Res<V> {
        // The bounds come first, because they may run code that moves the list.
        let (lo, mut hi) = (self.expr_ty(lo, &INT)?, self.expr_ty(hi, &INT)?);
        if incl { hi.r = self.op('l', format!("add {}, 1", hi.r)); }
        let l = self.loc(b)?;
        let sz = match &l.t { T::Str => 1, T::List(t) => self.size(t), T::Array(..) => return err("E100", pos, "an array cannot be sliced; slice the copy that `.list()` gives"), t => return err("E100", pos, format!("`{t}` cannot be sliced")) };
        let lenp = self.add(&l.addr, 8);
        let len = self.op('l', format!("loadl {lenp}"));
        let c1 = self.op('w', format!("culel {}, {}", lo.r, hi.r));
        let c2 = self.op('w', format!("culel {}, {len}", hi.r));
        let c = self.op('w', format!("and {c1}, {c2}"));
        let (ok, bad) = (self.label(), self.label());
        self.jnz(&c, &ok, &bad);
        self.place_label(&bad);
        let at = self.at(pos);
        o!(self, "call $rt_bad_slice(l {at}, l {}, l {}, l {len})", lo.r, hi.r);
        o!(self, "hlt");
        self.place_label(&ok);
        let p = self.op('l', format!("loadl {}", l.addr));
        let off = self.op('l', format!("mul {}, {sz}", lo.r));
        let p = self.op('l', format!("add {p}, {off}"));
        let n = self.op('l', format!("sub {}, {}", hi.r, lo.r));
        let s = self.slot(24);
        self.list_head(&s, &p, &n);
        let v = self.lent(l.t.clone(), s, l.reg, l.share.max(Share::Fixed), l.life, false);
        Ok(if l.lent == Lent::Changes { self.own(v) } else { v })
    }

    fn binary(&mut self, o: &str, a: &Expr, b: &Expr, want: &Option<T>, pos: Pos) -> Res<V> {
        if o == "and" || o == "or" {
            let s = self.slot(8);
            let x = self.expr_ty(a, &T::Bool)?;
            let from = self.fx().cleanups.len();
            o!(self, "storel {}, {s}", x.r);
            let (more, end) = (self.label(), self.label());
            if o == "and" { self.jnz(&x.r, &more, &end) } else { self.jnz(&x.r, &end, &more) }
            self.place_label(&more);
            let y = self.expr_ty(b, &T::Bool)?;
            let y = self.close(from, y);
            o!(self, "storel {}, {s}", y.r);
            self.jmp(&end);
            self.place_label(&end);
            self.fx().dead = false;
            let r = self.op('l', format!("loadl {s}"));
            return Ok(self.val(T::Bool, r, 0));
        }
        if o.starts_with("..") { return err("E100", pos, "a range only works in `for` and in an index"); }
        let cmp = matches!(o, "==" | "!=" | "<" | "<=" | ">" | ">=");
        let w = match want { Some(t) if !cmp && (t.int() || t.float()) => W::Ty(t.clone()), _ => W::Any };
        // A bare number takes its type from the other side.
        let (x, y) = if is_lit(a) && !is_lit(b) { let y = self.expr(b, &w)?; let x = self.expr(a, &W::Ty(y.t.clone()))?; (x, y) }
            else { let x = self.expr(a, &w)?; let y = self.expr(b, &W::Ty(x.t.clone()))?; (x, y) };
        if matches!(x.t, T::Never) || matches!(y.t, T::Never) { return Ok(self.never()); }
        if !cmp { return self.arith(o, x, y, pos); }
        let (x, y) = if matches!(x.t, T::Union(_)) { let t = x.t.clone(); (x, self.conv(y, &t, pos)?) } else { let t = y.t.clone(); (self.conv(x, &t, pos)?, y) };
        self.compare(o, &x, &y, pos)
    }
    fn compare(&mut self, o: &str, x: &V, y: &V, pos: Pos) -> Res<V> {
        let (eq, t) = (o == "==" || o == "!=", x.t.clone());
        let name = match o { "==" => "eq", "!=" => "ne", "<" => "lt", "<=" => "le", ">" => "gt", _ => "ge" };
        let r = match &t {
            T::F32 | T::F64 => self.flag(format!("c{name}{} {}, {}", t.class(), x.r, y.r)),
            T::Int(..) | T::Char | T::Bool => {
                let s = if eq { "" } else if matches!(t, T::Int(_, true)) { "s" } else { "u" };
                self.flag(format!("c{s}{name}l {}, {}", x.r, y.r))
            }
            T::Str if !eq => { let c = self.op('l', format!("call $rt_str_cmp(l {}, l {})", x.r, y.r)); self.flag(format!("cs{name}l {c}, 0")) }
            T::Ast if eq => { let r = self.op('l', format!("call $rt_ast_eq(l {}, l {})", x.r, y.r)); if o == "!=" { self.op('l', format!("xor {r}, 1")) } else { r } }
            _ if eq && self.can_compare(&t) => {
                let r = if matches!(t, T::Unit) { "1".into() } else { let h = self.helper("eq", &t); self.op('l', format!("call {h}(l {}, l {})", x.r, y.r)) };
                if o == "!=" { self.op('l', format!("xor {r}, 1")) } else { r }
            }
            _ => return err("E100", pos, format!("`{o}` does not work on `{t}`")),
        };
        Ok(self.val(T::Bool, r, 0))
    }
    /// The value of a vector as a register, and a register as a value.
    fn vec(&mut self, v: &V) -> String { self.op('v', format!("loadv {}", v.r)) }
    fn vec_value(&mut self, t: T, r: &str) -> V { let s = self.slot(16); o!(self, "storev {r}, {s}"); self.val(t, s, 0) }
    /// Compares two vectors lane by lane.
    fn lanes(&mut self, o: &str, x: &V, y: &V) -> String {
        let (k, T::Simd(e, _)) = (x.t.lanes().0, x.t.clone()) else { unreachable!() };
        let (mut a, mut b) = (self.vec(x), self.vec(y));
        if matches!(o, "gt" | "ge") { std::mem::swap(&mut a, &mut b); }
        let lt = if matches!(*e, T::Int(_, false)) { "vcult" } else if e.float() { "vclt" } else { "vcslt" };
        let not = |g: &mut Self, r: String| g.op('v', format!("vnot {r}"));
        match o {
            "eq" => self.op('v', format!("vceq.{k} {a}, {b}")),
            "ne" => { let r = self.op('v', format!("vceq.{k} {a}, {b}")); not(self, r) }
            "lt" | "gt" => self.op('v', format!("{lt}.{k} {a}, {b}")),
            _ if e.float() => self.op('v', format!("vcle.{k} {a}, {b}")),
            _ => { let r = self.op('v', format!("{lt}.{k} {b}, {a}")); not(self, r) }
        }
    }
    /// 1 if every lane of two vectors is equal.
    fn all_equal(&mut self, x: &V, y: &V) -> String {
        let r = self.lanes("ne", x, y);
        let r = self.op('w', format!("vany {r}"));
        self.flag(format!("ceqw {r}, 0"))
    }
    /// `Simd.splat` and `Simd.load`
    fn simd_static(&mut self, t: T, m: &str, args: &[Arg], pos: Pos) -> Res<V> {
        let (T::Simd(e, _), (k, n)) = (t.clone(), t.lanes()) else { unreachable!() };
        match (m, args) {
            ("splat", [x]) => {
                let x = self.expr_ty(&x.value, &e)?;
                let r = self.op('v', format!("splat.{k} {}", x.r));
                Ok(self.vec_value(t, &r))
            }
            ("load", [xs, i]) if i.label.as_ref().is_none_or(|l| l == "at") => {
                let xs = if matches!(xs.value.kind, ExprKind::List(..)) { self.expr_ty(&xs.value, &T::List(e.clone()))? } else { self.expr(&xs.value, &W::Any)? };
                if !match &xs.t { T::Str => matches!(*e, T::Int(8, false)), T::List(x) => x.same(&e), _ => false } { return err("E100", pos, format!("`{t}` loads from `[{e}]`{}, not from `{}`", if matches!(*e, T::Int(8, false)) { " or `Str`" } else { "" }, xs.t)); }
                let i = self.expr_ty(&i.value, &INT)?;
                let p = self.lanes_at(&xs.r, &i.r, self.size(&e), n, pos);
                let r = self.op('v', format!("loadv {p}"));
                Ok(self.vec_value(t, &r))
            }
            _ => err("E101", pos, format!("write `{t}.splat(x)` or `{t}.load(list, at: i)`")),
        }
    }
    /// The address of `n` items of a list from `i` on, after a check that the list has them.
    fn lanes_at(&mut self, list: &str, i: &str, size: usize, n: usize, pos: Pos) -> String {
        let lenp = self.add(list, 8);
        let len = self.op('l', format!("loadl {lenp}"));
        // The length is never negative, so without enough items `room` is below zero, and no position is.
        let room = self.op('l', format!("sub {len}, {n}"));
        let (a, b) = (self.op('w', format!("csgel {i}, 0")), self.op('w', format!("cslel {i}, {room}")));
        let c = self.op('w', format!("and {a}, {b}"));
        let (ok, bad) = (self.label(), self.label());
        self.jnz(&c, &ok, &bad);
        self.place_label(&bad);
        let at = self.at(pos);
        o!(self, "call $rt_bad_lanes(l {at}, l {i}, l {n}, l {len})");
        o!(self, "hlt");
        self.place_label(&ok);
        let p = self.op('l', format!("loadl {list}"));
        let off = self.op('l', format!("mul {i}, {size}"));
        self.op('l', format!("add {p}, {off}"))
    }
    /// A method of a vector or mask. None if there is no such method.
    fn simd_method(&mut self, x: V, m: &str, args: &[Arg], pos: Pos) -> Res<Option<V>> {
        let (t, (k, n)) = (x.t.clone(), x.t.lanes());
        let T::Simd(e, mask) = &t else { unreachable!() };
        let argc = |n: usize| if args.len() != n { err("E118", pos, format!("`{m}` takes {n} argument(s)")) } else { Ok(()) };
        let twin = T::Simd(e.clone(), true);
        Ok(Some(match (m, mask) {
            ("eq" | "ne" | "lt" | "le" | "gt" | "ge", false) => { argc(1)?; let y = self.expr_ty(&args[0].value, &t)?; let r = self.lanes(m, &x, &y); self.vec_value(twin, &r) }
            ("min" | "max", false) => {
                argc(1)?;
                let y = self.expr_ty(&args[0].value, &t)?;
                let c = self.lanes(if m == "min" { "lt" } else { "gt" }, &y, &x);
                let r = self.pick(&c, &y, &x);
                self.vec_value(t.clone(), &r)
            }
            ("store", false) => {
                argc(2)?;
                if args[1].label.as_ref().is_some_and(|l| l != "at") { return err("E118", pos, "write `v.store(&list, at: i)`"); }
                let i = self.expr_ty(&args[1].value, &INT)?;
                let l = self.argument(&args[0].value, Mode::Inout, None)?;
                if !matches!(&l.t, T::List(y) if y.same(e)) { return err("E100", args[0].value.pos, format!("`{t}` stores into `[{e}]`, not into `{}`", l.t)); }
                let p = self.lanes_at(&l.r, &i.r, self.size(e), n, pos);
                let r = self.vec(&x);
                o!(self, "storev {r}, {p}");
                self.unit()
            }
            ("list", false) => { argc(0)?; let v = self.view(&x.r, n); let s = self.slot(24); let lt = T::List(e.clone()); self.copy_part(&lt, &s, &v); let v = self.val(lt, s, 0); self.temp(v) }
            ("len", false) => { argc(0)?; self.val(INT, n.to_string(), 0) }
            ("not", _) if *mask || e.int() => { argc(0)?; let r = self.vec(&x); let r = self.op('v', format!("vnot {r}")); self.vec_value(t.clone(), &r) }
            ("pick", true) => {
                argc(2)?;
                let vt = T::Simd(e.clone(), false);
                let (a, b) = (self.expr_ty(&args[0].value, &vt)?, self.expr_ty(&args[1].value, &vt)?);
                let c = self.vec(&x);
                let r = self.pick(&c, &a, &b);
                self.vec_value(vt, &r)
            }
            ("any", true) => { argc(0)?; let r = self.vec(&x); let r = self.op('w', format!("vany {r}")); let r = self.op('l', format!("extuw {r}")); self.val(T::Bool, r, 0) }
            ("all", true) => { argc(0)?; let r = self.vec(&x); let r = self.op('v', format!("vnot {r}")); let r = self.op('w', format!("vany {r}")); let r = self.flag(format!("ceqw {r}, 0")); self.val(T::Bool, r, 0) }
            ("bits" | "count", true) => {
                argc(0)?;
                let r = self.vec(&x);
                let r = self.op('w', format!("vbits.{} {r}", match k { 's' => 'w', 'd' => 'l', k => k }));
                let r = self.op('l', format!("extuw {r}"));
                let r = if m == "count" { self.op('l', format!("popcnt {r}")) } else { r };
                self.val(INT, r, 0)
            }
            _ => return Ok(None),
        }))
    }
    /// Lanes of `a` where the mask in the register `c` is set, and of `b` elsewhere.
    fn pick(&mut self, c: &str, a: &V, b: &V) -> String {
        let (a, b) = (self.vec(a), self.vec(b));
        let x = self.op('v', format!("vand {a}, {c}"));
        let n = self.op('v', format!("vnot {c}"));
        let y = self.op('v', format!("vand {b}, {n}"));
        self.op('v', format!("vor {x}, {y}"))
    }

    fn arith(&mut self, o: &str, x: V, y: V, pos: Pos) -> Res<V> {
        if !x.t.same(&y.t) { return err("E100", pos, format!("`{o}` needs two values of one type, not `{}` and `{}`", x.t, y.t)); }
        let t = x.t.clone();
        if matches!(t, T::Str) && o == "+" {
            let s = self.slot(24);
            o!(self, "call $rt_str_concat(l {s}, l {}, l {})", x.r, y.r);
            let v = self.val(T::Str, s, 0);
            return Ok(self.temp(v));
        }
        if let T::Simd(e, mask) = &t {
            let k = t.lanes().0;
            let op = match o {
                "&" if *mask || e.int() => "vand".into(), "|" if *mask || e.int() => "vor".into(), "^" if *mask || e.int() => "vxor".into(),
                "+" if !mask => format!("vadd.{k}"), "-" if !mask => format!("vsub.{k}"), "*" if !mask => format!("vmul.{k}"), "/" if !mask && e.float() => format!("vdiv.{k}"),
                _ => return err("E100", pos, format!("`{o}` does not work on `{t}`")),
            };
            let (a, b) = (self.vec(&x), self.vec(&y));
            let r = self.op('v', format!("{op} {a}, {b}"));
            return Ok(self.vec_value(t, &r));
        }
        let bits = matches!(o, "&" | "|" | "^" | "<<" | ">>" | "%");
        if !(t.int() || t.float() && !bits || matches!(t, T::Bool) && matches!(o, "&" | "|" | "^")) { return err("E100", pos, format!("`{o}` does not work on `{t}`")); }
        let signed = matches!(t, T::Int(_, true));
        if t.int() && matches!(o, "/" | "%") {
            let (ok, bad) = (self.label(), self.label());
            let c = self.op('w', format!("cnel {}, 0", y.r));
            self.jnz(&c, &ok, &bad);
            self.place_label(&bad);
            let at = self.at(pos);
            o!(self, "call $rt_div_zero(l {at})");
            o!(self, "hlt");
            self.place_label(&ok);
        }
        let mut y = y;
        let mut minus = None;
        if signed && matches!(o, "/" | "%") && y.r.parse::<i64>().map_or(true, |n| n == -1) {
            // Some processors trap when they divide the smallest integer by -1. Divide by 1 and negate instead.
            let c = self.op('l', format!("ceql {}, -1", y.r));
            let two = self.op('l', format!("shl {c}, 1"));
            y.r = self.op('l', format!("add {}, {two}", y.r));
            if o == "/" { minus = Some(self.op('l', format!("neg {c}"))); }
        }
        let op = match o {
            "+" => "add", "-" => "sub", "*" => "mul", "/" => if signed || t.float() { "div" } else { "udiv" }, "%" => if signed { "rem" } else { "urem" },
            "&" => "and", "|" => "or", "^" => "xor", "<<" => "shl", ">>" => if signed { "sar" } else { "shr" },
            _ => unreachable!(),
        };
        let mut r = self.op(t.class(), format!("{op} {}, {}", x.r, y.r));
        if let Some(m) = minus { let f = self.op('l', format!("xor {r}, {m}")); r = self.op('l', format!("sub {f}, {m}")); }
        let r = self.wrap(&t, r);
        Ok(self.val(t, r, 0))
    }

    fn try_(&mut self, a: &Expr, pos: Pos) -> Res<V> {
        let v = self.expr(a, &W::Any)?;
        if matches!(v.t, T::Never) { return Ok(v); }
        let T::Union(ts) = v.t.clone() else { return err("E100", pos, format!("`?` needs a union such as `T | IoError`, not `{}`", v.t)) };
        let ret = self.fx().ret.clone();
        let rest = T::union(ts[1..].iter().cloned());
        if let Some(c) = self.fx().closed { return err("E112", pos, format!("`?` does not work in {c}; use `match`")); }
        if !rest.members().iter().all(|m| ret.members().iter().any(|r| r.same(m))) {
            return err("E100", pos, format!("`?` can return `{rest}` here, but the function returns `{ret}`"));
        }
        let ok_tag = self.tag(&ts[0]);
        let tag = self.op('l', format!("loadl {}", v.r));
        let c = self.op('w', format!("ceql {tag}, {ok_tag}"));
        let (ok, bad) = (self.label(), self.label());
        self.jnz(&c, &ok, &bad);
        self.place_label(&bad);
        // Unions of any shape keep the tag first and the payload at 8, so the bytes can be reread as `rest`.
        let single = |g: &mut Gen, t: T| { let p = g.add(&v.r, 8); let r = g.load(&t, &p); (g.lent(t, r, v.reg, v.shared, v.life, v.whole), p) };
        let bad_v = if let T::Union(_) = rest { V { t: rest, ..v.clone() } } else { single(self, rest).0 };
        // `fs.read(path, in: scratch)?` may build its error in the arena, so `?` copies the error out.
        let bad_v = if bad_v.reg >= 2 { let b = self.copy(bad_v); V { reg: 0, ..b } } else { bad_v };
        let cleanups = self.fx().cleanups.clone();
        self.ret(bad_v, pos)?;
        self.fx().cleanups = cleanups;
        self.fx().dead = false;
        self.place_label(&ok);
        let (out, p) = single(self, ts[0].clone());
        if v.shared == Share::No && v.life > 0 {
            // From here on, the temporary is the payload.
            if has_heap(self, &out.t) { if let Some(c) = self.fx().cleanups.iter_mut().find(|c| c.id == v.life) { c.held = Held::Value(out.t.clone(), p); } } else { self.take(&v); }
        }
        Ok(out)
    }

    fn match_(&mut self, s: &Expr, arms: &[Arm], w: &W, pos: Pos) -> Res<V> {
        let v = self.expr(s, &W::Any)?;
        if matches!(v.t, T::Never) { return Ok(v); }
        let v = self.settle(v, s, |w| for a in arms { w.arm(a); });
        // A temporary is freed at the end of each arm, unless the arm's value is the whole of it.
        let last = self.fx().cleanups.len().wrapping_sub(1);
        let owned = v.shared == Share::No && v.life > 0 && self.fx().cleanups.get(last).is_some_and(|c| c.id == v.life);
        let v = if v.life > 0 { V { shared: Share::Fixed, ..v } } else { v };
        self.fx().pins.push(v.life);
        let ms = v.t.members();
        let tag = if matches!(v.t, T::Union(_)) { Some(self.op('l', format!("loadl {}", v.r))) } else { None };
        // Check every pattern and coverage first, so that errors point at the match.
        let mut left: Vec<T> = ms.clone();
        let (mut open, mut seen_true, mut seen_false) = (true, false, false);
        let (mut pats, mut covered) = (vec![], HashSet::new());
        for a in arms {
            if !open || left.is_empty() { return err("E102", a.pos, "this arm can never run: the arms above cover everything"); }
            let (t, values) = match &a.pat {
                Pat::Any | Pat::Bind(_, None) => { if a.guard.is_none() { open = false; } (None, None) }
                Pat::Bind(n, Some(t)) => (Some(self.ty(t, n.pos)?), None),
                Pat::Is(t) => match self.constants(t)? { Some(vs) => (None, Some(vs)), None => (Some(self.ty(t, a.pos)?), None) },
                Pat::Lits(ls) => (None, Some(ls.iter().map(|l| self.pattern_value(l)).collect::<Res<Vec<_>>>()?)),
            };
            let mut here = vec![];
            for v in values.iter().flatten() {
                let Some(m) = v.member(&ms) else { continue };
                let key = (m.key(), v.key());
                if covered.contains(&key) || here.contains(&key) { return err("E102", v.lit.pos, "an arm can never run for a value that is already listed above it"); }
                here.push(key);
                if let (ExprKind::Bool(b), None) = (&v.lit.kind, &a.guard) { if *b { seen_true = true } else { seen_false = true } }
            }
            if a.guard.is_none() { covered.extend(here); }
            if let Some(t) = &t {
                for m in t.members() { if !ms.iter().any(|x| x.same(&m)) { return err("E100", a.pos, format!("the value is `{}`, which is never `{m}`", v.t)); } }
                if a.guard.is_none() { left.retain(|x| !t.members().iter().any(|m| m.same(x))); }
            }
            if seen_true && seen_false { left.retain(|x| !matches!(x, T::Bool)); }
            pats.push((t, values));
        }
        if open && !left.is_empty() { return err("E102", pos, format!("`match` does not cover `{}`", T::union(left))); }

        let end = self.label();
        let mut bs: Vec<(Option<String>, Box<dyn FnOnce(&mut Gen) -> Res<V> + '_>)> = vec![];
        for (a, (t, values)) in arms.iter().zip(pats) {
            let (next, v, ms, tag) = (self.label(), v.clone(), ms.clone(), tag.clone());
            let nx = next.clone();
            bs.push((Some(next), Box::new(move |g: &mut Gen| {
                let mark = g.fx().locals.len();
                let as_type = |g: &mut Gen, t: &T| -> V {
                    if tag.is_none() || matches!(t, T::Union(_)) { return V { t: t.clone(), ..v.clone() }; }
                    let p = g.add(&v.r, 8);
                    let r = g.load(t, &p);
                    g.lent(t.clone(), r, v.reg, v.shared, v.life, v.whole)
                };
                if let Some(t) = &t {
                    if let (Some(tag), true) = (&tag, t.members().len() < ms.len()) {
                        let yes = g.label();
                        for m in t.members() {
                            let (k, more) = (g.tag(&m), g.label());
                            let c = g.op('w', format!("ceql {tag}, {k}"));
                            g.jnz(&c, &yes, &more);
                            g.place_label(&more);
                        }
                        g.jmp(&nx);
                        g.place_label(&yes);
                    }
                }
                match (&a.pat, values) {
                    (Pat::Bind(n, _), _) => { let x = match &t { Some(t) => as_type(g, t), None => v.clone() }; g.bind_value(n, x); }
                    (_, Some(values)) => {
                        let yes = g.label();
                        for value in values {
                            let (l, more) = (&value.lit, g.label());
                            let Some(m) = value.member(&ms) else { return err("E100", l.pos, format!("the value is `{}`, which never equals this", v.t)) };
                            if let Some(tag) = &tag {
                                let (k, same) = (g.tag(&m), g.label());
                                let c = g.op('w', format!("ceql {tag}, {k}"));
                                g.jnz(&c, &same, &more);
                                g.place_label(&same);
                            }
                            let (x, y) = (as_type(g, &m), g.expr_ty(l, &m)?);
                            let c = g.compare("==", &x, &y, l.pos)?;
                            g.jnz(&c.r, &yes, &more);
                            g.place_label(&more);
                        }
                        g.jmp(&nx);
                        g.place_label(&yes);
                    }
                    _ => {}
                }
                if let Some(c) = &a.guard {
                    let from = g.fx().cleanups.len();
                    let (c, yes) = (g.expr_ty(c, &T::Bool)?, g.label());
                    let c = g.close(from, c);
                    g.jnz(&c.r, &yes, &nx);
                    g.place_label(&yes);
                }
                let r = match &a.body { ArmBody::Expr(e) => { let v = g.expr(e, w)?; g.as_want(v, w, e.pos) } ArmBody::Block(b) => g.block(b, w) }?;
                g.fx().locals.truncate(mark);
                Ok(if owned { g.close(last, r) } else { r })
            })));
        }
        // Coverage was checked, so falling past the last arm cannot happen.
        bs.push((None, Box::new(|g: &mut Gen| { o!(g, "hlt"); g.die(); Ok(g.never()) })));
        let r = self.branches(bs, &end, w, pos)?;
        if owned { self.fx().cleanups.retain(|c| c.id != v.life); }
        self.fx().pins.pop();
        Ok(r)
    }

    /// The values that a pattern without literals stands for, or `None` if it names types.
    fn constants(&mut self, t: &Ty) -> Res<Option<Vec<Value>>> {
        let parts = if let Ty::Union(ts) = t { &ts[..] } else { std::slice::from_ref(t) };
        let module = self.env().module;
        let (mut out, mut other) = (vec![], None);
        for t in parts {
            match t {
                Ty::Path(pos, n, args, mark) if args.is_empty() && matches!(self.lookup_decl(module, n, *mark), Some((_, _, Decl::Const(_)))) => {
                    let e = Expr { pos: *pos, kind: ExprKind::Id(Name { s: n.clone(), mark: *mark, pos: *pos }) };
                    if self.env().tvars.contains_key(n) { return err("E122", *pos, format!("`{n}` is both a type and a constant here")); }
                    out.push(self.pattern_value(&e)?);
                }
                t => other = Some(t),
            }
        }
        if out.is_empty() { return Ok(None); }
        if other.is_some() { return err("E100", out[0].lit.pos, "a pattern lists either types or values, not both"); }
        Ok(Some(out))
    }
    /// A literal, or the literal that a constant stands for.
    fn pattern_value(&mut self, e: &Expr) -> Res<Value> {
        let (mut at, mut lit, mut ty) = (self.env().module, e.clone(), None);
        for _ in 0..100 {
            let name = match &lit.kind {
                ExprKind::Id(n) => n.clone(),
                ExprKind::Field(b, m) => if let ExprKind::Id(n) = &b.kind { Name { s: format!("{}.{m}", n.s), ..n.clone() } } else { break },
                ExprKind::Un("neg", a) => { let ExprKind::Num(n) = &a.kind else { break }; let k = ExprKind::Num(format!("-{n}")); lit = Expr { pos: e.pos, kind: k }; continue; }
                ExprKind::Num(_) | ExprKind::Str(_) | ExprKind::Char(_) | ExprKind::Bool(_) => {
                    let named = matches!(e.kind, ExprKind::Id(_));
                    let own = match &lit.kind { ExprKind::Num(n) if is_float(n) => T::F64, ExprKind::Num(_) => INT, ExprKind::Str(_) => T::Str, ExprKind::Char(_) => T::Char, _ => T::Bool };
                    return Ok(Value { lit: Expr { pos: e.pos, kind: lit.kind }, ty: ty.or(named.then_some(own)) });
                }
                _ => break,
            };
            let Some((m, _, Decl::Const(c))) = self.lookup_decl(at, &name.s, name.mark) else {
                if at == self.env().module && matches!(e.kind, ExprKind::Id(_)) && ty.is_none() { return err("E101", e.pos, format!("no constant named `{}`", name.s)); }
                break;
            };
            if let (Some(t), None) = (&c.0, &ty) { ty = Some(self.ty_in(t, &Env { module: m, ..Default::default() }, c.1.pos)?); }
            (at, lit) = (m, c.1.clone());
        }
        err("E102", e.pos, "a constant in a pattern must stand for a literal")
    }

    // -------------------------------------------------------- functions as values, handlers, tasks

    fn new_fx(&self, ret: T, env: Env, outer: Outer) -> Fx {
        Fx { body: String::new(), allocs: String::new(), locals: vec![], cleanups: vec![], loops: vec![], ret, dead: false, depth: 0, outer, captures: vec![], cap_size: if matches!(outer, Outer::ByVal | Outer::Task) { 16 } else { 0 }, env, closed: None, moved: Moved::new(), multi: vec![], pins: vec![], blocks: vec![], uses: vec![] }
    }
    /// Compiles parameters and body into the current Fx, and returns the IR's parameter list.
    fn fun_body(&mut self, ps: &[(Name, Mode, T)], ret: &T, body: &[Stmt], with_env: bool, frame: &str) -> Res<String> {
        let (mut at, task) = (0, std::mem::take(&mut self.task_ok));
        let mut sig = vec![];
        if with_env { sig.push("l %env".to_string()); }
        if ret.agg() { sig.push("l %ret".into()); }
        for (n, m, t) in ps {
            if matches!(t, T::Unit) { self.bind(n, T::Unit, "0".into(), false, Root::No, 0); continue; }
            // Parameters do not own their memory, except for `sink`.
            let p = format!("%p{}", self.id());
            if *m == Mode::Inout { sig.push(format!("l {p}")); self.bind(n, t.clone(), p, true, Root::Ext, 0); continue; }
            sig.push(format!("{} {p}", t.class()));
            if t.is_cap() {
                let from = t.caps().iter().map(|c| { at += 1; vec![self.new_origin(Origin::Param { frame: frame.into(), at: at - 1 }, c)] }).collect();
                self.origin.insert(p.clone(), from);
            }
            let addr = if t.agg() { p } else { let s = self.slot(8); self.store(t, &p, &s); s };
            let own = *m == Mode::Sink && has_heap(self, t);
            let (id, life) = (self.id(), if own { self.hold(Held::Value(t.clone(), addr.clone())) } else { 0 });
            let l = self.bind(n, t.clone(), addr, false, Root::No, 0);
            (l.gives, l.task) = (t.is_cap(), task);
            if own { (l.id, l.life, l.whole, l.own) = (id, life, true, true); }
        }
        let v = self.block(body, &if matches!(ret, T::Unit) { W::Drop } else { W::Ty(ret.clone()) })?;
        if !self.fx().dead {
            let pos = body.last().unwrap().pos;
            if matches!(ret, T::Never) { return err("E100", pos, "this function must not return"); }
            self.ret(v, pos)?;
        }
        o!(self, "hlt");
        Ok(sig.join(", "))
    }
    fn finish(&mut self, sym: &str, sig: &str, ret: &T) -> Fx {
        let f = self.fs.pop().unwrap();
        let r = if ret.agg() || matches!(ret, T::Unit | T::Never) { String::new() } else { format!("{} ", ret.class()) };
        write!(self.out, "function {r}{sym}({sig}) {{\n@start\n{}{}}}\n", f.allocs, f.body).unwrap();
        f
    }
    fn param_types(&mut self, f: &Fun, env: &Env) -> Res<Vec<(Name, Mode, T)>> {
        f.params.iter().map(|p| {
            let t = match &p.ty { Some(t) => self.ty_in(t, env, p.name.pos)?, None => match &env.own { Some(t) => t.clone(), None => return err("E101", p.name.pos, "`self` only works in a method") } };
            if p.mode == Some(Mode::Inout) && scoped(self, &t) { return err("E105", p.name.pos, format!("`{t}` cannot be `inout`, because nothing can replace it")); }
            Ok((p.name.clone(), p.mode.unwrap_or(Mode::Let), t))
        }).collect()
    }
    fn ret_type(&mut self, f: &Fun, env: &Env) -> Res<T> {
        let t = self.ty_in(&f.ret, env, f.name.pos)?;
        if scoped(self, &t) { return err("E105", f.name.pos, format!("a function cannot return `{t}`")); }
        Ok(t)
    }

    fn lambda(&mut self, f: &Fun) -> Res<V> {
        let env = self.env();
        let (ps, ret) = (self.param_types(f, &env)?, self.ret_type(f, &env)?);
        let sym = format!("$lambda{}", self.id());
        let task = self.task.take_if(|t| std::ptr::eq(*t, f)).is_some();
        let fx = self.new_fx(ret.clone(), env, if task { Outer::Task } else { Outer::ByVal });
        self.fs.push(fx);
        let sig = self.fun_body(&ps, &ret, &f.body, true, "")?;
        let fx = self.finish(&sym, &sig, &ret);
        let s = self.slot(16);
        o!(self, "storel {sym}, {s}");
        let e = self.add(&s, 8);
        let mut reg = 0;
        if fx.captures.is_empty() { o!(self, "storel 0, {e}"); self.code.insert(s.clone(), sym.clone()); } else {
            // The captured variables live in a block that starts with how to free and copy them.
            let caps: Vec<(T, usize)> = fx.captures.iter().map(|c| (c.from.t.clone(), c.off)).collect();
            for (what, sig) in [("d", "l %e"), ("c", "l %d, l %e")] {
                let fx = self.new_fx(T::Unit, Env::default(), Outer::None);
                self.fs.push(fx);
                for (t, off) in &caps {
                    let a = self.add("%e", *off);
                    if what == "d" { self.drop_at(t, &a); } else if let T::Caps(_, ts) = t { for i in 0..ts.len() { let (d, a) = (self.add("%d", off + 8 * i), self.add("%e", off + 8 * i)); let x = self.op('l', format!("loadl {a}")); o!(self, "storel {x}, {d}"); } } else { let d = self.add("%d", *off); self.copy_part(t, &d, &a); }
                }
                o!(self, "ret");
                self.finish(&format!("{sym}{what}"), sig, &T::Unit);
            }
            writeln!(self.out, "data {sym}t = align 8 {{ l {sym}d, l {sym}c, l {} }}", fx.cap_size).unwrap();
            let mut vs = vec![];
            for c in &fx.captures {
                let l = Expr { pos: f.name.pos, kind: ExprKind::Id(Name { s: c.from.name.clone(), mark: c.from.mark, pos: f.name.pos }) };
                self.task_ok = c.from.task;
                let v = self.expr(&l, &W::Any)?;
                vs.push((self.own(v), c.off));
            }
            let p = self.op('l', format!("call $rt_env_new(l {sym}t, l {})", fx.cap_size));
            for (v, off) in vs {
                self.take(&v);
                reg = reg.max(v.reg);
                let a = self.add(&p, off);
                if let T::Caps(_, ts) = &v.t { o!(self, "blit {}, {a}, {}", v.r, 8 * ts.len()); } else { self.store(&v.t, &v.r, &a); }
            }
            o!(self, "storel {p}, {e}");
        }
        if task { self.task_uses = fx.captures.iter().filter(|c| c.from.t.is_cap()).map(|c| (c.from.name.clone(), self.origin[&c.from.addr].clone())).collect(); }
        let v = self.val(T::Fn(ps.into_iter().map(|p| (p.1, p.2)).collect(), Rc::new(ret)), s, reg);
        Ok(if fx.captures.is_empty() { v } else { self.temp(v) })
    }

    fn cap_ops(&mut self, t: &T, pos: Pos) -> Res<Vec<(String, Vec<(Name, Mode, T)>, T)>> {
        let T::Cap(id, args) = t else { unreachable!() };
        let (m, Decl::Cap(c)) = self.decl(id) else { unreachable!() };
        let env = Env { module: m, tvars: Rc::new(c.0.iter().map(|n| n.s.clone()).zip(args.iter().cloned()).collect()), own: None };
        let _ = pos;
        c.1.iter().map(|f| Ok((f.name.s.clone(), self.param_types(f, &env)?, self.ret_type(f, &env)?))).collect()
    }
    /// `with name: Cap:`. The handler's functions reach the enclosing variables by reference, which is safe
    /// because the handler cannot leave this block.
    fn handler(&mut self, n: &Name, c: &Ty, fs: &[Fun]) -> Res<()> {
        let t = self.ty(&Ty::Cap(Box::new(c.clone())), n.pos)?;
        if matches!(&t, T::Cap(id, _) if &**id == "::Ffi") { return err("E105", n.pos, "`Ffi` has no handler: a made-up token would open the door to C"); }
        if let T::Caps(_, ts) = &t { return err("E105", n.pos, format!("`{t}` is a bundle; bind a handler for each of {}", list(ts))); }
        let ops = self.cap_ops(&t, n.pos)?;
        if let Some(f) = fs.iter().find(|f| !ops.iter().any(|o| o.0 == f.name.s)) { return err("E105", f.name.pos, format!("`{t}` has no function `{}`", f.name.s)); }
        let rec = self.slot(8 + 8 * ops.len());
        let mut names = vec![];
        for f in fs { Walk { bound: vec![], f: &mut |n, change| if change { names.push(n.clone()) } }.fun(f); }
        let level = self.fs.len() - 1;
        for n in names { if self.local(&n)?.is_some() { self.lend(level, &n.s, n.mark, Lent::Changes); } }
        let (mut captures, mut size) = (vec![], 0);
        for (k, (name, want_ps, want_ret)) in ops.iter().enumerate() {
            let fs: Vec<&Fun> = fs.iter().filter(|f| f.name.s == *name).collect();
            let [f] = fs[..] else { return err("E105", n.pos, format!("this handler needs exactly one `fn {name}`")) };
            let env = self.env();
            let (ps, ret) = (self.param_types(f, &env)?, self.ret_type(f, &env)?);
            let show = |ps: &[(Name, Mode, T)], r: &T| T::Fn(ps.iter().map(|p| (p.1, p.2.clone())).collect(), Rc::new(r.clone()));
            if !show(&ps, &ret).same(&show(want_ps, want_ret)) { return err("E100", f.name.pos, format!("`{name}` must have the type `{}`", show(want_ps, want_ret))); }
            let sym = format!("$handler{}", self.id());
            let mut fx = self.new_fx(ret.clone(), env, Outer::ByRef);
            // The handler's functions share one environment, so later ones reuse earlier captures.
            fx.captures = std::mem::take(&mut captures);
            fx.cap_size = size;
            for c in &fx.captures { let a = c.local.addr.trim_end_matches('p').to_string(); writeln!(fx.allocs, "\t{a} =l add %env, {}\n\t{a}p =l loadl {a}", c.off).unwrap(); }
            self.fs.push(fx);
            self.task_ok = matches!(&t, T::Cap(id, _) if &**id == "::Scope");
            // A handler may store into variables that outlive the caller's `in:` arena.
            let old = self.op('l', "call $rt_arena_set(l 0)".into());
            let slot = self.slot(8);
            o!(self, "storel {old}, {slot}");
            let sig = self.fun_body(&ps, &ret, &f.body, true, "")?;
            let body = std::mem::take(&mut self.fx().body);
            self.fx().body = restore_before_ret(&body, &slot, &mut self.n);
            let fx = self.finish(&sym, &sig, &ret);
            captures = fx.captures;
            size = fx.cap_size;
            let a = self.add(&rec, 8 + 8 * k);
            o!(self, "storel {sym}, {a}");
        }
        let env = self.slot(size);
        for c in &captures { let a = self.add(&env, c.off); o!(self, "storel {}, {a}", c.from.addr); }
        o!(self, "storel {env}, {rec}");
        let var = captures.iter().find(|c| c.local.mutable || matches!(c.local.t, T::Arena)).map(|c| c.local.name.clone());
        let uses = captures.iter().filter(|c| c.local.t.is_cap()).flat_map(|c| self.origin[&c.from.addr].concat()).collect();
        let o = self.new_origin(Origin::Handler { name: n.s.clone(), uses, var }, &t);
        self.origin.insert(rec.clone(), vec![vec![o]]);
        let v = self.val(t, rec, 0);
        self.bind_value(n, v);
        if n.s != "_" { self.fx().locals.last_mut().unwrap().gives = true; }
        Ok(())
    }

    /// Whether an expression is `Scope.default()`, the system's handler for `Scope`.
    fn default_scope(&mut self, e: &Expr) -> Res<bool> {
        let ExprKind::Call(f, args) = &e.kind else { return Ok(false) };
        let ExprKind::Field(b, m) = &f.kind else { return Ok(false) };
        let ExprKind::Id(n) = &b.kind else { return Ok(false) };
        if !(args.is_empty() && m == "default" && n.s == "Scope" && self.local(n)?.is_none()) { return Ok(false); }
        let k = self.env().module;
        Ok(matches!(self.lookup_decl(k, &n.s, n.mark), Some((0, _, Decl::Cap(_)))))
    }
    /// Starts a scope for tasks. Leaving the block around it waits for them.
    fn new_scope(&mut self) -> V {
        if !self.helpers.contains_key("scope") {
            self.helpers.insert("scope".into(), "$scope_spawn".into());
            self.out.push_str("function $scope_spawn(l %env, l %task) {\n@start\n\tcall $rt_spawn(l %env, l $task_run, l %task)\n\tret\n}\nfunction $task_run(l %f) {\n@start\n\t%c =l loadl %f\n\t%p =l add %f, 8\n\t%e =l loadl %p\n\tcall %c(l %e)\n\tret\n}\n");
        }
        let (slot, rec) = (self.slot(8), self.slot(16));
        let a = self.op('l', "call $rt_scope_new()".into());
        o!(self, "storel {a}, {slot}");
        self.hold(Held::Scope(slot));
        o!(self, "storel {a}, {rec}");
        let f = self.add(&rec, 8);
        o!(self, "storel $scope_spawn, {f}");
        let t = T::Cap("::Scope".into(), vec![]);
        let o = self.new_origin(Origin::Scope, &t);
        self.origin.insert(rec.clone(), vec![vec![o]]);
        self.val(t, rec, 0)
    }
    /// `Chan.new<T>(capacity)`. The type can also come from what the surrounding code expects.
    fn new_chan(&mut self, tyargs: &[T], args: &[Arg], want: &Option<T>, pos: Pos) -> Res<V> {
        let [c] = args else { return err("E118", pos, "`Chan.new` takes one argument, the capacity") };
        if let Some(l) = c.label.as_ref().filter(|l| *l != "capacity") { return err("E118", c.value.pos, format!("`Chan.new` has no parameter `{l}`")); }
        let t = match tyargs {
            [t] => chan_of(t, pos)?,
            [] => match want.iter().flat_map(|t| t.members()).find(|t| matches!(t, T::Chan(_))) { Some(t) => t, None => return err("E113", pos, "cannot tell what the channel carries; write `Chan.new<...>(...)`") },
            _ => return err("E111", pos, "`Chan.new` takes 1 type argument(s)"),
        };
        self.check_type(&t, pos)?;
        let T::Chan(e) = &t else { unreachable!() };
        let n = self.expr_ty(&c.value, &INT)?;
        let (s, at, size) = (self.slot(8), self.at(c.value.pos), self.size(e));
        let drop = if has_heap(self, e) { self.helper("drop", e) } else { "0".into() };
        o!(self, "call $rt_chan_new(l {s}, l {at}, l {}, l {size}, l {drop})", n.r);
        let v = self.val(t, s, 0);
        Ok(self.temp(v))
    }

    // -------------------------------------------------------- calls

    fn emit_call(&mut self, sym: &str, env: Option<&str>, args: &[(T, String)], ret: &T) -> String {
        let mut a = vec![];
        if let Some(e) = env { a.push(format!("l {e}")); }
        let slot = if ret.agg() { let s = self.slot(self.size(ret)); a.push(format!("l {s}")); Some(s) } else { None };
        for (t, r) in args { if !matches!(t, T::Unit) { a.push(format!("{} {r}", t.class())); } }
        let a = a.join(", ");
        if let Some(s) = slot { o!(self, "call {sym}({a})"); s }
        else if matches!(ret, T::Unit | T::Never) { o!(self, "call {sym}({a})"); "0".into() }
        else { self.op(ret.class(), format!("call {sym}({a})")) }
    }
    fn after_call(&mut self, r: String, ret: T, arena: &Option<Local>) -> V {
        if matches!(ret, T::Never) { o!(self, "hlt"); self.die(); return self.never(); }
        let v = self.val(ret, r, arena.as_ref().map_or(0, |a| a.reg));
        self.temp(v)
    }
    fn arena_on(&mut self, a: &Option<Local>) -> Option<String> {
        let a = a.as_ref()?;
        let p = self.op('l', format!("loadl {}", a.addr));
        Some(self.op('l', format!("call $rt_arena_set(l {p})")))
    }
    fn arena_off(&mut self, old: Option<String>) { if let Some(o) = old { o!(self, "call $rt_arena_set(l {o})"); } }

    fn instance(&mut self, f: FnRef, tvars: Map) -> String { self.version(f, tvars, false) }
    /// A function for calls by address. These always pass an environment first, which a named function ignores.
    fn by_address(&mut self, f: FnRef) -> String { self.version(f, Map::new(), true) }
    fn version(&mut self, f: FnRef, tvars: Map, env: bool) -> String {
        let mut k: Vec<String> = tvars.iter().map(|(k, v)| format!("{k}={}", v.key())).collect();
        k.sort();
        let key = format!("{env} {:p} {} {}", Rc::as_ptr(&f.fun), f.own.as_ref().map_or(String::new(), |t| t.key()), k.join(","));
        if let Some(s) = self.insts.get(&key) { return s.clone(); }
        let s = format!("$w_{}_{}", f.fun.name.s, self.id());
        self.insts.insert(key, s.clone());
        self.queue.push_back((s.clone(), f, Rc::new(tvars), env));
        s
    }

    /// Binds type parameters in `ty` so that it matches `t`.
    fn unify(&self, ty: &Ty, t: &T, names: &[String], map: &mut Map, m: usize) {
        match (ty, t) {
            (Ty::Path(_, n, a, _), _) if a.is_empty() && names.contains(n) => { map.entry(n.clone()).or_insert(t.clone()); }
            (Ty::Slice(a), T::List(b)) => self.unify(a, b, names, map, m),
            (Ty::Path(_, n, a, _), T::Array(b, _)) if n == "Array" && a.len() == 2 => self.unify(&a[0], b, names, map, m),
            (Ty::Path(_, n, a, _), T::Chan(b)) if n == "Chan" && a.len() == 1 => self.unify(&a[0], b, names, map, m),
            (Ty::Path(_, n, a, _), T::Soa(b)) if n == "SoA" && a.len() == 1 => self.unify(&a[0], b, names, map, m),
            (Ty::Path(_, n, a, _), T::Struct(id, b)) if id.rsplit("::").next().unwrap().split('\'').next() == n.rsplit('.').next() => for (a, b) in a.iter().zip(b) { self.unify(a, b, names, map, m) },
            (Ty::Cap(a), T::Cap(_, b)) => if let Ty::Path(_, _, a, _) = &**a { for (a, b) in a.iter().zip(b) { self.unify(a, b, names, map, m) } },
            (Ty::Fn(ps, r), T::Fn(qs, s)) => { for ((_, a), (_, b)) in ps.iter().zip(qs) { self.unify(a, b, names, map, m) } self.unify(r, s, names, map, m); }
            (Ty::Union(ts), _) => {
                // Concrete members match themselves; one type parameter takes the rest.
                let is_var = |t: &&Ty| matches!(t, Ty::Path(_, n, a, _) if a.is_empty() && names.contains(n));
                let fixed: Vec<T> = ts.iter().filter(|t| !is_var(t)).filter_map(|t| self.resolve(t, &Env { module: m, ..Default::default() }).ok()).collect();
                let rest = T::union(t.members().into_iter().filter(|t| !fixed.iter().any(|f| f.same(t))));
                if let (Some(v), false) = (ts.iter().find(is_var), matches!(rest, T::Never)) { self.unify(v, &rest, names, map, m); }
            }
            _ => {}
        }
    }

    /// Checks arguments and returns the symbol, the evaluated arguments and the result type.
    fn prepare(&mut self, f: &FnRef, tyargs: &[T], recv: Option<(V, &Expr)>, args: &[Arg], pos: Pos) -> Res<(String, Vec<V>, T)> {
        let fun = f.fun.clone();
        let mut map: Map = f.own_vars.iter().cloned().collect();
        let names: Vec<String> = fun.generics.iter().map(|g| g.s.clone()).collect();
        if !tyargs.is_empty() {
            if tyargs.len() != names.len() { return err("E111", pos, format!("`{}` takes {} type argument(s)", fun.name.s, names.len())); }
            for (n, t) in names.iter().zip(tyargs) { map.insert(n.clone(), t.clone()); }
        }
        let env = |map: &Map| Env { module: f.module, tvars: Rc::new(map.clone()), own: f.own.clone() };
        let ps = &fun.params[..];
        let skip = recv.is_some() as usize;
        // Put labelled arguments in parameter order.
        let mut slots: Vec<Option<&Arg>> = vec![None; ps.len() - skip.min(ps.len())];
        let mut labelled = false;
        for (i, a) in args.iter().enumerate() {
            let k = match &a.label {
                None if labelled => return err("E118", a.value.pos, "an argument without a label cannot follow one with a label"),
                None => i,
                Some(l) => { labelled = true; match ps[skip..].iter().position(|p| p.name.s == *l) { Some(k) => k, None => return err("E118", a.value.pos, format!("`{}` has no parameter `{l}`", fun.name.s)) } }
            };
            if k >= slots.len() { return err("E118", a.value.pos, format!("`{}` takes {} argument(s)", fun.name.s, slots.len())); }
            if slots[k].is_some() { return err("E118", a.value.pos, "this argument is given twice"); }
            slots[k] = Some(a);
        }
        // Capabilities at the end of the parameter list may be left out.
        let ends = ps.len() - ps.iter().rev().take_while(|p| p.mode != Some(Mode::Inout) && p.ty.as_ref().is_some_and(|t| matches!(t, Ty::Cap(_)) || self.resolve(t, &env(&map)).is_ok_and(|t| t.is_cap()))).count();
        if let Some(k) = slots.iter().enumerate().position(|(k, s)| s.is_none() && skip + k < ends) { return err("E118", pos, format!("missing argument `{}`", ps[skip + k].name.s)); }
        let (mut vs, mut es) = (vec![], vec![]);
        if let Some((v, e)) = recv { es.push(Some(e)); if let Some(t) = &ps[0].ty { self.unify(t, &v.t, &names, &mut map, f.module); } vs.push(v); }
        for (p, a) in ps[skip..].iter().zip(&slots) {
            let Some(a) = a else { vs.push(self.unit()); es.push(None); continue };
            let a = &a.value;
            let Some(ty) = &p.ty else { return err("E118", a.pos, format!("call `{}` as a method", fun.name.s)) };
            let e = env(&map);
            let known = names.iter().all(|n| map.contains_key(n)) || !mentions_var(ty, &names, &map);
            let want = if known { Some(self.ty_in(ty, &e, a.pos)?) } else { None };
            let v = self.argument(a, p.mode.unwrap_or(Mode::Let), want.as_ref())?;
            es.push(Some(a));
            self.unify(ty, &v.t, &names, &mut map, f.module);
            vs.push(v);
        }
        if let Some(n) = names.iter().find(|n| !map.contains_key(*n)) { return err("E113", pos, format!("cannot tell what `{n}` is; write `{}<...>(...)`", fun.name.s)); }
        let e = env(&map);
        let types = self.param_types(&fun, &e)?;
        let ret = self.ret_type(&fun, &e)?;
        if slots.iter().any(|s| s.is_none()) { self.unthreadable(es.iter().zip(ps).filter(|(_, p)| p.mode == Some(Mode::Inout)).filter_map(|(e, _)| *e))?; }
        for (i, e) in es.iter().enumerate() { if e.is_none() { vs[i] = self.thread(&types[i].2, &fun.name.s, pos)?; } }
        for (i, (_, m, t)) in types.iter().enumerate() {
            let p = es[i].filter(|_| i >= skip).map_or(pos, |e| e.pos);
            let v = vs[i].clone();
            if *m == Mode::Inout { if !v.t.same(t) { return err("E100", p, format!("expected `{t}`, found `{}`", v.t)); } continue; }
            let v = self.conv(v, t, p)?;
            vs[i] = match es[i] { 
                // Like `push`: a map copies a variable that is still used later.
                Some(e) if *m == Mode::Sink && f.own.as_ref().is_some_and(|t| map_types(t).is_some()) => { let v = self.own_of(v, e); self.detach(v) }
                Some(e) if *m == Mode::Sink => self.consume(v, e)?,
                _ => v,
            };
        }
        // Nothing can leave this function between here and the call.
        for (v, p) in vs.iter().zip(&types) { if p.1 == Mode::Sink { self.take(v); } }
        let sym = self.instance(f.clone(), map);
        let caps: From = vs.iter().zip(&types).filter(|(_, p)| p.2.is_cap()).flat_map(|(v, p)| self.origin_of(&p.2, &v.r)).collect();
        if !caps.is_empty() { self.passed.entry(sym.clone()).or_default().push((caps, pos)); }
        Ok((sym, vs, ret))
    }
    /// An argument for a `sink` parameter. A plain variable gives its value away; everything else is copied unless
    /// it is a temporary.
    fn consume(&mut self, v: V, e: &Expr) -> Res<V> {
        let v = self.give(v, e)?;
        Ok(self.detach(v))
    }
    /// The callee may return what it gets, and knows nothing about the caller's arenas.
    fn detach(&mut self, v: V) -> V {
        // The callee also writes to the place when it moves the value on, and a constant must not change.
        if v.r.starts_with('$') && v.t.agg() { let s = self.slot(self.size(&v.t)); self.store(&v.t, &v.r, &s); return V { r: s, ..v }; }
        if v.reg == 0 { return v; }
        let c = self.copy(v);
        self.temp(V { reg: 0, ..c })
    }
    fn give(&mut self, v: V, e: &Expr) -> Res<V> {
        let ExprKind::Id(n) = &e.kind else { return Ok(self.own(v)) };
        let l = self.fx().locals.iter().rev().find(|l| l.name == n.s && l.mark == n.mark).cloned();
        let Some(l) = l.filter(|l| l.id > 0 && l.lent == Lent::No && has_heap(self, &l.t)) else { return Ok(self.own(v)) };
        let f = self.fx();
        if f.multi.iter().any(|m| m.contains(&(n.s.clone(), n.mark))) { return err("E106", e.pos, format!("`{}` is passed to a `sink` parameter by this expression, so it cannot be used in it again", n.s)); }
        let borrowed = f.pins.contains(&l.life) || f.locals.iter().any(|x| x.life == l.life && x.id != l.id);
        f.moved.insert(l.id, e.pos);
        if !l.own || borrowed { return Ok(self.own(v)); }
        Ok(self.move_out(v, n))
    }
    /// One argument. For `inout`, the value's `r` is the address of the variable.
    fn argument(&mut self, a: &Expr, m: Mode, want: Option<&T>) -> Res<V> {
        if m == Mode::Inout {
            let ExprKind::Un("&", p) = &a.kind else { return err("E104", a.pos, "this parameter is `inout`; mark the argument with `&`") };
            let l = self.place_for_change(p)?;
            return Ok(self.val(l.t, l.addr, 0));
        }
        if let ExprKind::Un("&", p) = &a.kind { if !matches!(p.kind, ExprKind::Call(..) | ExprKind::Try(..)) { return err("E104", a.pos, "this parameter is not `inout`; remove the `&`"); } }
        match want { Some(t) => self.expr_ty(a, t), None => self.expr(a, &W::Any) }
    }
    fn place_for_change(&mut self, p: &Expr) -> Res<Loc> {
        if root_name(p).is_none() { return err("E104", p.pos, "`&` needs a variable, field or element"); }
        let l = self.loc(p)?;
        if !l.mutable { return err("E104", p.pos, format!("`{}` cannot change; declare it with `var`, or take it as `inout`", root_name(p).unwrap().s)); }
        if l.row.is_some() { return err("E104", p.pos, "an element of an `SoA` has no single place in memory; pass one of its fields"); }
        Ok(l)
    }
    /// Rejects `f(&x, x)` and `f(x, g(&x))`: when one part of an expression changes a variable, the other
    /// parts cannot use it, so their order never matters.
    fn exclusive(&mut self, parts: &[(&Expr, bool)]) -> Res<()> {
        let mut used: Vec<Vec<(Name, bool)>> = vec![];
        for (e, changed) in parts {
            let mut ns = vec![];
            Walk { bound: vec![], f: &mut |n, c| ns.push((n.clone(), c)) }.expr(e);
            if *changed { ns.extend(root_name(e).map(|n| (n.clone(), true))); }
            used.push(ns);
        }
        let mut multi = HashSet::new();
        let mut seen: HashMap<(&str, u32), usize> = HashMap::new();
        for (i, ns) in used.iter().enumerate() { for (n, _) in ns { if *seen.entry((&n.s, n.mark)).or_insert(i) != i { multi.insert((n.s.clone(), n.mark)); } } }
        for (i, ns) in used.iter().enumerate() {
            for (n, _) in ns.iter().filter(|n| n.1 && multi.contains(&(n.0.s.clone(), n.0.mark))) {
                let other = used.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, ns)| ns).find(|(k, _)| k.s == n.s && k.mark == n.mark).unwrap();
                if self.local(n)?.is_none() { continue; }
                return err("E106", other.0.pos, format!("`{}` is being changed by this expression, so it cannot be used in it again", n.s));
            }
        }
        self.fx().multi.push(multi);
        Ok(())
    }
    /// `exclusive` for parts that are only read. The caller pops `multi` afterwards.
    fn parts<'a>(&mut self, xs: impl IntoIterator<Item = &'a Expr>) -> Res<()> { let xs: Vec<_> = xs.into_iter().map(|x| (x, false)).collect(); self.exclusive(&xs) }
    /// A handler may change a variable that a call with `&` already has. Such a call must not be able to reach the handler.
    fn unshared(&mut self, recv: Option<&Expr>, args: &[Arg]) -> Res<()> {
        let all: Vec<(&Expr, Option<&Expr>)> = recv.map(|r| (r, Some(r))).into_iter().chain(args.iter().map(|a| (&a.value, if let ExprKind::Un("&", p) = &a.value.kind { Some(&**p) } else { None }))).collect();
        for (i, (_, p)) in all.iter().enumerate() {
            let Some(n) = p.and_then(root_name) else { continue };
            let Some(l) = self.local(n)?.filter(|l| l.lent == Lent::Changes && has_heap(self, &l.t)) else { continue };
            for (j, (e, _)) in all.iter().enumerate() {
                let mut cap = calls(e);
                Walk { bound: vec![], f: &mut |n, _| cap |= matches!(self.local(n), Ok(Some(l)) if l.t.is_cap()) }.expr(e);
                if i != j && cap { return err("E106", n.pos, format!("a `with` handler changes `{}`, so a call cannot change it and use a capability at the same time", l.name)); }
            }
        }
        Ok(())
    }

    fn call(&mut self, f: &Expr, args: &[Arg], amp: bool, want: &Option<T>, pos: Pos) -> Res<V> {
        let mut arena = None;
        let mut rest = vec![];
        for a in args {
            if a.label.as_deref() == Some("in") {
                let l = if let ExprKind::Id(n) = &a.value.kind { self.local(n)? } else { None };
                arena = Some(l.filter(|l| matches!(l.t, T::Arena)).ok_or(()).or_else(|_| err("E105", a.value.pos, "`in:` needs the name of an arena"))?);
            } else { rest.push(a.clone()); }
        }
        let args = &rest[..];
        // `Simd.splat<U8, 16>(x)` is `Simd<U8, 16>.splat(x)`.
        if let ExprKind::Inst(b, ts) = &f.kind { if let ExprKind::Field(b, m) = &b.kind { if let ExprKind::Id(n) = &b.kind { if n.s == "Simd" && self.local(n)?.is_none() {
            let t = self.ty(&Ty::Path(f.pos, n.s.clone(), ts.clone(), n.mark), f.pos)?;
            if amp { return err("E104", pos, "this call changes nothing; remove the `&`"); }
            return self.simd_static(t, m, args, pos);
        } } } }
        // Memory that the callee allocates may end up in any variable it changes.
        if let Some(a) = &arena { for x in args { if let ExprKind::Un("&", p) = &x.value.kind { self.join_place(p, a.reg, x.value.pos)?; } } }
        let no_amp = |g: &Gen| { let _ = g; if amp { err("E104", pos, "this call changes nothing; remove the `&`") } else { Ok(()) } };
        let (base, tyargs) = match &f.kind { ExprKind::Inst(b, ts) => (&**b, ts.iter().map(|t| self.ty(t, f.pos)).collect::<Res<Vec<_>>>()?), _ => (f, vec![]) };
        let module = self.env().module;
        let xs = args.iter().map(|a| &a.value);
        if let ExprKind::Field(b, m) = &base.kind { if let ExprKind::Id(n) = &b.kind { if self.local(n)?.is_none() {
            let d = self.lookup_decl(module, &n.s, n.mark);
            if let ("Chan", "new", None) = (n.s.as_str(), m.as_str(), &d) { no_amp(self)?; return self.new_chan(&tyargs, args, want, pos); }
            if let ("default", Some((0, _, Decl::Cap(_)))) = (m.as_str(), &d) { if n.s == "Scope" { return err("E117", pos, "`Scope.default()` ends with a block, so it can only be the value of a `with`: `with scope: Scope = Scope.default()`"); } }
        } } }
        let mark = std::mem::replace(&mut self.call_mark, head_mark(base));
        let v = match &base.kind {
            ExprKind::Id(n) if self.local(n)?.is_none() => { no_amp(self)?; self.parts(xs)?; self.global(module, n, tyargs, args, want, arena, pos)? }
            ExprKind::Field(b, m) => {
                if let Some(k) = self.is_module(b)? {
                    no_amp(self)?;
                    self.parts(xs)?;
                    let n = Name { s: m.clone(), mark: 0, pos: base.pos };
                    if !self.mods[k].decls.contains_key(m) || k == 0 && module != 0 && m.starts_with("native_") { return err("E101", base.pos, format!("no function named `{m}` in that module")); }
                    self.global(k, &n, tyargs, args, want, arena, pos)?
                } else if let Some(t) = self.type_name(b)? {
                    no_amp(self)?;
                    self.parts(xs)?;
                    self.static_call(t, m, tyargs, args, arena, pos)?
                } else {
                    let all: Vec<(&Expr, bool)> = std::iter::once((&**b, amp)).chain(xs.map(|x| (x, false))).collect();
                    self.exclusive(&all)?;
                    self.method(b, m, tyargs, args, amp, arena, pos)?
                }
            }
            _ => {
                no_amp(self)?;
                self.parts(std::iter::once(f).chain(xs))?;
                self.task_ok = if let ExprKind::Id(n) = &base.kind { self.local(n)?.is_some_and(|l| l.task) } else { false };
                let v = self.expr(f, &W::Any)?;
                self.call_value(v, args, arena, pos)?
            }
        };
        self.fx().multi.pop();
        self.call_mark = mark;
        Ok(v)
    }
    /// Makes the value for a capability parameter that the caller left out, from the `with` handlers and capability
    /// parameters around the call. Each capability comes from the innermost block that has it. A block with one
    /// binding for everything still missing gives that one; otherwise its bindings give one capability each.
    /// Like a name, a binding is seen only by calls with the same hygiene mark.
    fn thread(&mut self, t: &T, callee: &str, pos: Pos) -> Res<V> {
        let (mut scopes, mut hidden): (Vec<Vec<(Name, T)>>, HashSet<String>) = (vec![], HashSet::new());
        let mut level = self.fs.len() - 1;
        let sealed = loop {
            let f = &self.fs[level];
            let mut end = f.locals.len();
            for start in f.blocks.iter().rev().copied().chain([0]) {
                let mut s = vec![];
                for l in f.locals[start..end].iter().rev() { if l.mark == self.call_mark && hidden.insert(l.name.clone()) && l.gives { s.push((Name { s: l.name.clone(), mark: l.mark, pos }, l.t.clone())); } }
                scopes.push(s);
                end = start;
            }
            if matches!(f.outer, Outer::None | Outer::ByVal) { break f.outer == Outer::ByVal; }
            level -= 1;
        };
        let mut from: Vec<(T, Option<Name>)> = t.caps().iter().map(|c| (c.clone(), None)).collect();
        for s in scopes {
            let left: Vec<T> = from.iter().filter(|f| f.1.is_none()).map(|f| f.0.clone()).collect();
            if left.is_empty() { break; }
            let find = |need: &[T]| -> Res<Option<Name>> {
                let ns: Vec<&Name> = s.iter().filter(|b| need.iter().all(|t| covers(&b.1, t))).map(|b| &b.0).collect();
                match ns[..] {
                    [] => Ok(None),
                    [n] => Ok(Some(n.clone())),
                    _ => err("E109", pos, format!("`{callee}` needs {}, and {} could each give it; pass the one you mean", list(need), ns.iter().rev().map(|n| format!("`{}`", n.s)).collect::<Vec<_>>().join(" and "))),
                }
            };
            let whole = find(&left)?;
            for f in from.iter_mut().filter(|f| f.1.is_none()) { f.1 = match &whole { Some(n) => Some(n.clone()), None => find(std::slice::from_ref(&f.0))? }; }
        }
        let none: Vec<T> = from.iter().filter(|f| f.1.is_none()).map(|f| f.0.clone()).collect();
        if !none.is_empty() { return err("E108", pos, format!("`{callee}` needs {}, and nothing here gives it{}", list(&none), if sealed { "; a function value cannot use capabilities from outside" } else { "" })); }
        if let T::Cap(..) = t { let v = self.name(from[0].1.as_ref().unwrap())?; return Ok(self.project(&v, t)); }
        let (s, mut list) = (self.slot(8 * from.len()), vec![]);
        for (i, (c, n)) in from.iter().enumerate() {
            let v = self.name(n.as_ref().unwrap())?;
            let v = self.project(&v, c);
            let a = self.add(&s, 8 * i);
            o!(self, "storel {}, {a}", v.r);
            list.extend(self.origin_of(c, &v.r));
        }
        self.origin.insert(s.clone(), list);
        Ok(self.val(t.clone(), s, 0))
    }
    /// Takes capabilities out of a capability or bundle that has them. A bundle is the address of a list of its
    /// members, which is on the stack.
    fn project(&mut self, v: &V, t: &T) -> V {
        if v.t.same(t) { return V { t: t.clone(), ..v.clone() }; }
        let (mut cells, mut list) = (vec![], vec![]);
        let from = self.origin_of(&v.t, &v.r);
        for c in t.caps() {
            let i = v.t.caps().iter().position(|x| x.same(c)).unwrap();
            list.push(from[i].clone());
            cells.push(match &v.t { T::Caps(..) => { let a = self.add(&v.r, 8 * i); self.op('l', format!("loadl {a}")) } _ => v.r.clone() });
        }
        if let T::Cap(..) = t { self.origin.insert(cells[0].clone(), list); return self.val(t.clone(), cells.pop().unwrap(), 0); }
        let s = self.slot(8 * cells.len());
        for (i, c) in cells.iter().enumerate() { let a = self.add(&s, 8 * i); o!(self, "storel {c}, {a}"); }
        self.origin.insert(s.clone(), list);
        self.val(t.clone(), s, 0)
    }
    /// The rule of `unshared`, for a call that gets capabilities it does not name. `args` are those it changes.
    fn unthreadable<'a>(&mut self, args: impl Iterator<Item = &'a Expr>) -> Res<()> {
        for a in args {
            let Some(n) = root_name(if let ExprKind::Un("&", p) = &a.kind { p } else { a }) else { continue };
            let Some(l) = self.local(n)? else { continue };
            if l.lent == Lent::Changes && has_heap(self, &l.t) { return err("E106", n.pos, format!("a `with` handler changes `{}`, so a call cannot change it and use a capability at the same time", l.name)); }
        }
        Ok(())
    }
    /// Records that memory from an arena may end up in a place.
    fn join_place(&mut self, p: &Expr, reg: u32, pos: Pos) -> Res<()> {
        let (Some(n), t) = (root_name(p), self.type_of_place(p)?) else { return Ok(()) };
        let Some(l) = self.local(n)? else { return Ok(()) };
        if has_ptr(self, &t) { self.join(l.root, reg, pos)?; }
        Ok(())
    }
    fn call_value(&mut self, v: V, args: &[Arg], arena: Option<Local>, pos: Pos) -> Res<V> {
        let T::Fn(ps, ret) = v.t.clone() else { return err("E100", pos, format!("`{}` cannot be called", v.t)) };
        if !fits(args.len(), &ps) { return err("E118", pos, format!("this function takes {} argument(s)", ps.len())); }
        let xs = self.indirect_args(args, &ps, "this function", pos)?;
        let code = self.op('l', format!("loadl {}", v.r));
        let e = self.add(&v.r, 8);
        let e = self.op('l', format!("loadl {e}"));
        let old = self.arena_on(&arena);
        let r = self.emit_call(&code, Some(&e), &xs, &ret);
        self.arena_off(old);
        Ok(self.after_call(r, (*ret).clone(), &arena))
    }
    /// Arguments for a function value or capability. Scalars passed `inout` go by address.
    fn indirect_args(&mut self, args: &[Arg], ps: &[(Mode, T)], what: &str, pos: Pos) -> Res<Vec<(T, String)>> {
        self.unshared(None, args)?;
        let left = &ps[args.len()..];
        if !left.is_empty() { self.unthreadable(args.iter().map(|a| &a.value).filter(|a| matches!(a.kind, ExprKind::Un("&", _))))?; }
        let mut vs = vec![];
        for (a, (m, t)) in args.iter().zip(ps) {
            let v = self.argument(&a.value, *m, Some(t))?;
            if *m == Mode::Inout && !v.t.same(t) { return err("E100", a.value.pos, format!("expected `{t}`, found `{}`", v.t)); }
            vs.push(v);
        }
        for ((v, a), (m, _)) in vs.iter_mut().zip(args).zip(ps) { if *m == Mode::Sink { *v = self.consume(v.clone(), &a.value)?; } }
        for (_, t) in left { vs.push(self.thread(t, what, pos)?); }
        for (v, (m, _)) in vs.iter().zip(ps) { if *m == Mode::Sink { self.take(v); } }
        Ok(vs.into_iter().zip(ps).map(|(v, (m, _))| if *m == Mode::Inout { (T::Arena, v.r) } else { (v.t, v.r) }).collect())
    }
    /// `Config` or `SoA<Entity>` in front of a dot.
    fn type_name(&mut self, b: &Expr) -> Res<Option<T>> {
        let (n, args) = match &b.kind {
            ExprKind::Id(n) => (n, vec![]),
            ExprKind::Inst(b, a) => match &b.kind { ExprKind::Id(n) => (n, a.clone()), _ => return Ok(None) },
            _ => return Ok(None),
        };
        if self.local(n)?.is_some() { return Ok(None); }
        let m = self.env().module;
        if let Some((_, _, Decl::Const(_))) = self.lookup_decl(m, &n.s, n.mark) { return Ok(None); }
        if n.s == "None" { return Ok(None); }
        Ok(Some(self.ty(&Ty::Path(n.pos, n.s.clone(), args, n.mark), n.pos)?))
    }
    fn run(&mut self, f: FnRef, tyargs: &[T], recv: Option<(V, &Expr)>, args: &[Arg], arena: Option<Local>, pos: Pos) -> Res<V> {
        let (sym, vs, ret) = self.prepare(&f, tyargs, recv, args, pos)?;
        let xs: Vec<(T, String)> = vs.into_iter().zip(&f.fun.params).map(|(v, p)| if p.mode == Some(Mode::Inout) { (T::Arena, v.r) } else { (v.t, v.r) }).collect();
        let old = self.arena_on(&arena);
        let r = self.emit_call(&sym, None, &xs, &ret);
        self.arena_off(old);
        Ok(self.after_call(r, ret, &arena))
    }
    fn struct_fn(&self, t: &T, m: &str) -> Option<FnRef> {
        let T::Struct(id, targs) = t else { return None };
        if t.is_none() { return None; }
        let (module, Decl::Struct(s)) = self.decl(id) else { return None };
        let fun = s.2.get(m)?.clone();
        Some(FnRef { module, own: Some(t.clone()), own_vars: s.0.iter().map(|n| n.s.clone()).zip(targs.iter().cloned()).collect(), fun })
    }
    fn static_call(&mut self, t: T, m: &str, tyargs: Vec<T>, args: &[Arg], arena: Option<Local>, pos: Pos) -> Res<V> {
        if let (T::Soa(_), "new", 0) = (&t, m, args.len()) {
            let s = self.slot(24);
            self.list_head(&s, "0", "0");
            return Ok(self.val(t, s, 0));
        }
        if let (T::Array(e, n), "new", [a]) = (&t, m, args) {
            if let Some(a) = &arena { return err("E105", pos, format!("an array is not allocated, so `in: {}` has no effect here", a.name)); }
            let v = self.expr_ty(&a.value, e)?;
            let (s, from) = (self.slot(self.size(&t)), self.slot(self.size(e)));
            self.store(e, &v.r, &from);
            let l = self.view(&s, *n);
            let sz = self.size(e);
            self.each(&l, |g, i| { let d = g.element(&l, i, sz); g.copy_part(e, &d, &from); });
            let v = self.val(t.clone(), s, 0);
            return Ok(self.temp(v));
        }
        if matches!(t, T::Simd(_, false)) { return self.simd_static(t, m, args, pos); }
        if matches!(t, T::Ast) { return self.ast_static(m, args, pos); }
        if let (T::Ptr, "from_int", [a]) = (&t, m, args) { let v = self.expr_ty(&a.value, &INT)?; return Ok(self.val(T::Ptr, v.r, 0)); }
        if let (T::Ptr, "null", 0) = (&t, m, args.len()) { return Ok(self.val(T::Ptr, "0", 0)); }
        let Some(f) = self.struct_fn(&t, m) else { return err("E101", pos, format!("`{t}` has no function `{m}`")) };
        self.unshared(None, args)?;
        self.run(f, &tyargs, None, args, arena, pos)
    }

    fn method(&mut self, b: &Expr, m: &str, tyargs: Vec<T>, args: &[Arg], amp: bool, arena: Option<Local>, pos: Pos) -> Res<V> {
        // With `&`, the place is computed after the arguments, because they may run code that moves it.
        let l = if amp && root_name(b).is_some() {
            Loc { t: self.type_of_place(b)?, addr: String::new(), reg: 0, root: Root::No, mutable: false, share: Share::No, row: None, life: 0, whole: false, lent: Lent::No }
        } else { self.loc(b)? };
        let mark = |change: bool| -> Res<()> {
            if change && !amp { return err("E104", pos, format!("`{m}` changes its receiver; write `&` in front")); }
            if !change && amp { return err("E104", pos, format!("`{m}` does not change its receiver; remove the `&`")); }
            Ok(())
        };
        let t = l.t.clone();
        if let Some(f) = self.struct_fn(&t, m) {
            let Some(p) = f.fun.params.first().filter(|p| p.name.s == "self") else { return err("E118", pos, format!("`{m}` has no `self`; call it as `{t}.{m}(...)`")) };
            let inout = p.mode == Some(Mode::Inout);
            mark(inout)?;
            let recv = if inout {
                self.unshared(Some(b), args)?;
                let l = self.place_for_change(b)?;
                if let Some(a) = &arena { if has_ptr(self, &l.t) { self.join(l.root, a.reg, pos)?; } }
                self.val(l.t, l.addr, 0)
            } else { self.unshared(None, args)?; self.read(&l) };
            return self.run(f, &tyargs, Some((recv, b)), args, arena, pos);
        }
        if let T::Cap(..) = &t {
            mark(false)?;
            if let ("load" | "store", "::Ffi") = (m, t.caps_id()) { return self.c_memory(m, tyargs, args, pos); }
            let ops = self.cap_ops(&t, pos)?;
            let Some(k) = ops.iter().position(|o| o.0 == m) else { return err("E101", pos, format!("`{t}` has no function `{m}`")) };
            let (_, ps, ret) = ops[k].clone();
            let ps: Vec<(Mode, T)> = ps.into_iter().map(|p| (p.1, p.2)).collect();
            if !fits(args.len(), &ps) { return err("E118", pos, format!("`{m}` takes {} argument(s)", ps.len())); }
            let spawn = matches!(&t, T::Cap(id, _) if &**id == "::Scope");
            if let (true, [a]) = (spawn, args) {
                match &a.value.kind {
                    ExprKind::Lambda(f) => self.task = Some(&**f),
                    ExprKind::Id(n) => self.task_ok = self.local(n)?.is_some_and(|l| l.task),
                    _ => {}
                }
            }
            self.task_uses.clear();
            let xs = self.indirect_args(args, &ps, m, pos)?;
            let rec = self.load(&t, &l.addr);
            if spawn {
                let to = self.origin_of(&t, &rec).concat();
                for (name, from) in std::mem::take(&mut self.task_uses) {
                    for c in from.concat() {
                        self.needs.push((Need::Shared(c), name.clone(), pos));
                        for s in &to { self.needs.push((Need::Outlive(c, *s), name.clone(), pos)); }
                    }
                }
            }
            let env = self.op('l', format!("loadl {rec}"));
            let c = self.add(&rec, 8 + 8 * k);
            let code = self.op('l', format!("loadl {c}"));
            let old = self.arena_on(&arena);
            let r = self.emit_call(&code, Some(&env), &xs, &ret);
            self.arena_off(old);
            return Ok(self.after_call(r, ret, &arena));
        }
        if let T::Caps(_, ts) = &t { return err("E101", pos, format!("`{t}` is a bundle; name the member first, as in `.{}.{m}(...)`", ts[0].cap_name())); }
        if let Some((_, T::Fn(..))) = self.field(&t, m) {
            mark(false)?;
            let e = Expr { pos, kind: ExprKind::Field(Box::new(b.clone()), m.into()) };
            let v = self.expr(&e, &W::Any)?;
            return self.call_value(v, args, arena, pos);
        }
        if let (T::Ptr, "add", [n]) = (&t, m, args) { mark(false)?; let a = self.load(&t, &l.addr); let n = self.expr_ty(&n.value, &INT)?; let r = self.op('l', format!("add {a}, {}", n.r)); return Ok(self.val(T::Ptr, r, 0)); }
        if let (T::Ptr, "is_null", 0) = (&t, m, args.len()) { mark(false)?; let a = self.load(&t, &l.addr); let r = self.flag(format!("ceql {a}, 0")); return Ok(self.val(T::Bool, r, 0)); }
        if matches!(t, T::Ast) { mark(false)?; let a = self.load(&t, &l.addr); return self.ast_method(&a, m, args, pos); }
        let argc = |n: usize| if args.len() == n { Ok(()) } else { err("E118", pos, format!("`{m}` takes {n} argument(s)")) };
        let old = |g: &mut Gen| g.arena_on(&arena);
        let areg = arena.as_ref().map_or(0, |a| a.reg);
        match (&t, m) {
            (T::Int(64, _), "count_ones" | "trailing_zeros" | "leading_zeros") => {
                mark(false)?;
                argc(0)?;
                let v = self.read(&l);
                let r = self.op('l', format!("{} {}", match m { "count_ones" => "popcnt", "trailing_zeros" => "ctz", _ => "clz" }, v.r));
                return Ok(self.val(INT, r, 0));
            }
            (T::Simd(..), _) => {
                mark(false)?;
                if let T::Simd(e, true) = &t { if m == "first" {
                    argc(0)?;
                    // The std has the answer for a list of bits.
                    let t = T::Simd(e.clone(), true);
                    let v = self.read(&l);
                    let b = self.simd_method(v, "bits", &[], pos)?.unwrap();
                    let Some(Decl::Fun(f)) = self.mods[0].decls.get("first_bit").cloned() else { unreachable!("{t}") };
                    let ret = T::union([INT, prim("None").unwrap()]);
                    let sym = self.instance(FnRef { module: 0, own: None, own_vars: vec![], fun: f }, Map::new());
                    let r = self.emit_call(&sym, None, &[(INT, b.r)], &ret);
                    return Ok(self.val(ret, r, 0));
                } }
                let v = self.read(&l);
                if let Some(v) = self.simd_method(v, m, args, pos)? { return Ok(v); }
                return err("E101", pos, format!("`{t}` has no function `{m}`"));
            }
            (T::Array(_, n), "len") => { mark(false)?; argc(0)?; return Ok(self.val(INT, n.to_string(), 0)); }
            (T::Array(e, n), "list") => {
                mark(false)?;
                argc(0)?;
                let from = self.view(&l.addr, *n);
                let (lt, s) = (T::List(e.clone()), self.slot(24));
                let o = old(self);
                self.copy_part(&lt, &s, &from);
                self.arena_off(o);
                let v = self.val(lt, s, areg);
                return Ok(self.temp(v));
            }
            (T::Str | T::List(_) | T::Soa(_), "len") => {
                mark(false)?;
                argc(0)?;
                let p = self.add(&l.addr, 8);
                let r = self.op('l', format!("loadl {p}"));
                return Ok(self.val(INT, r, 0));
            }
            (T::List(e) | T::Soa(e), "push") => {
                mark(true)?;
                argc(1)?;
                let v = self.expr_ty(&args[0].value, e)?;
                let l = self.place_for_change(b)?;
                let o = old(self);
                let v = self.keep(v, l.root, &args[0].value)?;
                if areg > 0 { self.join(l.root, areg, pos)?; }
                if matches!(t, T::Soa(_)) {
                    let fs = self.fields(e);
                    let d = format!("$d{}", self.id());
                    let sizes: Vec<String> = fs.iter().map(|f| format!("l {}", self.size(&f.1))).collect();
                    writeln!(self.out, "data {d} = align 8 {{ {} }}", sizes.join(", ")).unwrap();
                    o!(self, "call $rt_soa_grow(l {}, l {d}, l {})", l.addr, fs.len());
                } else { let n = self.size(e); o!(self, "call $rt_grow(l {}, l {n})", l.addr); }
                self.arena_off(o);
                let np = self.add(&l.addr, 8);
                let n = self.op('l', format!("loadl {np}"));
                if matches!(t, T::Soa(_)) {
                    let row = Loc { t: (**e).clone(), addr: String::new(), reg: 0, root: Root::No, mutable: true, share: Share::No, row: Some((l.addr.clone(), n.clone())), life: 0, whole: false, lent: Lent::No };
                    for (_, t, a, off) in self.row_cells(&row) { let s = self.add(&v.r, off); let x = self.load(&t, &s); self.store(&t, &x, &a); }
                } else {
                    let p = self.op('l', format!("loadl {}", l.addr));
                    let off = self.op('l', format!("mul {n}, {}", self.size(e)));
                    let d = self.op('l', format!("add {p}, {off}"));
                    self.store(e, &v.r, &d);
                }
                let n = self.op('l', format!("add {n}, 1"));
                o!(self, "storel {n}, {np}");
                return Ok(self.unit());
            }
            (T::List(e), "pop" | "get") => {
                mark(m == "pop")?;
                let l = if m == "pop" { argc(0)?; self.place_for_change(b)? } else { argc(1)?; l };
                let np = self.add(&l.addr, 8);
                let n = self.op('l', format!("loadl {np}"));
                let i = if m == "pop" { self.op('l', format!("sub {n}, 1")) } else { self.expr_ty(&args[0].value, &INT)?.r };
                let c = if m == "pop" { self.op('w', format!("cnel {n}, 0")) } else { self.op('w', format!("cultl {i}, {n}")) };
                let (yes, no, end) = (self.label(), self.label(), self.label());
                self.jnz(&c, &yes, &no);
                self.place_label(&yes);
                let (e, none) = ((**e).clone(), prim("None").unwrap());
                let ut = T::union([e.clone(), none]);
                let v = self.branches(vec![
                    (Some(no), Box::new(|g: &mut Gen| {
                        if m == "pop" { o!(g, "storel {i}, {np}"); }
                        let p = g.op('l', format!("loadl {}", l.addr));
                        let off = g.op('l', format!("mul {i}, {}", g.size(&e)));
                        let addr = g.op('l', format!("add {p}, {off}"));
                        if m == "get" { let el = l.part(e.clone(), addr, None); return Ok(g.read(&el)); }
                        // The popped value left the list, so its memory belongs to nothing else.
                        let r = g.load(&e, &addr);
                        let r = if e.agg() { let s = g.slot(g.size(&e)); g.store(&e, &r, &s); s } else { r };
                        g.bring_home(&e, &r, l.root);
                        let v = g.val(e.clone(), r, l.reg);
                        Ok(g.temp(v))
                    })),
                    (None, Box::new(|g: &mut Gen| Ok(g.val(prim("None").unwrap(), "0", 0)))),
                ], &end, &W::Ty(ut), pos)?;
                return Ok(v);
            }
            (T::List(e), "swap") => {
                mark(true)?;
                argc(2)?;
                let (i, j) = (self.expr_ty(&args[0].value, &INT)?, self.expr_ty(&args[1].value, &INT)?);
                let l = self.place_for_change(b)?;
                let (at, n) = (self.at(pos), self.size(e));
                o!(self, "call $rt_list_swap(l {at}, l {}, l {}, l {}, l {n})", l.addr, i.r, j.r);
                return Ok(self.unit());
            }
            (T::List(_) | T::Soa(_), "clear") => {
                mark(true)?;
                argc(0)?;
                let l = self.place_for_change(b)?;
                self.drop_at(&l.t, &l.addr);
                self.list_head(&l.addr, "0", "0");
                return Ok(self.unit());
            }
            _ => {}
        }
        // As with `?`, the first type of a union is the value, and the others say why there is none.
        let (mut tyargs, mut all) = (tyargs, args.to_vec());
        if let T::Union(ts) = &t {
            tyargs = vec![ts[0].clone(), T::union(ts[1..].iter().cloned())];
            if m == "expect" {
                argc(1)?;
                let at = format!("\"{}:{}:{}\"", self.files[pos.file as usize], pos.line, pos.col).replace('\\', "\\\\");
                all.push(Arg { label: Some("at".into()), value: Expr { pos, kind: ExprKind::Str(at) } });
            }
        }
        let args = &all[..];
        let prefix = match &t { T::Union(_) => "union", T::Chan(_) => "chan", T::Str => "str", T::List(_) => "list", _ => return err("E101", pos, format!("`{t}` has no function `{m}`")) };
        let Some(Decl::Fun(f)) = self.mods[0].decls.get(&format!("{prefix}_{m}")).cloned() else { return err("E101", pos, format!("`{t}` has no function `{m}`")) };
        mark(false)?;
        self.unshared(None, args)?;
        let v = self.read(&l);
        self.run(FnRef { module: 0, own: None, own_vars: vec![], fun: f }, &tyargs, Some((v, b)), args, arena, pos)
    }

    #[allow(clippy::too_many_arguments)]
    fn global(&mut self, module: usize, n: &Name, tyargs: Vec<T>, args: &[Arg], want: &Option<T>, arena: Option<Local>, pos: Pos) -> Res<V> {
        if module == 0 && n.s.starts_with("__") { return self.intrinsic(&n.s[2..], tyargs, args, pos); }
        match self.lookup_decl(module, &n.s, n.mark) {
            Some((m, _, Decl::Fun(f))) => { self.unshared(None, args)?; return self.run(FnRef { module: m, own: None, own_vars: vec![], fun: f }, &tyargs, None, args, arena, pos); }
            Some((_, _, Decl::C(f))) => return self.c_call(&n.s, &f, args, arena, pos),
            Some((m, name, Decl::Struct(s))) => return self.construct(m, &name, &s, tyargs, args, want, pos),
            Some((_, _, Decl::Alias(a))) => {
                let t = self.ty(&Ty::Path(n.pos, n.s.clone(), vec![], n.mark), n.pos)?;
                let _ = a;
                let T::Struct(id, targs) = &t else { return err("E100", pos, format!("`{t}` cannot be built with a call")) };
                let (m, Decl::Struct(s)) = self.decl(id) else { unreachable!() };
                return self.construct(m, id.rsplit("::").next().unwrap(), &s, targs.clone(), args, want, pos);
            }
            Some(_) => return err("E100", pos, format!("`{}` cannot be called", n.s)),
            None => {}
        }
        if n.s == "Self" {
            if let Some(t @ T::Struct(..)) = self.env().own { let T::Struct(id, targs) = &t else { unreachable!() }; let (m, Decl::Struct(s)) = self.decl(id) else { unreachable!() }; return self.construct(m, id.rsplit("::").next().unwrap(), &s, targs.clone(), args, want, pos); }
        }
        if let ("fields_of", [t], []) = (n.s.as_str(), &tyargs[..], args) { return self.fields_of(t, pos); }
        self.builtin(n, args, arena, pos)
    }
    // -------------------------------------------------------- C

    fn c_call(&mut self, name: &str, f: &CFun, args: &[Arg], arena: Option<Local>, pos: Pos) -> Res<V> {
        if let Some(a) = arena { return err("E105", pos, format!("C code allocates its own memory, so `in: {}` has no effect here", a.name)); }
        let no = |t: &CTy, what: &str| if let CTy::Other(d, why) = t { err("E132", pos, format!("`{name}` cannot be called from Water: {what} is a `{d}`{why}")) } else { Ok(()) };
        for p in &f.params { no(p, "a parameter")?; }
        no(&f.ret, "its result")?;
        let token = match args.first() { Some(a) => Some(self.expr(&a.value, &W::Any)?.t), None => None };
        if !matches!(&token, Some(T::Cap(id, _)) if &**id == "::Ffi") { return err("E105", pos, format!("C code can do anything, so `{name}` takes `ffi: cap Ffi` as its first argument")); }
        let (args, n) = (&args[1..], f.params.len());
        if args.len() < n || args.len() > n && !f.variadic { return err("E118", pos, format!("`{name}` takes {}{n} argument(s) after `ffi`", if f.variadic { "at least " } else { "" })); }
        let mut xs = vec![];
        let outer = std::mem::take(&mut self.lent_fns);
        let mut capable = false;
        for (i, a) in args.iter().enumerate() {
            if let Some(l) = &a.label { return err("E118", a.value.pos, format!("C parameters have no names in Water; remove `{l}:`")); }
            self.task_uses.clear();
            xs.push(self.c_arg(&a.value, f.params.get(i), &f.home)?);
            capable |= matches!(a.value.kind, ExprKind::Lambda(_)) && !self.task_uses.is_empty();
        }
        // A handler that C can reach must not change a variable that C has the address of.
        if capable { self.unthreadable(args.iter().map(|a| &a.value).filter(|a| matches!(a.kind, ExprKind::Un("&", _))))?; }
        let lent = std::mem::replace(&mut self.lent_fns, outer);
        for (s, site, f) in &lent { o!(self, "call $rt_cb_push(l {s}, l {site}, l {f})"); }
        let v = if c_direct(&f.params, &f.ret, f.variadic) {
            let call = format!("call ${}({})", f.sym, xs.iter().map(|(c, r)| format!("{c} {r}")).collect::<Vec<_>>().join(", "));
            let mut op = |c| self.op(c, call.clone());
            let (t, r) = match &f.ret {
                CTy::Void => { o!(self, "{call}"); (T::Unit, "0".into()) }
                CTy::F32 => (T::F32, op('s')), CTy::F64 => (T::F64, op('d')), CTy::Ptr(..) => (T::Ptr, op('l')), CTy::Int(64, s) => (T::Int(64, *s), op('l')),
                CTy::Bool => { let w = op('w'); (T::Bool, self.op('l', format!("extub {w}"))) }
                // Every smaller integer fits in an Int.
                CTy::Int(b, s) => { let w = op('w'); (INT, self.op('l', format!("ext{}{} {w}", if *s { "s" } else { "u" }, match b { 8 => "b", 16 => "h", _ => "w" }))) }
                _ => unreachable!(),
            };
            self.val(t, r, 0)
        } else {
            let ret = self.c_type(&f.ret, &f.home).unwrap();
            let shim = self.c_shim(f, &xs, &ret);
            let (cells, out) = (self.slot(8 * xs.len()), self.slot(self.size(&ret)));
            for (i, (c, r)) in xs.iter().enumerate() { let a = self.add(&cells, 8 * i); o!(self, "store{c} {r}, {a}"); }
            o!(self, "call ${shim}(l {cells}, l {out})");
            let r = self.load(&ret, &out);
            self.val(if ret.int() && self.size(&ret) < 8 { INT } else { ret }, r, 0)
        };
        for (s, ..) in lent.iter().rev() { o!(self, "call $rt_cb_pop(l {s})"); }
        Ok(v)
    }
    fn c_line(&mut self, l: &str) { writeln!(self.cdefs, "c {l}").unwrap(); }
    /// How C writes a type. Structs are declared again with the same members, so that no header is needed.
    fn c_name(&mut self, t: &T) -> String {
        match t {
            T::Unit => "void".into(), T::Bool => "_Bool".into(), T::F32 => "float".into(), T::F64 => "double".into(), T::Ptr => "void *".into(),
            T::Int(b, s) => format!("{}int{b}_t", if *s { "" } else { "u" }),
            T::Struct(..) => {
                if let Some(n) = self.cnames.get(&t.key()) { return n.clone(); }
                let ms: Vec<String> = self.fields(t).iter().enumerate().map(|(i, (_, t, _))| format!("{} m{i}; ", self.c_name(t))).collect();
                let n = format!("struct t{}", self.cnames.len());
                self.c_line(&format!("{n} {{ {}}};", ms.concat()));
                self.cnames.insert(t.key(), n.clone());
                n
            }
            _ => unreachable!("{t} in C"),
        }
    }
    fn c_head(&mut self) {
        if self.cdefs.is_empty() { for l in ["#include <stdint.h>", "#ifdef __APPLE__", "#define SYM(x) __asm__(\"_\" x)", "#else", "#define SYM(x) __asm__(x)", "#endif"] { self.c_line(l); } }
    }
    /// A C function that calls `f` with arguments from cells of 8 bytes, and stores the result. The C compiler knows how
    /// the platform passes structs, a variable number of arguments, and arguments that do not fit in registers.
    fn c_shim(&mut self, f: &CFun, xs: &[(char, String)], ret: &T) -> String {
        self.c_head();
        let known: Vec<T> = f.params.iter().map(|c| self.c_type(c, &f.home).unwrap()).collect();
        let types: Vec<T> = xs.iter().enumerate().map(|(i, x)| known.get(i).cloned().unwrap_or(if x.0 == 'd' { T::F64 } else { INT })).collect();
        let names: Vec<String> = types.iter().map(|t| self.c_name(t)).collect();
        let r = self.c_name(ret);
        let mut sig = names[..known.len()].join(", ");
        if f.variadic { sig += ", ..."; } else if known.is_empty() { sig = "void".into(); }
        let key = format!("{r} {}({sig}) {}", f.sym, names.join(", "));
        if let Some(n) = self.cnames.get(&key) { return n.clone(); }
        // Not `self.id()`, which any other change of the program moves: this C code stays in a cache.
        let id = self.cnames.len();
        let args: Vec<String> = names.iter().zip(&types).enumerate().map(|(i, (n, t))| if t.agg() { format!("*({n} *)a[{i}]") } else { format!("*({n} *)&a[{i}]") }).collect();
        let call = format!("f{id}({})", args.join(", "));
        self.c_line(&format!("extern {r} f{id}({sig}) SYM(\"{}\");", f.sym));
        self.c_line(&format!("void water_c{id}(int64_t *a, void *r) {{ {}; }}", if matches!(ret, T::Unit) { call } else { format!("*({r} *)r = {call}") }));
        let n = format!("water_c{id}");
        self.cnames.insert(key, n.clone());
        n
    }
    /// Whether a value has the same bytes in C: numbers, addresses and structs of these.
    fn c_plain(&self, t: &T) -> bool {
        match t { T::Int(..) | T::F32 | T::F64 | T::Bool | T::Ptr => true, T::Struct(..) if !t.is_none() => { let f = self.fields(t); !f.is_empty() && f.iter().all(|f| self.c_plain(&f.1)) } _ => false }
    }
    /// Makes sure that an integer fits a C type, and returns its class for a call.
    fn c_int(&mut self, v: &V, to: &T, pos: Pos) -> Res<char> {
        if !v.t.int() { return err("E100", pos, format!("expected an integer, found `{}`", v.t)); }
        if !v.t.same(to) {
            let r = self.wrap(to, v.r.clone());
            let at = self.at(pos);
            let signs = matches!(v.t, T::Int(64, false)) != matches!(to, T::Int(64, false));
            o!(self, "call $rt_fits(l {at}, l {}, l {r}, l {})", v.r, signs as u8);
        }
        Ok(if let T::Int(64, _) = to { 'l' } else { 'w' })
    }
    /// The Water type of something in a C signature.
    fn c_type(&self, c: &CTy, home: &str) -> Option<T> {
        match c { CTy::Void => Some(T::Unit), CTy::Struct(n) => Some(T::Struct(format!("{home}::{n}").into(), vec![])), c => c.water().and_then(prim) }
    }
    /// The address of a C function that calls a Water function. A function that captures something is only there while
    /// the C function that gets it runs.
    fn callback(&mut self, v: &V, sig: &(Vec<CTy>, CTy, bool), home: &str, pos: Pos) -> Res<(char, String)> {
        let T::Fn(ps, ret) = v.t.clone() else { unreachable!() };
        let (cs, cret) = (sig.0.iter().map(|c| self.c_type(c, home)).collect::<Option<Vec<T>>>(), self.c_type(&sig.1, home));
        let (Some(cs), Some(cret), false) = (cs, cret, sig.2) else { return err("E132", pos, "this C function pointer has a type that Water cannot offer") };
        let token = matches!(ps.first(), Some((_, T::Cap(id, _))) if &**id == "::Ffi");
        // An `Int` can hold every C integer up to 32 bits.
        let fits = |c: &T, w: &T| c.same(w) || matches!((c, w), (T::Int(b, _), T::Int(64, true)) if *b < 64);
        let own = &ps[token as usize..];
        let ok = own.len() == cs.len() && own.iter().zip(&cs).all(|((m, w), c)| *m == Mode::Let && fits(c, w)) && (cret.same(&ret) || cret.int() && ret.int());
        if !ok { let want = T::Fn(cs.iter().map(|t| (Mode::Let, t.clone())).collect(), Rc::new(cret)); return err("E100", pos, format!("C needs `{want}` here, found `{}`; the function may also take `cap Ffi` first", v.t)); }
        let ffi = if token { Some(self.native_cap(&ps[0].1, pos)?) } else { None };
        let (site, code) = (self.id(), self.code.get(&v.r).cloned());
        let fx = self.new_fx(T::Unit, Env::default(), Outer::None);
        self.fs.push(fx);
        let at = self.at(pos);
        let (mut params, mut xs) = (vec![], vec![]);
        if let Some(f) = ffi { xs.push((ps[0].1.clone(), f)); }
        let direct = c_direct(&sig.0, &sig.1, false);
        for (i, (c, (_, w))) in cs.iter().zip(own).enumerate() {
            if !direct {
                let a = self.add("%a", 8 * i);
                let r = if c.agg() { self.op('l', format!("loadl {a}")) } else { self.load(c, &a) };
                xs.push((w.clone(), r));
                continue;
            }
            let p = format!("%p{}", self.id());
            // C leaves the upper bits of a small integer open.
            let ext = match c { T::Int(8, true) => "extsb", T::Int(8, _) | T::Bool => "extub", T::Int(16, true) => "extsh", T::Int(16, _) => "extuh", T::Int(32, true) => "extsw", T::Int(32, _) => "extuw", _ => "" };
            params.push(format!("{} {p}", if ext.is_empty() { c.class() } else { 'w' }));
            xs.push((w.clone(), if ext.is_empty() { p } else { self.op('l', format!("{ext} {p}")) }));
        }
        let (f, env) = match code {
            Some(f) => (f, "0".into()),
            None => {
                let v = self.op('l', format!("call $rt_cb_find(l {site}, l {at})"));
                let f = self.op('l', format!("loadl {v}"));
                let e = self.add(&v, 8);
                (f, self.op('l', format!("loadl {e}")))
            }
        };
        let old = self.op('l', "call $rt_arena_set(l 0)".into());
        let r = self.emit_call(&f, Some(&env), &xs, &ret);
        o!(self, "call $rt_arena_set(l {old})");
        if ret.int() { let v = self.val((*ret).clone(), r.clone(), 0); self.c_int(&v, &cret, pos)?; }
        let class = match &cret { _ if !direct => String::new(), T::Unit => String::new(), T::Int(64, _) | T::Ptr => "l ".into(), T::Int(..) | T::Bool => "w ".into(), t => format!("{} ", t.class()) };
        if class.is_empty() { if !matches!(cret, T::Unit) { self.store(&cret, &r, "%r"); } o!(self, "ret"); } else { o!(self, "ret {r}"); }
        let fx = self.fs.pop().unwrap();
        let sig = if direct { params.join(", ") } else { "l %a, l %r".into() };
        write!(self.out, "{}function {class}$callback{site}({sig}) {{\n@start\n{}{}}}\n", if direct { "" } else { "export " }, fx.allocs, fx.body).unwrap();
        if !self.code.contains_key(&v.r) { let s = self.slot(24); self.lent_fns.push((s, site, v.r.clone())); }
        if direct { return Ok(('l', format!("$callback{site}"))); }
        // C calls this function, which puts the arguments into cells.
        self.c_head();
        let names: Vec<String> = cs.iter().map(|t| self.c_name(t)).collect();
        let r = self.c_name(&cret);
        let ps: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{n} p{i}")).collect();
        let cells: Vec<String> = cs.iter().zip(&names).enumerate().map(|(i, (t, n))| if t.agg() { format!("a[{i}] = (int64_t)&p{i}; ") } else { format!("*({n} *)&a[{i}] = p{i}; ") }).collect();
        let (var, ret) = if matches!(cret, T::Unit) { (String::new(), "") } else { (format!("{r} r; "), " return r;") };
        self.c_line(&format!("extern void callback{site}(int64_t *, void *);"));
        self.c_line(&format!("{r} water_cb{site}({}) {{ int64_t a[{}]; {var}{}callback{site}(a, {});{ret} }}", if ps.is_empty() { "void".into() } else { ps.join(", ") }, cs.len().max(1), cells.concat(), if var.is_empty() { "0" } else { "&r" }));
        Ok(('l', format!("$water_cb{site}")))
    }
    /// One argument, with its class. Without `t` it belongs to the `...` part. A struct is an address here.
    fn c_arg(&mut self, e: &Expr, t: Option<&CTy>, home: &str) -> Res<(char, String)> {
        let any = CTy::Ptr(Box::new(CTy::Void), true);
        let t = match t {
            Some(t) => t,
            None => {
                if !matches!(e.kind, ExprKind::Un("&", _)) {
                    let v = self.expr(e, &W::Any)?;
                    match v.t {
                        T::Int(..) | T::Bool | T::Char => return Ok(('l', v.r)),
                        T::F64 => return Ok(('d', v.r)),
                        T::F32 => { let r = self.op('d', format!("exts {}", v.r)); return Ok(('d', r)); }
                        _ => return self.c_pointer(v, e, &CTy::Void, true, home),
                    }
                }
                &any
            }
        };
        match t {
            CTy::Ptr(to, konst) => {
                let ExprKind::Un("&", p) = &e.kind else {
                    // C can only call a function that captures something during this call, so it may use capabilities from outside.
                    if let (ExprKind::Lambda(f), CTy::Fun(_)) = (&e.kind, &**to) { self.task = Some(&**f); }
                    let v = self.expr(e, &W::Any)?;
                    return match (&v.t, &**to) { (T::Fn(..), CTy::Fun(sig)) => self.callback(&v, sig, home, e.pos), _ => self.c_pointer(v, e, to, *konst, home) };
                };
                let l = self.place_for_change(p)?;
                let (item, list) = if let T::List(i) = &l.t { ((**i).clone(), true) } else if let T::Array(i, _) = &l.t { ((**i).clone(), false) } else { (l.t.clone(), false) };
                if !self.c_same(&item, to, home) { return err("E100", e.pos, format!("this C pointer needs {}, not `{}`", self.c_wants(to), l.t)); }
                let r = if list { self.op('l', format!("loadl {}", l.addr)) } else { l.addr };
                Ok(('l', r))
            }
            CTy::Int(b, s) => {
                let to = T::Int(*b, *s);
                let v = self.expr(e, &if is_lit(e) { W::Ty(to.clone()) } else { W::Any })?;
                let class = self.c_int(&v, &to, e.pos)?;
                Ok((class, v.r))
            }
            CTy::Struct(n) => {
                let to = T::Struct(format!("{home}::{n}").into(), vec![]);
                let v = self.expr(e, &W::Any)?;
                if !self.c_twin(&v.t, &to) { return err("E100", e.pos, format!("expected `{to}`, found `{}`", v.t)); }
                Ok(('l', v.r))
            }
            _ => {
                let (to, class) = match t { CTy::Bool => (T::Bool, 'w'), CTy::F32 => (T::F32, 's'), _ => (T::F64, 'd') };
                let v = self.expr_ty(e, &to)?;
                Ok((class, v.r))
            }
        }
    }
    /// A value for a pointer parameter. C gets a copy of a string, with a zero at the end. The
    /// copy lives until the block around the call ends, because C may keep it or return an address inside it.
    fn c_pointer(&mut self, v: V, e: &Expr, to: &CTy, konst: bool, home: &str) -> Res<(char, String)> {
        let text = matches!(to, CTy::Void | CTy::Int(8, _));
        let r = match &v.t {
            T::Ptr => v.r,
            t if t.is_none() => "0".into(),
            T::Str if text => match &e.kind {
                ExprKind::Str(s) if konst && !unescape(s).contains('\0') => { let s = format!("{}\0", unescape(s)); self.text(s.as_bytes()) }
                _ => {
                    let at = self.at(e.pos);
                    let pool = self.fx().cleanups.iter().rev().find_map(|c| if let Held::CText(s) = &c.held { Some(s.clone()) } else { None }).unwrap();
                    let known = pool.borrow().clone();
                    let slot = match known { Some(s) => s, None => { let s = self.slot(8); writeln!(self.fx().allocs, "\tstorel 0, {s}").unwrap(); *pool.borrow_mut() = Some(s.clone()); s } };
                    self.op('l', format!("call $rt_c_str(l {slot}, l {at}, l {})", v.r))
                }
            },
            T::List(i) if self.c_same(i, to, home) => {
                if !konst { return err("E104", e.pos, "this C function may change the list; pass a variable with `&`"); }
                self.op('l', format!("loadl {}", v.r))
            }
            T::Fn(..) => return err("E132", e.pos, "this parameter is not a function pointer in the C header"),
            t => return err("E100", e.pos, format!("this C pointer needs {}, not `{t}`", self.c_wants(to))),
        };
        Ok(('l', r))
    }
    /// Whether `t` has the memory layout of what a C pointer points to.
    fn c_same(&self, t: &T, to: &CTy, home: &str) -> bool {
        match (t, to) {
            (T::Struct(..), CTy::Struct(n)) => self.c_twin(t, &T::Struct(format!("{home}::{n}").into(), vec![])),
            (T::Struct(id, _), CTy::Void) => id.starts_with('#'),
            (T::Int(8, _), CTy::Int(8, _)) => true,
            (T::Int(..) | T::F32 | T::F64 | T::Bool | T::Ptr, CTy::Void) => true,
            _ => to.water().and_then(prim).is_some_and(|w| w.same(t)),
        }
    }
    /// The same struct, perhaps from another header that includes the same declaration.
    fn c_twin(&self, a: &T, b: &T) -> bool {
        let (T::Struct(x, _), T::Struct(y, _)) = (a, b) else { return a.same(b) };
        if a.same(b) { return true; }
        let (f, g) = (self.fields(a), self.fields(b));
        x.starts_with('#') && y.starts_with('#') && short(x) == short(y) && f.len() == g.len() && f.iter().zip(&g).all(|(f, g)| f.0 == g.0 && self.c_twin(&f.1, &g.1))
    }
    fn c_wants(&self, to: &CTy) -> String {
        match to { CTy::Void => "a `CPtr`, `None`, a `Str`, or `&` of a number or list of numbers".into(), CTy::Int(8, _) => "a `CPtr`, `None`, a `Str`, or `&` of a list of bytes".into(), CTy::Fun(_) => "a function, a `CPtr` or `None`".into(), CTy::Struct(w) => format!("a `CPtr`, `None`, or `&` of a `{w}` or `[{w}]`"), t => match t.water() { Some(w) => format!("a `CPtr`, `None`, or `&` of a `{w}` or `[{w}]`"), None => "a `CPtr` or `None`".into() } }
    }

    /// `ffi.load<T>(p)` and `ffi.store(p, value)`
    fn c_memory(&mut self, m: &str, tyargs: Vec<T>, args: &[Arg], pos: Pos) -> Res<V> {
        let (p, v) = match (m, &tyargs[..], args) {
            ("load", [_], [p]) => (p, None),
            ("load", ..) => return err("E118", pos, "write `ffi.load<Type>(pointer)`"),
            (_, [], [p, v]) => (p, Some(self.expr(&v.value, &W::Any)?)),
            _ => return err("E118", pos, "write `ffi.store(pointer, value)`"),
        };
        let t = v.as_ref().map_or_else(|| tyargs[0].clone(), |v| v.t.clone());
        if !self.c_plain(&t) { return err("E100", pos, format!("only numbers, `Bool`, `CPtr` and structs of these have the same form in C, not `{t}`")); }
        let (p, at) = (self.expr_ty(&p.value, &T::Ptr)?, self.at(pos));
        o!(self, "call $rt_null(l {at}, l {})", p.r);
        if let Some(v) = v { self.store(&t, &v.r, &p.r); return Ok(self.unit()); }
        let r = self.load(&t, &p.r);
        let r = if t.agg() { let s = self.slot(self.size(&t)); self.store(&t, &r, &s); s } else { r };
        Ok(self.val(t, r, 0))
    }
    fn intrinsic(&mut self, name: &str, tyargs: Vec<T>, args: &[Arg], _pos: Pos) -> Res<V> {
        let ret = tyargs[0].clone();
        if let ("chan_send", [ch, x, wait]) = (name, args) {
            let ch = self.expr(&ch.value, &W::Any)?;
            let v = self.expr_ty(&x.value, &ret)?;
            let v = self.consume(v, &x.value)?;
            self.take(&v);
            let wait = self.expr_ty(&wait.value, &T::Bool)?;
            let s = self.slot(self.size(&ret));
            self.store(&ret, &v.r, &s);
            // The channel may outlive any arena.
            let old = self.op('l', "call $rt_arena_set(l 0)".into());
            self.leave_arena(&ret, &s);
            o!(self, "call $rt_arena_set(l {old})");
            let r = self.op('l', format!("call $rt_chan_send(l {}, l {s}, l {})", ch.r, wait.r));
            let (sent, kept) = (self.label(), self.label());
            self.jnz(&r, &kept, &sent);
            self.place_label(&kept);
            self.drop_at(&ret, &s);
            self.jmp(&sent);
            self.place_label(&sent);
            return Ok(self.val(INT, r, 0));
        }
        if let ("chan_recv", [ch, wait]) = (name, args) {
            let ch = self.expr(&ch.value, &W::Any)?;
            let wait = self.expr_ty(&wait.value, &T::Bool)?;
            let s = self.slot(self.size(&ret));
            o!(self, "call $rt_chan_recv(l {}, l {s}, l {})", ch.r, wait.r);
            let r = self.load(&ret, &s);
            let v = self.val(ret, r, 0);
            return Ok(self.temp(v));
        }
        if let ("replace", [place, new]) = (name, args) {
            let ExprKind::Un("&", p) = &place.value.kind else { unreachable!() };
            let v = self.expr_ty(&new.value, &ret)?;
            let v = self.consume(v, &new.value)?;
            self.take(&v);
            let l = self.place_for_change(p)?;
            let old = self.load(&ret, &l.addr);
            let old = if ret.agg() { let s = self.slot(self.size(&ret)); self.store(&ret, &old, &s); s } else { old };
            self.store(&ret, &v.r, &l.addr);
            self.bring_home(&ret, &old, l.root);
            let v = self.val(ret, old, 0);
            return Ok(self.temp(v));
        }
        if let ("hash", [h, x]) = (name, args) {
            let (h, x) = (self.expr(&h.value, &W::Any)?, self.expr(&x.value, &W::Any)?);
            let r = self.hash_part(&x.t, &x.r, &h.r);
            return Ok(self.val(ret, r, 0));
        }
        let mut xs = vec![];
        for a in args {
            if let ExprKind::Un("&", p) = &a.value.kind { let l = self.place_for_change(p)?; xs.push((T::Arena, l.addr)); continue; } let v = self.expr(&a.value, &W::Any)?; xs.push((v.t, v.r)); }
        let r = self.emit_call(&format!("$rt_{name}"), None, &xs, &ret);
        let v = self.val(ret, r, 0);
        Ok(self.temp(v))
    }
    #[allow(clippy::too_many_arguments)]
    fn construct(&mut self, m: usize, name: &str, s: &Rc<(Vec<Name>, Vec<Field>, HashMap<String, Rc<Fun>>)>, tyargs: Vec<T>, args: &[Arg], want: &Option<T>, pos: Pos) -> Res<V> {
        let id: Rc<str> = format!("{}::{name}", self.mods[m].name).into();
        let names: Vec<String> = s.0.iter().map(|n| n.s.clone()).collect();
        let mut map = Map::new();
        if !tyargs.is_empty() { map = names.iter().cloned().zip(tyargs).collect(); }
        else if let Some(T::Struct(_, a)) = want.as_ref().and_then(|t| t.members().into_iter().find(|t| matches!(t, T::Struct(i, _) if *i == id))) { map = names.iter().cloned().zip(a).collect(); }
        for a in args {
            let Some(l) = &a.label else { return err("E118", a.value.pos, format!("`{name}` is a struct; label its values, as in `{name}({}: ...)`", s.1.first().map_or("field", |f| &f.name.s))) };
            if !s.1.iter().any(|f| f.name.s == *l) { return err("E101", a.value.pos, format!("`{name}` has no field `{l}`")); }
            if args.iter().filter(|b| b.label == a.label).count() > 1 { return err("E118", a.value.pos, format!("`{l}` is given twice")); }
        }
        // Evaluate in written order, then lay out in field order.
        let mut vals: HashMap<String, (V, &Expr)> = HashMap::new();
        for a in args {
            let f = s.1.iter().find(|f| Some(&f.name.s) == a.label.as_ref()).unwrap();
            let env = Env { module: m, tvars: Rc::new(map.clone()), own: None };
            let v = if mentions_var(&f.ty, &names, &map) { self.expr(&a.value, &W::Any)? } else { let t = self.ty_in(&f.ty, &env, a.value.pos)?; self.expr_ty(&a.value, &t)? };
            self.unify(&f.ty, &v.t, &names, &mut map, m);
            vals.insert(f.name.s.clone(), (v, &a.value));
        }
        if let Some(n) = names.iter().find(|n| !map.contains_key(*n)) { return err("E113", pos, format!("cannot tell what `{n}` is; write `{name}<...>(...)`")); }
        let t = T::Struct(id, names.iter().map(|n| map[n].clone()).collect());
        self.check_type(&t, pos)?;
        let slot = self.slot(self.size(&t));
        let mut reg = 0;
        for (fname, ft, default) in self.fields(&t) {
            let v = match (vals.remove(&fname), default) {
                (Some((v, e)), _) => { let v = self.conv(v, &ft, pos)?; self.own_of(v, e) }
                (None, Some(d)) => self.constant(m, &Rc::new((None, d)), Some(&ft))?,
                (None, None) => return err("E118", pos, format!("missing field `{fname}`")),
            };
            let v = self.conv(v, &ft, pos)?;
            let v = self.own(v);
            self.take(&v);
            reg = reg.max(v.reg);
            let a = self.add(&slot, self.field(&t, &fname).unwrap().0);
            self.store(&ft, &v.r, &a);
        }
        let v = self.val(t, slot, reg);
        Ok(self.temp(v))
    }

    fn show(&mut self, v: &V, quoted: bool) {
        match &v.t {
            T::Str if !quoted => o!(self, "call $rt_show_str(l {})", v.r),
            T::Char if !quoted => o!(self, "call $rt_show_char(l {})", v.r),
            _ => self.show_inner(&v.t, &v.r),
        }
    }
    fn show_inner(&mut self, t: &T, r: &str) {
        let f = match t {
            T::Int(_, true) => "int", T::Int(..) => "uint", T::Bool => "bool", T::Char => "charq", T::Str => "strq", T::Ast => "ast", T::Ptr => "ptr",
            T::F64 => { o!(self, "call $rt_show_f64(d {r})"); return; }
            T::F32 => { let d = self.op('d', format!("exts {r}")); o!(self, "call $rt_show_f32(d {d})"); return; }
            T::Unit | T::Never => return self.show_lit("()"),
            T::Fn(..) | T::Cap(..) | T::Caps(..) | T::Chan(_) | T::Arena => return self.show_lit(&format!("<{t}>")),
            _ => { let h = self.helper("show", t); o!(self, "call {h}(l {r})"); return; }
        };
        o!(self, "call $rt_show_{f}(l {r})");
    }
    fn show_lit(&mut self, s: &str) { let d = self.text(s.as_bytes()); o!(self, "call $rt_show_lit(l {d})"); }

    fn builtin(&mut self, n: &Name, args: &[Arg], arena: Option<Local>, pos: Pos) -> Res<V> {
        let argc = |k: usize| if args.len() == k { Ok(()) } else { err("E118", pos, format!("`{}` takes {k} argument(s)", n.s)) };
        match n.s.as_str() {
            "str" => {
                if args.is_empty() { return err("E118", pos, "`str` needs a value"); }
                let vs = args.iter().map(|a| self.expr(&a.value, &W::Any)).collect::<Res<Vec<_>>>()?;
                o!(self, "call $rt_show_begin()");
                for (i, v) in vs.iter().enumerate() { if i > 0 { self.show_lit(" "); } self.show(v, false); }
                let s = self.slot(24);
                let old = self.arena_on(&arena);
                o!(self, "call $rt_show_end(l {s})");
                self.arena_off(old);
                let v = self.val(T::Str, s, arena.map_or(0, |a| a.reg));
                Ok(self.temp(v))
            }
            // The one hole in "no `cap` means pure", so it must not reach a release build.
            "dbg" => {
                argc(1)?;
                if self.release { return err("E124", pos, "`dbg` is for debugging and does not work in a release build"); }
                let v = self.expr(&args[0].value, &W::Any)?;
                if matches!(v.t, T::Never) { return Ok(v); }
                o!(self, "call $rt_show_begin()");
                self.show_lit(&format!("{}:{}: ", self.files[pos.file as usize].clone(), pos.line));
                self.show(&v, true);
                o!(self, "call $rt_show_eprint()");
                Ok(v)
            }
            "print" => err("E105", n.pos, "printing needs a capability: take `io: cap Io` and call `io.print(...)`; for debugging, use `dbg(x)`"),
            "panic" => {
                argc(1)?;
                let v = self.expr_ty(&args[0].value, &T::Str)?;
                let at = self.at(pos);
                o!(self, "call $rt_panic(l {at}, l {})", v.r);
                o!(self, "hlt");
                self.die();
                Ok(self.never())
            }
            "assert" => {
                argc(1)?;
                let a = &args[0].value;
                let (ok, bad) = (self.label(), self.label());
                // Show both sides when a comparison fails.
                let sides = if let ExprKind::Bin(o, x, y) = &a.kind { if matches!(o.as_str(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
                    self.parts([&**x, &**y])?;
                    let (vx, vy) = if is_lit(x) && !is_lit(y) { let vy = self.expr(y, &W::Any)?; (self.expr(x, &W::Ty(vy.t.clone()))?, vy) } else { let vx = self.expr(x, &W::Any)?; let t = vx.t.clone(); (vx, self.expr(y, &W::Ty(t))?) };
                    let (vx, vy) = if matches!(vx.t, T::Union(_)) { let t = vx.t.clone(); (vx, self.conv(vy, &t, a.pos)?) } else { let t = vy.t.clone(); (self.conv(vx, &t, a.pos)?, vy) };
                    let c = self.compare(o, &vx, &vy, a.pos)?;
                    self.jnz(&c.r, &ok, &bad);
                    self.fx().multi.pop();
                    Some((o.clone(), vx, vy))
                } else { None } } else { None };
                if sides.is_none() { let c = self.expr_ty(a, &T::Bool)?; self.jnz(&c.r, &ok, &bad); }
                self.place_label(&bad);
                o!(self, "call $rt_show_begin()");
                self.show_lit("assertion failed");
                if let Some((o, x, y)) = sides { self.show_lit(": "); self.show(&x, true); self.show_lit(&format!(" {o} ")); self.show(&y, true); }
                let at = self.at(pos);
                o!(self, "call $rt_show_fail(l {at})");
                o!(self, "hlt");
                self.place_label(&ok);
                Ok(self.unit())
            }
            name => {
                let Some(t) = prim(name).filter(|t| t.int() || t.float() || matches!(t, T::Char)) else { return err("E101", n.pos, format!("no function named `{name}`")) };
                argc(1)?;
                let v = self.expr(&args[0].value, &W::Any)?;
                let r = match (&v.t, &t) {
                    (T::Int(..) | T::Bool | T::Char, T::Int(..)) => self.wrap(&t, v.r),
                    (T::Int(..), T::Char) => self.op('l', format!("extuw {}", v.r)),
                    (T::Int(_, s), f) if f.float() => self.op(t.class(), format!("{}ltof {}", if *s { "s" } else { "u" }, v.r)),
                    (f, T::Int(b, s)) if f.float() => { let r = self.op('l', format!("{}to{}i {}", f.class(), if *b == 64 && !s { "u" } else { "s" }, v.r)); self.wrap(&t, r) }
                    (T::F32, T::F64) => self.op('d', format!("exts {}", v.r)),
                    (T::F64, T::F32) => self.op('s', format!("truncd {}", v.r)),
                    (a, b) if a.same(b) => v.r,
                    (a, _) => return err("E100", pos, format!("cannot turn `{a}` into `{t}`")),
                };
                Ok(self.val(t, r, 0))
            }
        }
    }

    // -------------------------------------------------------- generated helpers

    /// For each element of the list at `l`: runs `f` with the index.
    fn each(&mut self, l: &str, f: impl FnOnce(&mut Gen, &str)) {
        let k = self.slot(8);
        o!(self, "storel 0, {k}");
        let (top, body, end) = (self.label(), self.label(), self.label());
        self.jmp(&top);
        self.place_label(&top);
        let i = self.op('l', format!("loadl {k}"));
        let np = self.add(l, 8);
        let n = self.op('l', format!("loadl {np}"));
        let c = self.op('w', format!("cultl {i}, {n}"));
        self.jnz(&c, &body, &end);
        self.place_label(&body);
        f(self, &i);
        let i = self.op('l', format!("add {i}, 1"));
        o!(self, "storel {i}, {k}");
        self.jmp(&top);
        self.place_label(&end);
    }
    fn element(&mut self, l: &str, i: &str, sz: usize) -> String {
        let p = self.op('l', format!("loadl {l}"));
        let off = self.op('l', format!("mul {i}, {sz}"));
        self.op('l', format!("add {p}, {off}"))
    }
    fn row(&mut self, t: &T, l: &str, i: &str) -> V {
        let loc = Loc { t: t.clone(), addr: String::new(), reg: 0, root: Root::No, mutable: false, share: Share::No, row: Some((l.into(), i.into())), life: 0, whole: false, lent: Lent::No };
        self.read(&loc)
    }
    /// Copies the value at `s` to `d`, with its own heap memory.
    fn copy_part(&mut self, t: &T, d: &str, s: &str) {
        match t {
            T::Str => o!(self, "call $rt_str_copy(l {d}, l {s})"),
            T::Fn(..) => o!(self, "call $rt_fn_copy(l {d}, l {s})"),
            T::Chan(_) => o!(self, "call $rt_chan_copy(l {d}, l {s})"),
            _ if has_heap(self, t) => { let h = self.helper("copy", t); o!(self, "call {h}(l {d}, l {s})"); }
            _ => { let v = self.load(t, s); self.store(t, &v, d); }
        }
    }
    fn leave_arena(&mut self, t: &T, a: &str) {
        if !has_heap(self, t) || matches!(t, T::Chan(_)) { return; }
        let f = match t { T::Str => "$rt_str_leave".into(), T::Fn(..) => "$rt_fn_leave".into(), _ => self.helper("leave", t) };
        o!(self, "call {f}(l {a})");
    }
    /// A value at `a` left a place that belongs to `root`. The function that owns the place may keep it in an arena, which this
    /// function knows nothing about, so the value must not stay there.
    fn bring_home(&mut self, t: &T, a: &str, root: Root) {
        if root != Root::Ext || !has_heap(self, t) || matches!(t, T::Chan(_)) { return; }
        let old = self.op('l', "call $rt_arena_set(l 0)".into());
        self.leave_arena(t, a);
        o!(self, "call $rt_arena_set(l {old})");
    }
    /// Visits every cell of an SoA row that may own heap memory.
    fn heap_cells(&mut self, e: &T, l: &str, i: &str) -> Vec<(T, String)> {
        let loc = Loc { t: e.clone(), addr: String::new(), reg: 0, root: Root::No, mutable: false, share: Share::No, row: Some((l.into(), i.into())), life: 0, whole: false, lent: Lent::No };
        self.row_cells(&loc).into_iter().filter(|c| has_heap(self, &c.1)).map(|c| (c.1, c.2)).collect()
    }
    fn helper_body(&mut self, sym: &str, kind: &'static str, t: &T) {
        let fx = self.new_fx(T::Unit, Env::default(), Outer::None);
        self.fs.push(fx);
        match kind {
            "copy" => {
                match t {
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let (d, s) = (self.add("%d", off), self.add("%s", off)); self.copy_part(&f, &d, &s); },
                    T::Union(ts) => self.per_member(ts, "%s", |g, m| {
                        o!(g, "storel {}, %d", g.tag(m));
                        let (d, s) = (g.add("%d", 8), g.add("%s", 8));
                        g.copy_part(m, &d, &s);
                    }),
                    T::Array(e, n) => {
                        let (sz, d, s) = (self.size(e), self.view("%d", *n), self.view("%s", *n));
                        self.each(&d, |g, i| { let (d, s) = (g.element(&d, i, sz), g.element(&s, i, sz)); g.copy_part(e, &d, &s); });
                    }
                    T::List(e) => {
                        let sz = self.size(e);
                        o!(self, "call $rt_list_dup(l %d, l %s, l {sz})");
                        if has_heap(self, e) { self.each("%d", |g, i| { let (d, s) = (g.element("%d", i, sz), g.element("%s", i, sz)); g.copy_part(e, &d, &s); }); }
                    }
                    T::Soa(e) => {
                        let total: usize = self.fields(e).iter().map(|f| self.size(&f.1)).sum();
                        o!(self, "call $rt_soa_dup(l %d, l %s, l {total})");
                        if has_heap(self, e) { self.each("%d", |g, i| {
                            let (d, s) = (g.heap_cells(e, "%d", i), g.heap_cells(e, "%s", i));
                            for (d, s) in d.iter().zip(&s) { g.copy_part(&d.0, &d.1, &s.1); }
                        }); }
                    }
                    _ => unreachable!("{t} is never copied"),
                }
                o!(self, "ret");
                self.finish(sym, "l %d, l %s", &T::Unit);
            }
            // Moves everything that an owned value holds in an arena to the heap.
            "leave" => {
                match t {
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let a = self.add("%a", off); self.leave_arena(&f, &a); },
                    T::Union(ts) => { let ts: Vec<T> = ts.iter().filter(|t| has_heap(self, t)).cloned().collect(); self.per_member(&ts, "%a", |g, m| { let a = g.add("%a", 8); g.leave_arena(m, &a); }); }
                    T::Array(e, n) => { let (sz, a) = (self.size(e), self.view("%a", *n)); self.each(&a, |g, i| { let p = g.element(&a, i, sz); g.leave_arena(e, &p); }); }
                    T::List(e) => {
                        let sz = self.size(e);
                        o!(self, "call $rt_list_leave(l %a, l {sz})");
                        if has_heap(self, e) { self.each("%a", |g, i| { let a = g.element("%a", i, sz); g.leave_arena(e, &a); }); }
                    }
                    T::Soa(e) => {
                        let total: usize = self.fields(e).iter().map(|f| self.size(&f.1)).sum();
                        o!(self, "call $rt_soa_leave(l %a, l {total})");
                        if has_heap(self, e) { self.each("%a", |g, i| for (t, a) in g.heap_cells(e, "%a", i) { g.leave_arena(&t, &a); }); }
                    }
                    _ => unreachable!(),
                }
                o!(self, "ret");
                self.finish(sym, "l %a", &T::Unit);
            }
            // Zeroed memory is a value of any type that owns nothing.
            "drop" => {
                match t {
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { if has_heap(self, &f) { let a = self.add("%a", off); self.drop_at(&f, &a); } },
                    T::Union(ts) => { let ts: Vec<T> = ts.iter().filter(|t| has_heap(self, t)).cloned().collect(); self.per_member(&ts, "%a", |g, m| { let a = g.add("%a", 8); g.drop_at(m, &a); }); }
                    T::List(e) | T::Soa(e) => {
                        let sz = self.size(e);
                        if has_heap(self, e) { self.each("%a", |g, i| if matches!(t, T::Soa(_)) { for (t, a) in g.heap_cells(e, "%a", i) { g.drop_at(&t, &a); } } else { let a = g.element("%a", i, sz); g.drop_at(e, &a); }); }
                        o!(self, "call $rt_list_drop(l %a)");
                    }
                    T::Array(e, n) => { let (sz, a) = (self.size(e), self.view("%a", *n)); self.each(&a, |g, i| { let p = g.element(&a, i, sz); g.drop_at(e, &p); }); }
                    T::Str => o!(self, "call $rt_str_drop(l %a)"),
                    T::Chan(_) => o!(self, "call $rt_chan_drop(l %a)"),
                    T::Fn(..) => o!(self, "call $rt_fn_drop(l %a)"),
                    _ => unreachable!(),
                }
                o!(self, "ret");
                self.finish(sym, "l %a", &T::Unit);
            }
            "eq" => {
                let no = self.label();
                match t {
                    T::Str => { let r = self.op('l', "call $rt_str_eq(l %a, l %b)".into()); o!(self, "ret {r}"); self.die(); }
                    T::Struct(..) if map_types(t).is_some() => { let r = self.map_call(t, "same", &["%a".into(), "%b".into()]); o!(self, "ret {r}"); self.die(); }
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let (a, b) = (self.add("%a", off), self.add("%b", off)); self.eq_part(&f, &a, &b, &no); },
                    T::Union(ts) => {
                        let (x, y) = (self.op('l', "loadl %a".into()), self.op('l', "loadl %b".into()));
                        let c = self.op('w', format!("ceql {x}, {y}"));
                        let ok = self.label();
                        self.jnz(&c, &ok, &no);
                        self.place_label(&ok);
                        self.per_member(ts, "%a", |g, m| { let (a, b) = (g.add("%a", 8), g.add("%b", 8)); g.eq_part(m, &a, &b, &no); });
                    }
                    T::Simd(..) => {
                        let (x, y) = (self.val(t.clone(), "%a", 0), self.val(t.clone(), "%b", 0));
                        let (r, yes) = (self.all_equal(&x, &y), self.label());
                        self.jnz(&r, &yes, &no);
                        self.place_label(&yes);
                    }
                    T::Array(e, n) => { let (sz, a, b) = (self.size(e), self.view("%a", *n), self.view("%b", *n)); self.each(&a, |g, i| { let (a, b) = (g.element(&a, i, sz), g.element(&b, i, sz)); g.eq_part(e, &a, &b, &no); }); }
                    T::List(e) | T::Soa(e) => {
                        let (np, mp) = (self.add("%a", 8), self.add("%b", 8));
                        let (n, m) = (self.op('l', format!("loadl {np}")), self.op('l', format!("loadl {mp}")));
                        let c = self.op('w', format!("ceql {n}, {m}"));
                        let ok = self.label();
                        self.jnz(&c, &ok, &no);
                        self.place_label(&ok);
                        let sz = self.size(e);
                        self.each("%a", |g, i| {
                            let (a, b) = if matches!(t, T::Soa(_)) { (g.row(e, "%a", i).r, g.row(e, "%b", i).r) } else { (g.element("%a", i, sz), g.element("%b", i, sz)) };
                            g.eq_part(e, &a, &b, &no);
                        });
                    }
                    _ => {}
                }
                o!(self, "ret 1");
                self.place_label(&no);
                o!(self, "ret 0");
                self.finish(sym, "l %a, l %b", &T::Bool);
            }
            "hash" => {
                let h = self.slot(8);
                o!(self, "storel %h, {h}");
                let part = |g: &mut Gen, t: &T, a: &str| { let (x, old) = (g.load(t, a), g.op('l', format!("loadl {h}"))); let r = g.hash_part(t, &x, &old); o!(g, "storel {r}, {h}"); };
                match t {
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let a = self.add("%a", off); part(self, &f, &a); },
                    // Tags differ between a program and the `comptime` code that ran for it, so hash the name of the type.
                    T::Union(ts) => self.per_member(ts, "%a", |g, m| {
                        let id = m.key().bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) as i64;
                        let s = g.slot(8);
                        o!(g, "storel {id}, {s}");
                        part(g, &INT, &s);
                        let a = g.add("%a", 8);
                        part(g, m, &a);
                    }),
                    T::List(e) | T::Array(e, _) => {
                        let sz = self.size(e);
                        let l = if let T::Array(_, n) = t { self.view("%a", *n) } else { "%a".into() };
                        let n = self.add(&l, 8);
                        part(self, &INT, &n);
                        self.each(&l, |g, i| { let a = g.element(&l, i, sz); part(g, e, &a); });
                    }
                    _ => unreachable!("{t} is never a key"),
                }
                let r = self.op('l', format!("loadl {h}"));
                o!(self, "ret {r}");
                self.finish(sym, "l %h, l %a", &INT);
            }
            "show" => {
                match t {
                    T::Struct(..) if map_types(t).is_some() => {
                        self.show_lit("{");
                        let T::List(e) = self.field(t, "entries").unwrap().1 else { unreachable!() };
                        let sz = self.size(&e);
                        self.each("%a", |g, i| {
                            let (first, more) = (g.label(), g.label());
                            let c = g.op('w', format!("ceql {i}, 0"));
                            g.jnz(&c, &first, &more);
                            g.place_label(&more);
                            g.show_lit(", ");
                            g.jmp(&first);
                            g.place_label(&first);
                            let a = g.element("%a", i, sz);
                            for (k, (_, f, off)) in g.offsets(&e).into_iter().enumerate() {
                                if k > 0 { g.show_lit(": "); }
                                let a = g.add(&a, off);
                                let r = g.load(&f, &a);
                                g.show_inner(&f, &r);
                            }
                        });
                        self.show_lit("}");
                    }
                    T::Struct(..) => {
                        let fs = self.offsets(t);
                        self.show_lit(&t.to_string());
                        if !fs.is_empty() { self.show_lit("("); }
                        for (i, (n, f, off)) in fs.iter().enumerate() {
                            self.show_lit(&format!("{}{n}: ", if i > 0 { ", " } else { "" }));
                            let a = self.add("%a", *off);
                            let r = self.load(f, &a);
                            self.show_inner(f, &r);
                        }
                        if !fs.is_empty() { self.show_lit(")"); }
                    }
                    T::Union(ts) => self.per_member(ts, "%a", |g, m| { let p = g.add("%a", 8); let r = g.load(m, &p); g.show_inner(m, &r); }),
                    T::Simd(e, mask) => {
                        self.show_lit(if *mask { "Mask(" } else { "Simd(" });
                        for i in 0..t.lanes().1 {
                            if i > 0 { self.show_lit(", "); }
                            let a = self.add("%a", i * self.size(e));
                            // A lane of a mask is all ones or all zeros, so its first byte tells.
                            if *mask { let r = self.op('l', format!("loadub {a}")); let r = self.flag(format!("cnel {r}, 0")); self.show_inner(&T::Bool, &r); } else { let r = self.load(e, &a); self.show_inner(e, &r); }
                        }
                        self.show_lit(")");
                    }
                    T::List(e) | T::Soa(e) | T::Array(e, _) => {
                        self.show_lit("[");
                        let sz = self.size(e);
                        let l = if let T::Array(_, n) = t { self.view("%a", *n) } else { "%a".into() };
                        self.each(&l, |g, i| {
                            let (first, more) = (g.label(), g.label());
                            let c = g.op('w', format!("ceql {i}, 0"));
                            g.jnz(&c, &first, &more);
                            g.place_label(&more);
                            g.show_lit(", ");
                            g.jmp(&first);
                            g.place_label(&first);
                            let r = if matches!(t, T::Soa(_)) { g.row(e, "%a", i).r } else { let a = g.element(&l, i, sz); g.load(e, &a) };
                            g.show_inner(e, &r);
                        });
                        self.show_lit("]");
                    }
                    _ => unreachable!(),
                }
                o!(self, "ret");
                self.finish(sym, "l %a", &T::Unit);
            }
            "dump" => {
                match t {
                    T::Str => { let (np, p) = (self.add("%a", 8), self.op('l', "loadl %a".into())); let n = self.op('l', format!("loadl {np}")); o!(self, "call $rt_dump_int(l {n})"); o!(self, "call $rt_dump(l {p}, l {n})"); }
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let a = self.add("%a", off); self.dump_part(&f, &a); },
                    T::Union(ts) => {
                        let mut i = 0;
                        self.per_member(ts, "%a", |g, m| { o!(g, "call $rt_dump_int(l {i})"); i += 1; let p = g.add("%a", 8); g.dump_part(m, &p); });
                    }
                    T::Array(e, n) => { let (sz, a) = (self.size(e), self.view("%a", *n)); self.each(&a, |g, i| { let p = g.element(&a, i, sz); g.dump_part(e, &p); }); }
                    T::List(e) => {
                        let np = self.add("%a", 8);
                        let n = self.op('l', format!("loadl {np}"));
                        o!(self, "call $rt_dump_int(l {n})");
                        let sz = self.size(e);
                        self.each("%a", |g, i| { let a = g.element("%a", i, sz); g.dump_part(e, &a); });
                    }
                    _ => unreachable!(),
                }
                o!(self, "ret");
                self.finish(sym, "l %a", &T::Unit);
            }
            _ => {
                // "gen": writes a random value to %d.
                match t {
                    T::Str => o!(self, "call $rt_gen_str(l %d)"),
                    T::Struct(..) if map_types(t).is_some() => {
                        let (et, s) = (self.field(t, "entries").unwrap().1, self.slot(24));
                        self.gen_part(&et, &s);
                        let f = self.struct_fn(t, "from").unwrap();
                        let vars = f.own_vars.iter().cloned().collect();
                        let sym = self.instance(f, vars);
                        let r = self.emit_call(&sym, None, &[(et.clone(), s.clone())], t);
                        self.store(t, &r, "%d");
                        self.drop_at(&et, &s);
                    }
                    T::Struct(..) => for (_, f, off) in self.offsets(t) { let d = self.add("%d", off); self.gen_part(&f, &d); },
                    T::Union(ts) => {
                        let k = self.op('l', format!("call $rt_gen_below(l {})", ts.len()));
                        let end = self.label();
                        for (i, m) in ts.iter().enumerate() {
                            let (yes, no) = (self.label(), self.label());
                            let c = self.op('w', format!("ceql {k}, {i}"));
                            self.jnz(&c, &yes, &no);
                            self.place_label(&yes);
                            let tag = self.tag(m);
                            o!(self, "storel {tag}, %d");
                            let d = self.add("%d", 8);
                            self.gen_part(m, &d);
                            self.jmp(&end);
                            self.place_label(&no);
                        }
                        self.jmp(&end);
                        self.place_label(&end);
                    }
                    T::Array(e, n) => { let (sz, d) = (self.size(e), self.view("%d", *n)); self.each(&d, |g, i| { let p = g.element(&d, i, sz); g.gen_part(e, &p); }); }
                    T::List(e) => {
                        self.list_head("%d", "0", "0");
                        let (top, body, end) = (self.label(), self.label(), self.label());
                        self.jmp(&top);
                        self.place_label(&top);
                        let c = self.op('l', "call $rt_gen_more()".into());
                        self.jnz(&c, &body, &end);
                        self.place_label(&body);
                        let sz = self.size(e);
                        o!(self, "call $rt_grow(l %d, l {sz})");
                        let np = self.add("%d", 8);
                        let n = self.op('l', format!("loadl {np}"));
                        let d = self.element("%d", &n, sz);
                        self.gen_part(e, &d);
                        let n = self.op('l', format!("add {n}, 1"));
                        o!(self, "storel {n}, {np}");
                        self.jmp(&top);
                        self.place_label(&end);
                    }
                    _ => unreachable!(),
                }
                o!(self, "ret");
                self.finish(sym, "l %d", &T::Unit);
            }
        }
    }
    fn per_member(&mut self, ts: &[T], at: &str, mut f: impl FnMut(&mut Gen, &T)) {
        let tag = self.op('l', format!("loadl {at}"));
        let end = self.label();
        for m in ts {
            let (yes, no, k) = (self.label(), self.label(), self.tag(m));
            let c = self.op('w', format!("ceql {tag}, {k}"));
            self.jnz(&c, &yes, &no);
            self.place_label(&yes);
            f(self, m);
            self.jmp(&end);
            self.place_label(&no);
        }
        self.jmp(&end);
        self.place_label(&end);
    }
    fn eq_part(&mut self, t: &T, a: &str, b: &str, no: &str) {
        if matches!(t, T::Unit) { return; }
        let (x, y) = (self.load(t, a), self.load(t, b));
        let c = if matches!(t, T::Ast) { self.op('l', format!("call $rt_ast_eq(l {x}, l {y})")) } else if t.agg() { let h = self.helper("eq", t); self.op('l', format!("call {h}(l {x}, l {y})")) } else { self.op('w', format!("ceq{} {x}, {y}", t.class())) };
        let ok = self.label();
        self.jnz(&c, &ok, no);
        self.place_label(&ok);
    }
    /// Mixes a value into the hash `h`.
    fn hash_part(&mut self, t: &T, r: &str, h: &str) -> String {
        if matches!(t, T::Unit) { return h.into(); }
        let f = if matches!(t, T::Str) { "$rt_hash_str".into() } else if t.agg() { self.helper("hash", t) } else { "$rt_hash_int".into() };
        self.op('l', format!("call {f}(l {h}, l {r})"))
    }
    fn gen_part(&mut self, t: &T, d: &str) {
        let r = match t {
            T::Int(b, s) => {
                let r = self.op('l', "call $rt_gen_int()".into());
                let _ = (b, s);
                self.wrap(t, r)
            }
            T::Bool => self.op('l', "call $rt_gen_below(l 2)".into()),
            T::Char => self.op('l', "call $rt_gen_char()".into()),
            T::F64 => self.op('d', "call $rt_gen_f64()".into()),
            T::F32 => { let x = self.op('d', "call $rt_gen_f64()".into()); self.op('s', format!("truncd {x}")) }
            T::Unit => return,
            _ => { let h = self.helper("gen", t); o!(self, "call {h}(l {d})"); return; }
        };
        self.store(t, &r, d);
    }
    fn can_gen(&self, t: &T) -> bool {
        self.all_parts(t, &mut vec![], &|t| !matches!(t, T::Soa(_) | T::Fn(..) | T::Cap(..) | T::Caps(..) | T::Chan(_) | T::Arena | T::Ast | T::Ptr))
    }

    // -------------------------------------------------------- whole program

    /// Compiles one top-level function. Repeats it while variables turn out to hold shorter-lived memory
    /// than an earlier read assumed.
    fn top(&mut self, f: impl Fn(&mut Gen) -> Res<()>) -> Res<()> {
        self.vregs.clear();
        loop {
            let (cut, sites) = (self.out.len(), self.sites.len());
            self.vnext = 0;
            self.changed = false;
            f(self)?;
            if !self.changed { return Ok(()); }
            self.out.truncate(cut);
            self.sites.truncate(sites);
            // Data made during the discarded attempt is gone too.
            self.made.clear();
        }
    }
    fn drain(&mut self) -> Res<()> {
        loop {
            if let Some((sym, f, tvars, by_address)) = self.queue.pop_front() {
                if self.insts.len() > 20000 { return err("E119", f.fun.name.pos, "too many versions of a generic function"); }
                let env = Env { module: f.module, tvars, own: f.own.clone() };
                self.top(|g| {
                    let ps = g.param_types(&f.fun, &env)?;
                    let ret = g.ret_type(&f.fun, &env)?;
                    let fx = g.new_fx(ret.clone(), env.clone(), Outer::None);
                    g.fs.push(fx);
                    let sig = g.fun_body(&ps, &ret, &f.fun.body, by_address, &sym)?;
                    g.finish(&sym, &sig, &ret);
                    Ok(())
                })?;
            } else if let Some((s, k, t)) = self.helper_queue.pop_front() { self.helper_body(&s, k, &t); }
            else { return Ok(()); }
        }
    }
    /// Checks every function that has no type parameters, whether or not anything calls it.
    fn check_all(&mut self) -> Res<()> {
        for m in 0..self.mods.len() {
            if self.mods[m].name.starts_with('#') { continue; } // a C header
            let mut ds: Vec<(String, Decl)> = self.mods[m].decls.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            ds.sort_by(|a, b| a.0.cmp(&b.0));
            for (n, d) in ds {
                match d {
                    Decl::Fun(f) if f.generics.is_empty() => { self.instance(FnRef { module: m, own: None, own_vars: vec![], fun: f }, Map::new()); }
                    Decl::Struct(s) if s.0.is_empty() && n != "None" => {
                        let t = T::Struct(format!("{}::{n}", self.mods[m].name).into(), vec![]);
                        self.check_type(&t, s.1.first().map_or(Pos::default(), |f| f.name.pos))?;
                        let mut fs: Vec<_> = s.2.values().filter(|f| f.generics.is_empty()).cloned().collect();
                        fs.sort_by(|a, b| a.name.s.cmp(&b.name.s));
                        for f in fs { self.instance(FnRef { module: m, own: Some(t.clone()), own_vars: vec![], fun: f }, Map::new()); }
                    }
                    Decl::Const(_) => {
                        let sym = format!("$const{}", self.id());
                        self.top(|g| {
                            let fx = g.new_fx(T::Unit, Env { module: m, ..Default::default() }, Outer::None);
                            g.fs.push(fx);
                            let (s, mark) = n.split_once('\'').map_or((n.as_str(), 0), |(a, b)| (a, b.parse().unwrap()));
                            g.expr(&Expr { pos: Pos::default(), kind: ExprKind::Id(Name { s: s.into(), mark, pos: Pos::default() }) }, &W::Any)?;
                            o!(g, "ret");
                            g.finish(&sym, "", &T::Unit);
                            Ok(())
                        })?;
                    }
                    Decl::Bundle(_) => { self.bundle(m, &n, &mut vec![], &mut vec![])?; }
                    Decl::Cap(c) if c.0.is_empty() => { let t = T::Cap(format!("{}::{n}", self.mods[m].name).into(), vec![]); self.cap_ops(&t, Pos::default())?; }
                    _ => {}
                }
            }
        }
        self.drain()
    }

    fn native_cap(&mut self, t: &T, pos: Pos) -> Res<String> {
        if let T::Caps(_, ts) = t {
            let ds = ts.iter().map(|t| Ok(format!("l {}", self.native_cap(t, pos)?))).collect::<Res<Vec<_>>>()?;
            let d = format!("$d{}", self.id());
            writeln!(self.out, "data {d} = align 8 {{ {} }}", ds.join(", ")).unwrap();
            return Ok(d);
        }
        let T::Cap(id, _) = t else { return err("E105", pos, "`main` takes only capabilities") };
        let name = id.strip_prefix("::").map(|s| s.to_string());
        let ops = self.cap_ops(t, pos)?;
        let mut rec = String::from("l 0");
        for (op, ..) in ops {
            let f = name.as_ref().and_then(|n| self.mods[0].decls.get(&format!("native_{n}_{op}")).cloned());
            let Some(Decl::Fun(f)) = f else { return err("E105", pos, format!("the system has no `{t}` to give to `main`; bind it with `with`")) };
            write!(rec, ", l {}", self.by_address(FnRef { module: 0, own: None, own_vars: vec![], fun: f })).unwrap();
        }
        let d = format!("$d{}", self.id());
        writeln!(self.out, "data {d} = align 8 {{ {rec} }}").unwrap();
        Ok(d)
    }

    pub fn program(mut self, entry: Entry) -> Res<Output> {
        if let Entry::Macro(m, name) = entry { return self.macro_program(m, name); }
        let (tests, check_only) = (matches!(entry, Entry::Tests), matches!(entry, Entry::Check));
        self.check_all()?;
        let main_mod = self.mods.len() - 1;
        if tests || check_only {
            let ts = std::mem::take(&mut self.mods[main_mod].tests);
            let mut table = String::new();
            for (pos, name, ps, body) in &ts {
                let sym = format!("$test{}", self.id());
                self.top(|g| {
                    let fx = g.new_fx(T::Unit, Env { module: main_mod, ..Default::default() }, Outer::None);
                    g.fs.push(fx);
                    g.fx().closed = Some("a test");
                    let mut vs = vec![];
                    for p in ps {
                        let Some(ty) = &p.ty else { return err("E101", p.name.pos, "`self` only works in a method") };
                        let t = g.ty(ty, p.name.pos)?;
                        if p.mode.is_some() || !g.can_gen(&t) { return err("E120", p.name.pos, format!("a property test cannot make up a `{t}`")); }
                        let s = g.slot(g.size(&t));
                        g.gen_part(&t, &s);
                        let life = if has_heap(g, &t) { g.hold(Held::Value(t.clone(), s.clone())) } else { 0 };
                        g.bind(&p.name, t.clone(), s.clone(), false, Root::No, 0).life = life;
                        vs.push((p.name.s.clone(), t, s));
                    }
                    if !vs.is_empty() {
                        let (yes, no) = (g.label(), g.label());
                        let c = g.op('l', "call $rt_gen_verbose()".into());
                        g.jnz(&c, &yes, &no);
                        g.place_label(&yes);
                        for (n, t, s) in &vs {
                            o!(g, "call $rt_show_begin()");
                            g.show_lit(&format!("      {n} = "));
                            let r = g.load(t, s);
                            g.show_inner(t, &r);
                            o!(g, "call $rt_show_print()");
                        }
                        g.jmp(&no);
                        g.place_label(&no);
                    }
                    g.block(body, &W::Drop)?;
                    if !g.fx().dead { g.cleanup(0, 0); }
                    o!(g, "ret");
                    g.finish(&sym, "", &T::Unit);
                    Ok(())
                })?;
                let _ = pos;
                let d = self.text(unescape(name).as_bytes());
                write!(table, "l {d}, l {sym}, l {}, ", !ps.is_empty() as u8).unwrap();
            }
            self.drain()?;
            if tests {
                write!(self.out, "data $tests = align 8 {{ {table}l 0 }}\nexport function w $water_main() {{\n@start\n\t%r =w call $rt_run_tests(l $tests, l {})\n\tret %r\n}}\n", ts.len()).unwrap();
                return { self.check_tasks()?; Ok(self.output()) };
            }
        }
        let main = match self.mods[main_mod].decls.get("main") { Some(Decl::Fun(f)) => f.clone(), _ if check_only => return { self.check_tasks()?; Ok(self.output()) }, _ => return err("E121", Pos { file: 1, line: 1, col: 1 }, "there is no `fn main`") };
        let env = Env { module: main_mod, ..Default::default() };
        let ps = self.param_types(&main, &env)?;
        let mut caps = vec![];
        for (n, _, t) in &ps { let d = self.native_cap(t, n.pos)?; caps.push((t.clone(), d)); }
        let sym = self.instance(FnRef { module: main_mod, own: None, own_vars: vec![], fun: main.clone() }, Map::new());
        let ret = self.ret_type(&main, &env)?;
        let fx = self.new_fx(T::Unit, env, Outer::None);
        self.fs.push(fx);
        let r = self.emit_call(&sym, None, &caps, &ret);
        match &ret {
            T::Int(..) => o!(self, "ret {r}"),
            t if !matches!(t, T::Union(_)) => { self.drop_at(t, &r); o!(self, "ret 0"); }
            T::Union(ts) => {
                let (tag, k) = (self.op('l', format!("loadl {r}")), self.tag(&ts[0]));
                let c = self.op('w', format!("ceql {tag}, {k}"));
                let (ok, bad) = (self.label(), self.label());
                self.jnz(&c, &ok, &bad);
                self.place_label(&bad);
                o!(self, "call $rt_show_begin()");
                self.show_lit("error: ");
                self.show_inner(&ret, &r);
                o!(self, "call $rt_show_eprint()");
                self.drop_at(&ret, &r);
                o!(self, "ret 1");
                self.place_label(&ok);
                if ts[0].int() { let p = self.add(&r, 8); let v = self.load(&ts[0], &p); o!(self, "ret {v}"); } else { self.drop_at(&ret, &r); o!(self, "ret 0"); }
            }
            _ => unreachable!(),
        }
        let f = self.fs.pop().unwrap();
        write!(self.out, "export function w $water_main() {{\n@start\n{}{}}}\n", f.allocs, f.body).unwrap();
        self.drain()?;
        { self.check_tasks()?; Ok(self.output()) }
    }
    /// Checks what tasks need, following capabilities from each function to its callers.
    fn check_tasks(&mut self) -> Res<()> {
        let mut todo = std::mem::take(&mut self.needs);
        let mut seen = HashSet::new();
        let unseen = |name: &str, pos| err("E125", pos, format!("a task uses `{name}`, but the calls that give it cannot all be seen here; take it as a parameter of a function that is called by name"));
        while let Some((need, name, pos)) = todo.pop() {
            let Need::Outlive(c, s) = need else {
                let Need::Shared(c) = need else { unreachable!() };
                if !seen.insert((c, usize::MAX)) { continue; }
                match &self.origins[c].0 {
                    Origin::Scope => {}
                    Origin::Handler { name: h, var: Some(v), .. } => return err("E125", pos, format!("a task uses `{name}`, but the handler `{h}` uses the variable `{v}`, which can change; tasks can send values through a `Chan` instead")),
                    Origin::Handler { uses, .. } => for u in uses { todo.push((Need::Shared(*u), name.clone(), pos)); },
                    Origin::Param { frame, at } => {
                        if frame.is_empty() { return unseen(&name, pos); }
                        if let Some(p) = self.valued.get(frame) { return unseen(&name, *p); }
                        for (caps, p) in self.passed.get(frame).into_iter().flatten() { for c in &caps[*at] { todo.push((Need::Shared(*c), name.clone(), *p)); } }
                    }
                }
                continue;
            };
            if c == s || !seen.insert((c, s)) { continue; }
            // A handler for `Scope` may pass its tasks on to the scopes it uses.
            if let Origin::Handler { uses, .. } = &self.origins[s].0 { for u in uses { if self.origins[*u].1 { todo.push((Need::Outlive(c, *u), name.clone(), pos)); } } }
            match (&self.origins[c].0, &self.origins[s].0) {
                (_, Origin::Param { frame, .. }) if frame.is_empty() => return unseen(&name, pos),
                (Origin::Param { frame, at }, Origin::Param { frame: g, at: to }) if frame == g => {
                    if let Some(p) = self.valued.get(frame) { return unseen(&name, *p); }
                    for (caps, p) in self.passed.get(frame).into_iter().flatten() { for c in &caps[*at] { for s in &caps[*to] { todo.push((Need::Outlive(*c, *s), name.clone(), *p)); } } }
                }
                _ if c < s => {}
                _ => return err("E125", pos, format!("a task uses `{name}`, but its scope lasts longer than `{name}`; bind the scope after it")),
            }
        }
        Ok(())
    }
    fn output(mut self) -> Output {
        if !self.sites.is_empty() {
            // Swap the entry point for one that computes the `comptime` values.
            self.out = self.out.replace("function w $water_main()", "function w $unused_main()");
            let t: String = self.sites.iter().map(|s| format!("l {}, ", s.sym)).collect();
            write!(self.out, "data $sites = align 8 {{ {t}l 0 }}\nexport function w $water_main() {{\n@start\n\t%r =w call $rt_comptime_serve(l $sites, l {})\n\tret %r\n}}\n", self.sites.len()).unwrap();
        }
        Output { ir: self.cdefs + &self.out, sites: self.sites }
    }
    /// A program that waits for calls of one macro and answers with trees. It holds only what the macro uses.
    fn macro_program(mut self, m: usize, name: &str) -> Res<Output> {
        let Some(Decl::Fun(f)) = self.mods[m].decls.get(&format!("macro!{name}")).cloned() else { unreachable!() };
        if f.params.len() > 8 { return err("E092", f.name.pos, "a macro takes at most 8 parameters"); }
        let sym = self.instance(FnRef { module: m, own: None, own_vars: vec![], fun: f }, Map::new());
        self.drain()?;
        if let Some(s) = self.sites.first() { return err("E130", s.pos, "code that macros run cannot use `comptime`; it already runs at compile time"); }
        write!(self.out, "data $macros = align 8 {{ l {sym} }}\nexport function w $water_main() {{\n@start\n\t%r =w call $rt_macro_serve(l $macros)\n\tret %r\n}}\n").unwrap();
        { self.check_tasks()?; Ok(self.output()) }
    }
}

fn is_float(n: &str) -> bool { !n.contains('x') && n.contains(['.', 'e', 'E']) }

/// A value in a pattern. `ty` is the type of the constant that it comes from.
struct Value { lit: Expr, ty: Option<T> }
impl Value {
    /// The first of these types that the value belongs to
    fn member(&self, ms: &[T]) -> Option<T> {
        ms.iter().find(|m| match (&self.ty, &self.lit.kind) {
            (Some(t), _) => t.same(m),
            (_, ExprKind::Num(n)) => m.float() || m.int() && !is_float(n),
            (_, ExprKind::Str(_)) => matches!(m, T::Str),
            (_, ExprKind::Char(_)) => matches!(m, T::Char),
            _ => matches!(m, T::Bool),
        }).cloned()
    }
    /// The same text for every way to write one value
    fn key(&self) -> String {
        match &self.lit.kind {
            ExprKind::Num(n) => {
                let s = n.replace('_', "");
                let (neg, d) = s.strip_prefix('-').map_or((false, &s[..]), |d| (true, d));
                let base = match d.get(..2) { Some("0x") => 16, Some("0o") => 8, Some("0b") => 2, _ => 10 };
                match i128::from_str_radix(if base == 10 { d } else { &d[2..] }, base) {
                    Ok(i) => (if neg { -i } else { i }).to_string(),
                    Err(_) => (s.parse::<f64>().unwrap_or(f64::INFINITY) + 0.0).to_string(),
                }
            }
            ExprKind::Str(s) | ExprKind::Char(s) => unescape(s),
            k => format!("{}", matches!(k, ExprKind::Bool(true))),
        }
    }
}

/// True when `ty` uses a type parameter that is not known yet.
fn mentions_var(ty: &Ty, names: &[String], map: &Map) -> bool {
    let m = |t: &Ty| mentions_var(t, names, map);
    match ty {
        Ty::Path(_, n, a, _) => a.is_empty() && names.contains(n) && !map.contains_key(n) || a.iter().any(m),
        Ty::Cap(t) | Ty::Slice(t) => m(t),
        Ty::Fn(ps, r) => ps.iter().any(|(_, t)| m(t)) || m(r),
        Ty::Union(ts) => ts.iter().any(m),
        _ => false,
    }
}

/// Trees as bytes, for templates and for messages to running macros. `runtime/rt.c` has the other half.
/// With a counter, `$` expressions become numbered holes.
pub fn encode(n: &Node, mut holes: Option<&mut u32>, out: &mut Vec<u8>) {
    let head = |kind: u32, len: usize, out: &mut Vec<u8>| for v in [kind, n.pos.file, n.pos.line, n.pos.col, n.mark, len as u32] { out.extend(v.to_le_bytes()); };
    if n.is_atom() { head(n.kind as u32, n.text.len(), out); out.extend(n.text.as_bytes()); return; }
    let start = out.len();
    head(n.kind as u32, 0, out);
    let (mut i, mut count) = (0, 0u32);
    while i < n.kids.len() {
        match (&mut holes, n.kids[i].kind == Kind::Op && n.kids[i].text == "$") {
            (Some(k), true) => {
                let (used, many, _) = hole_at(&n.kids, i).unwrap();
                head(100 + many as u32, **k as usize, out);
                **k += 1;
                i += used;
            }
            _ => { encode(&n.kids[i], holes.as_deref_mut(), out); i += 1; }
        }
        count += 1;
    }
    out[start + 20..start + 24].copy_from_slice(&count.to_le_bytes());
}

/// Puts the previous arena back at every return of a handler.
fn restore_before_ret(body: &str, slot: &str, n: &mut usize) -> String {
    let mut o = String::new();
    for l in body.lines() {
        if l == "\tret" || l.starts_with("\tret ") { *n += 1; writeln!(o, "\t%o{n} =l loadl {slot}\n\tcall $rt_arena_set(l %o{n})").unwrap(); }
        o.push_str(l);
        o.push('\n');
    }
    o
}

pub fn prim(n: &str) -> Option<T> {
    Some(match n {
        "Int" | "I64" => INT, "I8" => T::Int(8, true), "I16" => T::Int(16, true), "I32" => T::Int(32, true),
        "U8" => T::Int(8, false), "U16" => T::Int(16, false), "U32" => T::Int(32, false), "U64" => T::Int(64, false),
        "F32" => T::F32, "F64" => T::F64, "Bool" => T::Bool, "Char" => T::Char, "Str" => T::Str, "Ast" => T::Ast, "CPtr" => T::Ptr,
        "None" => T::Struct("::None".into(), vec![]),
        _ => return None,
    })
}
