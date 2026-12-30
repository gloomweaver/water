//! Section 2 of docs/syntax.md: reader trees to the core grammar, with macro expansion.
use crate::ast::*;
use crate::reader::{err, Error, Kind, Node, Pos, Res};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const RESERVED: &[&str] = &[
    "and", "arena", "as", "break", "cap", "comptime", "const", "continue", "else", "false", "fn", "for", "if", "import",
    "in", "inout", "let", "macro", "match", "not", "or", "quote", "return", "sink", "struct", "test",
    "true", "type", "var", "while", "with",
];
const ASSIGN: &[&str] = &["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
const LEVELS: &[&[&str]] = &[
    &["or"], &["and"], &["not"], &["==", "!=", "<", "<=", ">", ">="], &["..", "..="], &["|"], &["^"], &["&"], &["<<", ">>"],
    &["+", "-"], &["*", "/", "%"],
];
fn reserved(s: &str) -> bool { RESERVED.contains(&s) }

#[derive(Clone)]
pub struct Macro {
    pub params: Vec<String>,
    pub pos: Pos,
    /// Index of the module that defines it.
    pub module: usize,
    /// Set when the body is one `quote:` that uses only `$param`. Such macros expand right here, and the rest run
    /// as compiled Water code.
    pub template: Option<Node>,
}
/// Runs a compiled macro: the macro's name, its call, its arguments and the new mark.
pub type Host = Box<dyn Fn(&Node, &Macro, &[Node], u32) -> Res<Node>>;

/// With `macros` unset, macro calls stay in the tree unexpanded.
#[derive(Default)]
pub struct Cx {
    pub macros: Option<HashMap<String, Macro>>,
    pub host: Option<Host>,
    pub marks: Rc<Cell<u32>>,
    pub depth: Cell<u32>,
    /// For each expansion: its mark, the call, and the macro.
    pub log: Rc<RefCell<Vec<(u32, Pos, String, Macro)>>>,
}

pub fn parse(top: &Node, cx: &Cx) -> Res<Vec<Item>> {
    let mut out = vec![];
    items(&top.kids, cx, &mut out)?;
    Ok(out)
}

/// Finds macro definitions before parsing, so that uses may come first.
pub fn collect_macros(top: &Node, module: usize, into: &mut HashMap<String, Macro>) {
    for g in &top.kids {
        if let [kw, name, ps, body] = &g.kids[..] {
            if kw.text != "macro" || ps.kind != Kind::Parens || body.kind != Kind::Block { continue; }
            let params: Vec<String> = ps.kids.iter().map(|p| p.kids[0].text.clone()).collect();
            let template = match &body.kids[..] {
                [q] if q.kids.len() == 2 && q.kids[0].text == "quote" && q.kids[1].kind == Kind::Block && simple(&q.kids[1], &params) => Some(q.kids[1].clone()),
                _ => None,
            };
            into.insert(name.text.clone(), Macro { params, pos: name.pos, module, template });
        }
    }
}
fn simple(n: &Node, params: &[String]) -> bool {
    n.kids.iter().enumerate().all(|(i, k)| if is_dollar(k) { n.kids.get(i + 1).is_some_and(|v| v.kind == Kind::Id && params.contains(&v.text)) } else { simple(k, params) })
}
fn is_dollar(n: &Node) -> bool { n.kind == Kind::Op && n.text == "$" }

fn items(gs: &[Node], cx: &Cx, out: &mut Vec<Item>) -> Res<()> {
    for g in gs {
        let mut p = P::new(&g.kids, g.pos, cx);
        let it = p.item()?;
        match it {
            Item::MacroCall(call) if cx.macros.is_some() => { let b = expand_block_call(&call, cx)?; items(&b.kids, cx, out)?; cx.leave(); }
            it => out.push(it),
        }
    }
    Ok(())
}

fn stmts(gs: &[Node], cx: &Cx) -> Res<Vec<Stmt>> {
    let mut out = vec![];
    let mut i = 0;
    while i < gs.len() {
        let mut p = P { n: &gs[i].kids, p: 0, gpos: gs[i].pos, sibs: Some(gs), idx: i, cx };
        let s = p.stmt()?;
        i = p.idx + 1;
        match s.kind {
            StmtKind::MacroCall(call) if cx.macros.is_some() => { let b = expand_block_call(&call, cx)?; out.extend(stmts(&b.kids, cx)?); cx.leave(); }
            _ => out.push(s),
        }
    }
    Ok(out)
}

// -------------------------------------------------------------- expansion

impl Cx {
    fn fresh(&self) -> u32 { self.marks.set(self.marks.get() + 1); self.marks.get() }
    fn enter(&self, pos: Pos) -> Res<()> {
        self.depth.set(self.depth.get() + 1);
        if self.depth.get() > 200 { return err("E090", pos, "macro expansion does not end"); }
        Ok(())
    }
    fn leave(&self) { self.depth.set(self.depth.get() - 1) }
}

/// Expands `name header: block`. The caller parses the result and then calls `cx.leave()`.
fn expand_block_call(g: &Node, cx: &Cx) -> Res<Node> {
    let name = &g.kids[0];
    let Some(m) = cx.macros.as_ref().unwrap().get(&name.text) else {
        return err("E091", name.pos, format!("no macro named `{}`", name.text));
    };
    let head = &g.kids[1..g.kids.len() - 1];
    let body = g.kids.last().unwrap().clone();
    let want = m.params.len();
    let mut args = match want {
        0 => return err("E092", name.pos, format!("macro `{}` takes no block", name.text)),
        1 if head.is_empty() => vec![],
        2 if !head.is_empty() => vec![Node::tree(Kind::Group, head[0].pos, head.to_vec())],
        _ if want > 2 && head.len() == 1 && head[0].kind == Kind::Parens && head[0].kids.len() == want - 1 => head[0].kids.clone(),
        _ => return err("E092", name.pos, format!("macro `{}` takes {} argument(s) before the block", name.text, want - 1)),
    };
    args.push(body);
    expand(name, m, args, cx)
}

fn expand(name: &Node, m: &Macro, args: Vec<Node>, cx: &Cx) -> Res<Node> {
    if args.len() != m.params.len() { return err("E092", name.pos, format!("macro `{}` takes {} argument(s)", name.text, m.params.len())); }
    cx.enter(name.pos)?;
    let mark = cx.fresh();
    cx.log.borrow_mut().push((mark, name.pos, name.text.clone(), m.clone()));
    match (&m.template, &cx.host) {
        (Some(t), _) => { let map = m.params.iter().cloned().zip(args).collect(); Ok(fill(t, &map, mark, name.pos)) }
        (None, Some(h)) => h(name, m, &args, mark),
        (None, None) => err("E093", name.pos, format!("code that macros run cannot use `{}`, because that macro runs code itself", name.text)),
    }
}

/// `fill` in runtime/rt.c does the same for compiled macros.
fn fill(n: &Node, map: &HashMap<String, Node>, mark: u32, pos: Pos) -> Node {
    let mut out = Node { kids: vec![], mark, pos, ..n.clone() };
    let mut i = 0;
    while i < n.kids.len() {
        let k = &n.kids[i];
        i += 1;
        match &k.kids[..] {
            // Alone on a line, or alone between commas.
            [d, v] if k.kind == Kind::Group && is_dollar(d) => {
                let a = &map[&v.text];
                if n.kind == Kind::Block && a.kind == Kind::Block { out.kids.extend(a.kids.iter().cloned()) } else { out.kids.push(as_group(a)) }
            }
            _ if is_dollar(k) => { out.kids.push(in_line(&map[&n.kids[i].text])); i += 1; }
            _ => out.kids.push(fill(k, map, mark, pos)),
        }
    }
    out
}
fn as_group(a: &Node) -> Node {
    match a.kind { Kind::Block if a.kids.len() == 1 => as_group(&a.kids[0]), Kind::Group => a.clone(), _ => Node::tree(Kind::Group, a.pos, vec![a.clone()]) }
}
/// A tree in the middle of a line. Several nodes act as if they were in parentheses.
fn in_line(a: &Node) -> Node {
    match a.kind {
        Kind::Block | Kind::Group if a.kids.len() == 1 => in_line(&a.kids[0]),
        Kind::Group => Node::tree(Kind::Parens, a.pos, vec![a.clone()]),
        Kind::Block => Node::tree(Kind::Parens, a.pos, a.kids.clone()),
        _ => a.clone(),
    }
}

// ----------------------------------------------------------------- grammar

struct P<'a> { n: &'a [Node], p: usize, gpos: Pos, sibs: Option<&'a [Node]>, idx: usize, cx: &'a Cx }

impl<'a> P<'a> {
    fn new(n: &'a [Node], gpos: Pos, cx: &'a Cx) -> P<'a> { P { n, p: 0, gpos, sibs: None, idx: 0, cx } }
    fn of(g: &'a Node, cx: &'a Cx) -> P<'a> { P::new(&g.kids, g.pos, cx) }

    fn peek(&self) -> Option<&'a Node> { self.n.get(self.p) }
    /// The next node, or the last one when the group has ended.
    fn here(&self) -> Pos { self.peek().or(self.n.last()).map_or(self.gpos, |n| n.pos) }
    fn is_at(&self, t: &str, k: usize) -> bool { self.n.get(self.p + k).is_some_and(|n| matches!(n.kind, Kind::Id | Kind::Op | Kind::Dir) && n.text == t) }
    fn is(&self, t: &str) -> bool { self.is_at(t, 0) }
    fn kind(&self, k: Kind) -> bool { self.kind_at(k, 0) }
    fn kind_at(&self, k: Kind, i: usize) -> bool { self.n.get(self.p + i).is_some_and(|n| n.kind == k) }
    fn eat(&mut self, t: &str) -> bool { let y = self.is(t); if y { self.p += 1; } y }
    fn take(&mut self) -> &'a Node { self.p += 1; &self.n[self.p - 1] }
    fn fail<T>(&self, code: &'static str, msg: impl Into<String>) -> Res<T> { err(code, self.here(), msg) }
    fn done(&self) -> Res<()> {
        match self.peek() { Some(n) => err("G005", n.pos, if n.is_atom() { format!("unexpected `{}`", n.text) } else { "unexpected token".into() }), None => Ok(()) }
    }

    fn name(&mut self) -> Res<Name> {
        if !self.kind(Kind::Id) { return self.fail("G012", "expected a name"); }
        self.not_reserved()?;
        let n = self.take();
        Ok(Name { s: n.text.clone(), mark: n.mark, pos: n.pos })
    }
    fn not_reserved(&self) -> Res<()> {
        match self.peek() { Some(n) if n.kind == Kind::Id && reserved(&n.text) => err("G011", n.pos, format!("`{}` is a reserved word", n.text)), _ => Ok(()) }
    }
    fn path(&mut self) -> Res<String> {
        let mut s = self.name()?.s;
        while self.is(".") && self.kind_at(Kind::Id, 1) { self.p += 1; s.push('.'); s += &self.take().text; }
        Ok(s)
    }
    fn block(&mut self) -> Res<&'a [Node]> {
        if self.kind(Kind::Block) { return Ok(&self.take().kids); }
        if self.peek().is_none() { return err("G006", self.gpos, "expected `:` and an indented block"); }
        self.fail("G006", if self.is(":") { "the body goes on its own indented lines below the `:`" } else { "expected `:` and an indented block" })
    }
    fn body(&mut self) -> Res<Vec<Stmt>> { let b = self.block()?; stmts(b, self.cx) }

    // ---- items

    fn generics(&mut self) -> Res<Vec<Name>> {
        let mut out = vec![];
        if self.kind(Kind::Angles) {
            for g in &self.take().kids { let mut q = P::of(g, self.cx); out.push(q.name()?); q.done()?; }
        }
        Ok(out)
    }
    fn params(&mut self) -> Res<Vec<Param>> {
        if !self.kind(Kind::Parens) { return self.fail("G007", "expected a parameter list"); }
        let mut out = vec![];
        for g in &self.take().kids {
            let mut q = P::of(g, self.cx);
            if q.is("self") && g.kids.len() == 1 { out.push(Param { name: q.name()?, mode: None, ty: None }); continue; }
            q.not_reserved()?;
            if !(q.kind(Kind::Id) && q.is_at(":", 1)) { return err("G007", g.pos, "a parameter is written `name: Type`"); }
            let name = q.name()?;
            q.p += 1;
            let (mode, ty) = q.moded()?;
            q.done()?;
            out.push(Param { name, mode, ty: Some(ty) });
        }
        Ok(out)
    }
    fn moded(&mut self) -> Res<(Option<Mode>, Ty)> {
        let m = if self.eat("let") { Some(Mode::Let) } else if self.eat("inout") { Some(Mode::Inout) } else if self.eat("sink") { Some(Mode::Sink) } else { None };
        Ok((m, self.ty()?))
    }
    fn result(&mut self) -> Res<Ty> { if self.eat("->") { self.ty() } else { Ok(Ty::Unit) } }
    fn sig(&mut self) -> Res<Fun> {
        let name = self.name()?;
        let generics = self.generics()?;
        Ok(Fun { name, generics, params: self.params()?, ret: self.result()?, body: vec![] })
    }
    fn fun(&mut self) -> Res<Fun> { let mut f = self.sig()?; f.body = self.body()?; self.done()?; Ok(f) }

    fn item(&mut self) -> Res<Item> {
        let t = &self.n[0];
        if t.kind == Kind::Dir && t.text == "#import" {
            self.p += 1;
            if !self.kind(Kind::Str) { return self.fail("G007", "expected a header name in quotes"); }
            let f = self.take().text.clone();
            let a = self.as_name()?;
            self.done()?;
            return Ok(Item::CImport(t.pos, f, a));
        }
        if t.kind == Kind::Dir { return err("G001", t.pos, format!("unknown directive `{}`; a comment needs a space after `#`", t.text)); }
        if t.kind != Kind::Id { return err("G001", t.pos, "expected a top-level item"); }
        self.p = 1;
        let it = match t.text.as_str() {
            "import" => { let p = self.path()?; Item::Import(t.pos, p, self.as_name()?) }
            "fn" => return Ok(Item::Fun(self.fun()?)),
            "struct" => {
                let (n, g) = (self.name()?, self.generics()?);
                let cx = self.cx;
                let ms = self.block()?.iter().map(|x| P::of(x, cx).member()).collect::<Res<_>>()?;
                Item::Struct(n, g, ms)
            }
            "cap" => {
                let (n, g) = (self.name()?, self.generics()?);
                if g.is_empty() && self.eat("=") {
                    let mut ms = vec![];
                    loop {
                        let (pos, mark) = (self.here(), self.peek().map_or(0, |n| n.mark));
                        ms.push((pos, self.path()?, mark));
                        if !self.eat("+") { break; }
                    }
                    self.done()?;
                    return Ok(Item::Bundle(n, ms));
                }
                let mut fs = vec![];
                for x in self.block()? {
                    let mut q = P::of(x, self.cx);
                    if !q.eat("fn") { return q.fail("G007", "a capability holds only functions"); }
                    let name = q.name()?;
                    fs.push(Fun { name, generics: vec![], params: q.params()?, ret: q.result()?, body: vec![] });
                    q.done()?;
                }
                Item::Cap(n, g, fs)
            }
            "type" => {
                let (n, g) = (self.name()?, self.generics()?);
                if !self.eat("=") { return self.fail("G005", "expected `=`"); }
                Item::Alias(n, g, self.ty()?)
            }
            "const" => { let (n, t, e) = self.decl()?; Item::Const(n, t, e) }
            "macro" => {
                let n = self.name()?;
                if !self.kind(Kind::Parens) { return self.fail("G007", "expected macro parameters"); }
                let mut ps = vec![];
                for g in &self.take().kids {
                    if g.kids.len() != 1 { return err("G007", g.pos, "macro parameters have no types"); }
                    ps.push(P::of(g, self.cx).name()?);
                }
                Item::Macro(n, ps, self.body()?)
            }
            "test" => {
                if !self.kind(Kind::Str) { return self.fail("G012", "expected a test name in quotes"); }
                let n = self.take().text.clone();
                let ps = if self.kind(Kind::Parens) { self.params()? } else { vec![] };
                Item::Test(t.pos, n, ps, self.body()?)
            }
            _ => {
                self.p = 0;
                if self.macro_shaped() { return Ok(Item::MacroCall(self.whole())); }
                return err("G001", t.pos, "expected a top-level item");
            }
        };
        self.done()?;
        Ok(it)
    }
    fn as_name(&mut self) -> Res<Option<Name>> { if self.eat("as") { Ok(Some(self.name()?)) } else { Ok(None) } }
    fn member(&mut self) -> Res<Member> {
        if self.eat("fn") { return Ok(Member::Fun(self.fun()?)); }
        self.not_reserved()?;
        if !(self.kind(Kind::Id) && self.is_at(":", 1)) { return self.fail("G007", "a field is written `name: Type`"); }
        let name = self.name()?;
        self.p += 1;
        let ty = self.ty()?;
        let default = if self.eat("=") { Some(self.expr(0)?) } else { None };
        self.done()?;
        Ok(Member::Field(Field { name, ty, default }))
    }
    fn decl(&mut self) -> Res<(Name, Option<Ty>, Expr)> {
        let n = self.name()?;
        let t = if self.eat(":") { Some(self.ty()?) } else { None };
        if !self.eat("=") { return self.fail("G002", "expected `=` and a value"); }
        Ok((n, t, self.expr(0)?))
    }

    // ---- types

    fn ty(&mut self) -> Res<Ty> {
        let mut ts = vec![self.ty1()?];
        while self.eat("|") { ts.push(self.ty1()?); }
        Ok(if ts.len() == 1 { ts.pop().unwrap() } else { Ty::Union(ts) })
    }
    fn sub<T>(&self, g: &'a Node, f: impl FnOnce(&mut P<'a>) -> Res<T>) -> Res<T> {
        let mut q = P::of(g, self.cx);
        let r = f(&mut q)?;
        q.done()?;
        Ok(r)
    }
    fn ty1(&mut self) -> Res<Ty> {
        let Some(t) = self.peek() else { return self.fail("G003", "expected a type"); };
        match t.kind {
            Kind::Parens => {
                self.p += 1;
                return match &t.kids[..] { [] => Ok(Ty::Unit), [g] => self.sub(g, |q| q.ty()), _ => err("G003", t.pos, "there are no tuple types") };
            }
            Kind::Brackets if t.kids.len() == 1 => { self.p += 1; return Ok(Ty::Slice(Box::new(self.sub(&t.kids[0], |q| q.ty())?))); }
            _ => {}
        }
        if self.eat("cap") { return Ok(Ty::Cap(Box::new(self.ty_path()?))); }
        if self.eat("fn") {
            if !self.kind(Kind::Parens) { return self.fail("G003", "expected parameter types"); }
            let ps = self.take().kids.iter().map(|g| self.sub(g, |q| q.moded())).collect::<Res<_>>()?;
            return Ok(Ty::Fn(ps, Box::new(self.result()?)));
        }
        if t.kind != Kind::Id || reserved(&t.text) { return self.fail("G003", "expected a type"); }
        if self.kind_at(Kind::Parens, 1) {
            let (n, a) = (self.name()?, self.take());
            let Some(ms) = &self.cx.macros else { return Ok(Ty::MacroCall(n, a.clone())) };
            let Some(m) = ms.get(&t.text) else { return err("E091", t.pos, format!("no macro named `{}`", t.text)) };
            let b = expand(t, m, a.kids.clone(), self.cx)?;
            let [g] = &b.kids[..] else { return err("G003", t.pos, format!("macro `{}` must give one type here", t.text)) };
            let mut q = P::of(g, self.cx);
            let ty = q.ty()?;
            q.done()?;
            self.cx.leave();
            return Ok(ty);
        }
        self.ty_path()
    }
    fn ty_path(&mut self) -> Res<Ty> {
        let (pos, mark) = (self.here(), self.peek().map_or(0, |n| n.mark));
        let p = self.path()?;
        let args = if self.kind(Kind::Angles) { self.ty_args()? } else { vec![] };
        Ok(Ty::Path(pos, p, args, mark))
    }
    fn ty_args(&mut self) -> Res<Vec<Ty>> {
        self.take().kids.iter().map(|g| match &g.kids[..] {
            [n] if n.kind == Kind::Num => Ok(Ty::Num(n.text.clone())),
            _ => self.sub(g, |q| q.ty()),
        }).collect()
    }

    // ---- statements

    fn whole(&self) -> Node { Node::tree(Kind::Group, self.gpos, self.n.to_vec()) }

    fn macro_shaped(&self) -> bool {
        if !(self.n[0].kind == Kind::Id && !reserved(&self.n[0].text) && self.n.last().unwrap().kind == Kind::Block) { return false; }
        let mut k = 1;
        loop {
            match self.n.get(k) {
                Some(n) if n.kind == Kind::Brackets => k += 1,
                Some(n) if n.kind == Kind::Op && n.text == "." && self.n.get(k + 1).is_some_and(|m| m.kind == Kind::Id) => k += 2,
                Some(n) => return !(n.kind == Kind::Op && ASSIGN.contains(&n.text.as_str())),
                None => return true,
            }
        }
    }

    fn stmt(&mut self) -> Res<Stmt> {
        let t = &self.n[0];
        let pos = t.pos;
        if self.macro_shaped() { return Ok(Stmt { pos, kind: StmtKind::MacroCall(self.whole()) }); }
        self.p = 1;
        let kind = match if t.kind == Kind::Id { t.text.as_str() } else { "" } {
            w @ ("let" | "var") => { let (name, ty, value) = self.decl()?; StmtKind::Let { var: w == "var", name, ty, value } }
            "return" => StmtKind::Return(if self.peek().is_some() { Some(self.expr(0)?) } else { None }),
            "break" => StmtKind::Break,
            "continue" => StmtKind::Continue,
            "while" => StmtKind::While(self.expr(0)?, self.body()?),
            "for" => {
                let n = self.name()?;
                if !self.eat("in") { return self.fail("G005", "expected `in`"); }
                StmtKind::For(n, self.expr(0)?, self.body()?)
            }
            "arena" => {
                if !self.kind(Kind::Id) { return err("G012", pos, "an arena needs a name"); }
                StmtKind::Arena(self.name()?, self.body()?)
            }
            "with" => {
                let n = self.name()?;
                if !self.eat(":") { return self.fail("G005", "a handler is written `with name: Capability:`"); }
                let cpos = self.here();
                let mark = self.peek().map_or(0, |n| n.mark);
                let c = Ty::Path(cpos, self.path()?, if self.kind(Kind::Angles) { self.ty_args()? } else { vec![] }, mark);
                if self.eat("=") { let v = self.expr(0)?; self.done()?; return Ok(Stmt { pos, kind: StmtKind::WithValue(n, c, v) }); }
                let mut fs = vec![];
                for x in self.block()? {
                    let mut q = P::of(x, self.cx);
                    if !q.eat("fn") { return q.fail("G007", "a handler holds only functions"); }
                    fs.push(q.fun()?);
                }
                StmtKind::With(n, c, fs)
            }
            "else" => return err("G008", pos, "`else` without an `if` just before it"),
            _ => {
                self.p = 0;
                let e = self.expr(0)?;
                match self.peek() {
                    Some(o) if o.kind == Kind::Op && ASSIGN.contains(&o.text.as_str()) => {
                        if !place(&self.n[..self.p]) { return err("G013", pos, "this cannot be assigned to"); }
                        self.p += 1;
                        StmtKind::Assign(o.text.clone(), e, self.expr(0)?)
                    }
                    _ => StmtKind::Expr(e),
                }
            }
        };
        self.done()?;
        Ok(Stmt { pos, kind })
    }

    // ---- expressions

    fn mk(&self, pos: Pos, kind: ExprKind) -> Expr { Expr { pos, kind } }

    fn expr(&mut self, lv: usize) -> Res<Expr> {
        let pos = self.here();
        if lv == LEVELS.len() { return self.prefix(); }
        if lv == 2 {
            return if self.eat("not") { let e = self.expr(lv)?; Ok(self.mk(pos, ExprKind::Un("not", Box::new(e)))) } else { self.expr(3) };
        }
        let mut a = self.expr(lv + 1)?;
        let mut n = 0;
        while let Some(o) = self.peek().filter(|o| matches!(o.kind, Kind::Op | Kind::Id) && LEVELS[lv].contains(&o.text.as_str())) {
            if n > 0 && (lv == 3 || lv == 4) { return self.fail("G010", format!("`{}` cannot be chained; add parentheses", o.text)); }
            self.p += 1;
            let b = self.expr(lv + 1)?;
            a = self.mk(o.pos, ExprKind::Bin(o.text.clone(), Box::new(a), Box::new(b)));
            n += 1;
        }
        Ok(a)
    }
    fn prefix(&mut self) -> Res<Expr> {
        let pos = self.here();
        for (o, d) in [("-", "neg"), ("~", "~"), ("&", "&")] {
            if self.eat(o) { let e = self.prefix()?; return Ok(self.mk(pos, ExprKind::Un(d, Box::new(e)))); }
        }
        self.postfix()
    }
    fn postfix(&mut self) -> Res<Expr> {
        if let (Some(ms), Some(n), Some(a)) = (&self.cx.macros, self.peek(), self.n.get(self.p + 1)) {
            if let (Kind::Id, Kind::Parens, Some(m)) = (n.kind, a.kind, ms.get(&n.text)) {
                let b = expand(n, m, a.kids.clone(), self.cx)?;
                let body = stmts(&b.kids, self.cx)?;
                self.cx.leave();
                self.p += 2;
                return self.more(self.mk(n.pos, ExprKind::Do(body)));
            }
        }
        let a = self.primary()?;
        self.more(a)
    }
    fn more(&mut self, mut a: Expr) -> Res<Expr> {
        while let Some(t) = self.peek() {
            let pos = a.pos;
            let b = Box::new(a);
            let kind = match t.kind {
                Kind::Parens => { self.p += 1; ExprKind::Call(b, t.kids.iter().map(|g| self.arg(g)).collect::<Res<_>>()?) }
                Kind::Brackets => {
                    if t.kids.len() != 1 { return self.fail("G007", "an index is one expression"); }
                    self.p += 1;
                    ExprKind::Index(b, Box::new(self.sub(&t.kids[0], |q| q.expr(0))?))
                }
                Kind::Angles => ExprKind::Inst(b, self.ty_args()?),
                _ if self.eat("?") => ExprKind::Try(b),
                _ if self.eat(".") => {
                    if !self.kind(Kind::Id) { return self.fail("G012", "expected a member name"); }
                    ExprKind::Field(b, self.take().text.clone())
                }
                _ => return Ok(*b),
            };
            a = Expr { pos, kind };
        }
        Ok(a)
    }
    fn arg(&self, g: &'a Node) -> Res<Arg> {
        self.sub(g, |q| {
            let label = if q.kind(Kind::Id) && q.is_at(":", 1) { q.p += 2; Some(q.n[0].text.clone()) } else { None };
            Ok(Arg { label, value: q.expr(0)? })
        })
    }
    fn primary(&mut self) -> Res<Expr> {
        let Some(t) = self.peek() else { return self.fail("G002", "expected an expression"); };
        let text = || t.text.clone();
        let kind = match t.kind {
            Kind::Num => { self.p += 1; ExprKind::Num(text()) }
            Kind::Str => { self.p += 1; ExprKind::Str(text()) }
            Kind::Char => { self.p += 1; ExprKind::Char(text()) }
            Kind::Parens => {
                self.p += 1;
                match &t.kids[..] { [] => ExprKind::Unit, [g] => return self.sub(g, |q| q.expr(0)), _ => return err("G002", t.pos, "there are no tuples") }
            }
            Kind::Brackets => { self.p += 1; ExprKind::List(t.kids.iter().map(|g| self.sub(g, |q| q.expr(0))).collect::<Res<_>>()?) }
            Kind::Op if t.text == "$" => return self.fail("G009", "`$` only works inside `quote:`"),
            Kind::Op if t.text == "!" => return self.fail("G002", "write `not` instead of `!`"),
            Kind::Id => {
                self.p += 1;
                match t.text.as_str() {
                    "true" => ExprKind::Bool(true),
                    "false" => ExprKind::Bool(false),
                    w if !reserved(w) => ExprKind::Id(Name { s: text(), mark: t.mark, pos: t.pos }),
                    "if" => return self.if_(t.pos),
                    "match" => {
                        let e = self.expr(0)?;
                        let gs = self.block()?;
                        let (mut arms, mut i) = (vec![], 0);
                        while i < gs.len() {
                            let mut q = P { n: &gs[i].kids, p: 0, gpos: gs[i].pos, sibs: Some(gs), idx: i, cx: self.cx };
                            arms.push(q.arm()?);
                            i = q.idx + 1;
                        }
                        ExprKind::Match(Box::new(e), arms)
                    }
                    "fn" => {
                        let name = Name { s: "fn".into(), mark: 0, pos: t.pos };
                        ExprKind::Lambda(Box::new(Fun { name, generics: vec![], params: self.params()?, ret: self.result()?, body: self.body()? }))
                    }
                    "comptime" => {
                        if self.kind(Kind::Parens) {
                            let a = self.take();
                            let [g] = &a.kids[..] else { return err("G002", a.pos, "`comptime(...)` takes one expression"); };
                            ExprKind::Comptime(self.cx.fresh(), Box::new(self.sub(g, |q| q.expr(0))?))
                        } else { let b = self.body()?; ExprKind::Comptime(self.cx.fresh(), Box::new(self.mk(t.pos, ExprKind::Do(b)))) }
                    }
                    "quote" => {
                        let b = Node::tree(Kind::Block, t.pos, self.block()?.to_vec());
                        let mut holes = vec![];
                        if self.cx.macros.is_some() { self.holes(&b, &mut holes)?; }
                        ExprKind::Quote(b, holes)
                    }
                    _ => { self.p -= 1; return self.fail("G002", format!("expected an expression, found `{}`", t.text)); }
                }
            }
            _ => return self.fail("G002", "expected an expression"),
        };
        Ok(self.mk(t.pos, kind))
    }
    /// Parses the `$` expressions of a quote. `hole_at` finds them again in the same order.
    fn holes(&self, n: &Node, out: &mut Vec<(bool, Expr)>) -> Res<()> {
        let mut i = 0;
        while i < n.kids.len() {
            if is_dollar(&n.kids[i]) {
                let Some((used, many, v)) = hole_at(&n.kids, i) else { return err("G009", n.kids[i].pos, "write `$name`, `$(expression)` or `$..list`"); };
                let e = match v.kind {
                    Kind::Id => { if reserved(&v.text) { return err("G011", v.pos, format!("`{}` is a reserved word", v.text)); } Expr { pos: v.pos, kind: ExprKind::Id(Name { s: v.text.clone(), mark: v.mark, pos: v.pos }) } }
                    _ => { let [g] = &v.kids[..] else { return err("G002", v.pos, "`$(...)` takes one expression") }; let mut q = P::of(g, self.cx); let e = q.expr(0)?; q.done()?; e }
                };
                out.push((many, e));
                i += used;
            } else { self.holes(&n.kids[i], out)?; i += 1; }
        }
        Ok(())
    }
    fn if_(&mut self, pos: Pos) -> Res<Expr> {
        let (c, b) = (self.expr(0)?, self.body()?);
        let mut e = None;
        if let (Some(sibs), None) = (self.sibs, self.peek()) {
            if let Some(g) = sibs.get(self.idx + 1) {
                let mut q = P { n: &g.kids, p: 0, gpos: g.pos, sibs: Some(sibs), idx: self.idx + 1, cx: self.cx };
                if q.eat("else") {
                    let ipos = q.here();
                    e = Some(Box::new(if q.eat("if") { Else::If(q.if_(ipos)?) } else { Else::Block(q.body()?) }));
                    q.done()?;
                    self.idx = q.idx;
                }
            }
        }
        Ok(self.mk(pos, ExprKind::If(Box::new(c), b, e)))
    }

    // ---- match arms

    fn arm(&mut self) -> Res<Arm> {
        let arrow = self.n.iter().position(|x| x.kind == Kind::Op && x.text == "->");
        let last = self.n.len() - 1;
        if arrow.is_none() && self.n[last].kind != Kind::Block { return err("G004", self.gpos, "an arm is `pattern -> value`, or `pattern:` and a block"); }
        let mut head = P::new(&self.n[..arrow.unwrap_or(last)], self.gpos, self.cx);
        let pat = head.pattern()?;
        let guard = if head.eat("if") { Some(head.expr(0)?) } else { None };
        head.done()?;
        let body = if let Some(a) = arrow { self.p = a + 1; ArmBody::Expr(self.expr(0)?) } else { self.p = last; ArmBody::Block(self.body()?) };
        self.done()?;
        Ok(Arm { pos: self.gpos, pat, guard, body })
    }
    fn lit(&mut self) -> Option<Expr> {
        let t = self.peek()?;
        let neg = self.is("-") && self.kind_at(Kind::Num, 1);
        if neg { self.p += 1; let k = ExprKind::Num(format!("-{}", self.take().text)); return Some(self.mk(t.pos, k)); }
        let k = match t.kind {
            Kind::Num => ExprKind::Num(t.text.clone()), Kind::Str => ExprKind::Str(t.text.clone()), Kind::Char => ExprKind::Char(t.text.clone()),
            Kind::Id if t.text == "true" || t.text == "false" => ExprKind::Bool(t.text == "true"),
            _ => return None,
        };
        self.p += 1;
        Some(self.mk(t.pos, k))
    }
    /// Whether the pattern is a list of literals and names with at least one literal. Without one, the checker finds out
    /// whether the names are constants or types.
    fn has_literal(&mut self) -> bool {
        let start = self.p;
        let hit = loop {
            if self.lit().is_some() { break true; }
            if self.const_name().is_none() || !self.eat("|") { break false; }
        };
        self.p = start;
        hit
    }
    /// `NAME` or `module.NAME`
    fn const_name(&mut self) -> Option<Expr> {
        let t = self.peek().filter(|t| t.kind == Kind::Id && !reserved(&t.text))?;
        let mut n = Name { s: t.text.clone(), mark: t.mark, pos: t.pos };
        self.p += 1;
        while self.is(".") && self.kind_at(Kind::Id, 1) { self.p += 1; n.s += "."; n.s += &self.take().text; }
        Some(self.mk(n.pos, ExprKind::Id(n)))
    }
    fn pattern(&mut self) -> Res<Pat> {
        if self.eat("_") { return Ok(Pat::Any); }
        if self.has_literal() {
            let mut ls = vec![];
            loop {
                let Some(l) = self.lit().or_else(|| self.const_name()) else { return self.fail("G004", "expected a literal or a constant"); };
                ls.push(l);
                if !self.eat("|") { return Ok(Pat::Lits(ls)); }
            }
        }
        if self.kind(Kind::Id) && self.is_at(":", 1) {
            let n = self.name()?;
            self.p += 1;
            return Ok(Pat::Bind(n, if self.eat("_") { None } else { Some(self.ty()?) }));
        }
        match self.peek() {
            Some(t) if !matches!(t.kind, Kind::Op | Kind::Dir | Kind::Braces) && !(t.kind == Kind::Id && reserved(&t.text) && t.text != "cap" && t.text != "fn") => Ok(Pat::Is(self.ty()?)),
            _ => self.fail("G004", "expected a pattern"),
        }
    }
}

/// For a `$` at `i`: how many nodes it takes, whether it is `$..`, and the name or parentheses.
pub fn hole_at(ns: &[Node], i: usize) -> Option<(usize, bool, &Node)> {
    let many = ns.get(i + 1).is_some_and(|n| n.kind == Kind::Op && n.text == "..");
    let k = i + 1 + many as usize;
    ns.get(k).filter(|v| matches!(v.kind, Kind::Id | Kind::Parens)).map(|v| (k + 1 - i, many, v))
}

fn place(ns: &[Node]) -> bool {
    if ns[0].kind != Kind::Id || reserved(&ns[0].text) { return false; }
    let mut k = 1;
    while k < ns.len() {
        if ns[k].kind == Kind::Brackets { k += 1 }
        else if ns[k].text == "." && ns.get(k + 1).is_some_and(|n| n.kind == Kind::Id) { k += 2 }
        else { return false; }
    }
    true
}

/// One line for the test suites: the tree, or the error code and position.
pub fn outcome(layer: &str, src: &str) -> String {
    let tree = |src| -> Result<String, Error> {
        let top = crate::reader::read(src, 0)?;
        if layer == "reader" { return Ok(top.to_string()); }
        let items = parse(&top, &Cx::default())?;
        Ok(std::iter::once("(file".to_string()).chain(items.iter().map(Item::show)).collect::<Vec<_>>().join(" ") + ")")
    };
    match tree(src) { Ok(t) => format!("tree {t}"), Err(e) => format!("error {} {}:{}", e.code, e.pos.line, e.pos.col) }
}
