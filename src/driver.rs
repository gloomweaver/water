//! Loads modules, runs macros and `comptime` code, and turns IR into a program with qbe and the C compiler.
use crate::ast::*;
use crate::cimport;
use crate::gen::{encode, Decl, Entry, Gen, Module};
use crate::parser::{collect_macros, parse, Cx, Macro};
use crate::reader::{err, read, Error, Kind, Node, Pos, Res};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::Duration;
use std::{env, fs};

const PRELUDE: &str = include_str!("../std/prelude.water");
/// Library modules that programs import.
const STD: &[(&str, &str)] = &[("std.json", include_str!("../std/json.water")), ("std.bytes", include_str!("../std/bytes.water")), ("std.cli", include_str!("../std/cli.water")), ("std.http", include_str!("../std/http.water")),
    ("std.io", include_str!("../std/io.water")), ("std.mem", include_str!("../std/mem.water")), ("std.path", include_str!("../std/path.water")), ("std.random", include_str!("../std/random.water"))];
const RUNTIME: &str = include_str!("../runtime/rt.c");
/// Modules whose contents are in the prelude.
const IN_PRELUDE: &[&str] = &["std.core", "std.fs", "std.sync", "std.net", "std.test"];

/// How long one macro call or one `comptime` value may take.
pub const LIMIT: Duration = Duration::from_secs(10);

pub struct Source { pub path: String, pub text: String }
type Log = Rc<RefCell<Vec<(u32, Pos, String, Macro)>>>;
type Procs = Rc<RefCell<HashMap<(usize, String), Proc>>>;
#[derive(Default)]
pub struct Loader {
    pub files: Vec<Source>, mods: Vec<Module>, macros: Vec<HashMap<String, Macro>>, done: HashMap<String, usize>, root: PathBuf, loading: Vec<String>,
    marks: Rc<Cell<u32>>, log: Log, procs: Procs, flags: Vec<String>, limit: Duration,
}

impl Loader {
    /// Reads `main` and everything it imports. The prelude is first and the main module is last.
    pub fn load(&mut self, main: &Path) -> Res<Vec<Module>> {
        self.module("", "std/prelude.water".into(), PRELUDE.into())?;
        self.root = main.parent().unwrap_or(Path::new("")).into();
        let path = main.display().to_string();
        let text = match fs::read_to_string(main) {
            Ok(t) => t,
            Err(e) => { self.files.push(Source { path, text: String::new() }); return err("E000", Pos { file: 1, line: 1, col: 1 }, e.to_string()); }
        };
        self.module("main", path, text)?;
        Ok(self.mods.clone())
    }
    fn module(&mut self, name: &str, path: String, text: String) -> Res<usize> {
        let file = self.files.len() as u32;
        self.files.push(Source { path: path.clone(), text });
        let top = read(&self.files[file as usize].text, file)?;
        // Imports come first, because macros from other modules decide how the rest parses.
        let is_import = |g: &&Node| g.kids.first().is_some_and(|k| k.text == "import" || k.text == "#import");
        let imports = Node { kids: top.kids.iter().filter(is_import).cloned().collect(), ..top.clone() };
        let mut m = Module { name: name.into(), ..Default::default() };
        let mut macros: HashMap<String, Macro> = HashMap::new();
        for it in parse(&imports, &Cx::default())? {
            let (k, pos, p, a) = match it {
                Item::Import(pos, p, a) => (self.import(&p, pos)?, pos, p, a),
                Item::CImport(pos, h, a) => { let h = h.trim_matches('"').to_string(); let stem = Path::new(&h).file_stem().map_or(String::new(), |s| s.to_string_lossy().into()); (self.c_import(&h, &path, pos)?, pos, stem, a) }
                _ => continue,
            };
            for (n, mac) in &self.macros[k] {
                if macros.insert(n.clone(), mac.clone()).is_some_and(|old| old.module != k) { return err("E122", pos, format!("macro `{n}` comes from two imported modules")); }
            }
            let alias = a.map_or_else(|| Name { s: p.rsplit('.').next().unwrap().into(), mark: 0, pos }, |n| n);
            if m.imports.insert(alias.s.clone(), k).is_some_and(|old| old != k) { return err("E122", pos, format!("two modules are imported as `{}`", alias.s)); }
        }
        let me = self.mods.len();
        let mut own = HashMap::new();
        collect_macros(&top, me, &mut own);
        macros.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
        let host = Rc::new(Host { mods: self.mods.clone(), me: m.clone(), top: top.clone(), macros: macros.clone(), marks: self.marks.clone(), log: self.log.clone(), procs: self.procs.clone(), files: self.names(), limit: self.limit });
        let cx = Cx { macros: Some(macros), host: Some(Box::new(move |n, mac, args, mark| host.call(n, mac, args, mark))), marks: self.marks.clone(), log: self.log.clone(), ..Default::default() };
        for it in parse(&top, &cx)? { add_item(&mut m, it)?; }
        self.mods.push(m);
        self.macros.push(own);
        Ok(me)
    }
    fn names(&self) -> Vec<String> { self.files.iter().map(|f| f.path.clone()).collect() }
    fn c_import(&mut self, h: &str, from: &str, pos: Pos) -> Res<usize> {
        let dir = Path::new(from).parent().unwrap_or(Path::new(""));
        let key = format!("#{} {h}", dir.display());
        if let Some(k) = self.done.get(&key) { return Ok(*k); }
        let decls = cimport::import(h, dir, &self.flags, &format!("#{h}#{}", self.mods.len()), pos).or_else(|e| err("E123", pos, e))?;
        self.mods.push(Module { name: format!("#{h}#{}", self.mods.len()), decls, ..Default::default() });
        self.macros.push(HashMap::new());
        self.done.insert(key, self.mods.len() - 1);
        Ok(self.mods.len() - 1)
    }
    fn import(&mut self, p: &str, pos: Pos) -> Res<usize> {
        if IN_PRELUDE.contains(&p) { return Ok(0); }
        if let Some(k) = self.done.get(p) { return Ok(*k); }
        if let Some((_, text)) = STD.iter().find(|m| m.0 == p) {
            let k = self.module(p, p.replace('.', "/") + ".water", (*text).into())?;
            self.done.insert(p.into(), k);
            return Ok(k);
        }
        if p.starts_with("std.") { return err("E199", pos, format!("`{p}` is not written yet")); }
        if self.loading.iter().any(|x| x == p) { return err("E123", pos, format!("`{p}` imports itself, directly or through another module")); }
        let path = self.root.join(p.replace('.', "/")).with_extension("water");
        let text = fs::read_to_string(&path).or_else(|e| err("E123", pos, format!("cannot read module `{p}` from {}: {e}", path.display())))?;
        self.loading.push(p.into());
        let k = self.module(p, path.display().to_string(), text)?;
        self.loading.pop();
        self.done.insert(p.into(), k);
        Ok(k)
    }
    /// `path:line:col: error[code]: message`, with the source line.
    pub fn show(&self, e: &Error) -> String {
        let f = &self.files[e.pos.file as usize];
        let line = f.text.lines().nth(e.pos.line.saturating_sub(1) as usize).unwrap_or("");
        // Code from a macro carries the position of the macro call.
        let note = self.log.borrow().iter().rev().find(|(_, call, ..)| *call == e.pos).map_or(String::new(), |(_, _, n, m)| format!("\n{}:{}:{}: note: macro `{n}` is defined here", self.files[m.pos.file as usize].path, m.pos.line, m.pos.col));
        format!("{}:{}:{}: error[{}]: {}\n  {line}\n  {}^{note}", f.path, e.pos.line, e.pos.col, e.code, e.msg, " ".repeat(e.pos.col.saturating_sub(1) as usize))
    }
}

/// Adds one declaration to a module.
fn add_item(m: &mut Module, it: Item) -> Res<()> {
    let (n, d) = match it {
        Item::Import(..) | Item::CImport(..) => return Ok(()),
        Item::Test(p, n, ps, b) => { m.tests.push((p, n, ps, b)); return Ok(()); }
        Item::Macro(n, ps, body) => {
            let ast = || Ty::Path(n.pos, "Ast".into(), vec![], 0);
            let params = ps.into_iter().map(|name| Param { name, mode: None, ty: Some(ast()) }).collect();
            let f = Fun { name: n.clone(), generics: vec![], params, ret: ast(), body };
            if m.decls.insert(format!("macro!{}", n.s), Decl::Fun(Rc::new(f))).is_some() { return err("E122", n.pos, format!("macro `{}` is declared twice", n.s)); }
            return Ok(());
        }
        Item::MacroCall(g) => return err("E091", g.pos, "no such macro"),
        Item::Fun(f) => (f.name.clone(), Decl::Fun(Rc::new(f))),
        Item::Cap(n, g, fs) => (n, Decl::Cap(Rc::new((g, fs)))),
        Item::Bundle(n, ms) => (n, Decl::Bundle(Rc::new(ms))),
        Item::Alias(n, g, t) => (n, Decl::Alias(Rc::new((g, t)))),
        Item::Const(n, t, e) => (n, Decl::Const(Rc::new((t, e)))),
        Item::Struct(n, g, ms) => {
            let (mut fields, mut funs) = (vec![], HashMap::new());
            for x in ms {
                match x {
                    Member::Field(f) => { if fields.iter().any(|g: &Field| g.name.s == f.name.s) { return err("E122", f.name.pos, format!("field `{}` is declared twice", f.name.s)); } fields.push(f) }
                    Member::Fun(f) => { let (n, p) = (f.name.s.clone(), f.name.pos); if funs.insert(n.clone(), Rc::new(f)).is_some() { return err("E122", p, format!("function `{n}` is declared twice")); } }
                }
            }
            (n, Decl::Struct(Rc::new((g, fields, funs))))
        }
    };
    if crate::gen::prim(&n.s).is_some() || ["print", "dbg", "str", "fields_of", "assert", "panic", "SoA", "Chan", "Array", "Simd", "Mask", "Self"].contains(&n.s.as_str()) { return err("E122", n.pos, format!("`{}` is built in", n.s)); }
    // A name that a macro introduced is visible only to code from the same expansion.
    let key = if n.mark > 0 { format!("{}'{}", n.s, n.mark) } else { n.s.clone() };
    if m.decls.insert(key, d).is_some() { return err("E122", n.pos, format!("`{}` is declared twice", n.s)); }
    Ok(())
}

/// Runs the macros that one module can call. Each such macro becomes a program that stays alive to answer calls.
struct Host { mods: Vec<Module>, me: Module, top: Node, macros: HashMap<String, Macro>, marks: Rc<Cell<u32>>, log: Log, procs: Procs, files: Vec<String>, limit: Duration }
struct Proc { limit: Duration, child: Child, out: Receiver<Vec<u8>> }
impl Drop for Proc { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

impl Host {
    fn call(&self, name: &Node, m: &Macro, args: &[Node], mark: u32) -> Res<Node> {
        let key = (m.module, name.text.clone());
        // A module is parsed once, so its macros keep their meaning for the whole compilation.
        if !self.procs.borrow().contains_key(&key) { let p = self.start(m, name)?; self.procs.borrow_mut().insert(key.clone(), p); }
        let mut b = vec![];
        for v in [0, mark, name.mark, name.pos.file, name.pos.line, name.pos.col, args.len() as u32] { b.extend(v.to_le_bytes()); }
        for a in args { encode(a, None, &mut b); }
        let mut procs = self.procs.borrow_mut();
        let r = procs.get_mut(&key).unwrap().ask(Some(&b));
        match r {
            Ok(r) => match answer(&r) { Ok(b) => Ok(decode(&mut &b[..])), Err((pos, msg)) => { procs.remove(&key); err("E094", pos, msg) } },
            Err(e) => { procs.remove(&key); err("E094", name.pos, format!("macro `{}` {e}", name.text)) }
        }
    }
    fn start(&self, m: &Macro, name: &Node) -> Res<Proc> {
        let (mut mods, mut skipped) = (self.mods.clone(), HashMap::new());
        if m.module == mods.len() {
            // The macro's own module is not parsed yet. Items that need a compiled macro themselves are left out.
            let cx = Cx { macros: Some(self.macros.clone()), marks: self.marks.clone(), log: self.log.clone(), ..Default::default() };
            let mut me = self.me.clone();
            for g in &self.top.kids {
                let one = Node { kids: vec![g.clone()], ..self.top.clone() };
                cx.depth.set(0);
                let r = parse(&one, &cx).and_then(|its| its.into_iter().try_for_each(|it| add_item(&mut me, it)));
                if let (Err(e), Some(n)) = (r, g.kids.get(1)) { skipped.insert(n.text.clone(), e); }
            }
            if let Some(e) = skipped.remove(&name.text) { return Err(e); }
            mods.push(me);
        }
        let marks = mark_mods(&self.log);
        let ir = Gen::new(mods, self.files.clone(), marks, None, false).program(Entry::Macro(m.module, &name.text)).map_err(|e| {
            // An unknown name may be one of the items left out above.
            let why = e.msg.split('`').nth(1).and_then(|n| skipped.remove(n));
            match (e.code, why) { ("E101", Some(w)) => w, _ => e }
        })?.ir;
        Proc::start(&ir, self.limit).or_else(|e| err("E094", name.pos, e))
    }
}

/// The module that each expansion's macro comes from.
fn mark_mods(log: &Log) -> HashMap<u32, usize> { log.borrow().iter().map(|(k, _, _, m)| (*k, m.module)).collect() }

impl Proc {
    /// Builds a compile-time program, or finds it in the cache, and starts it.
    fn start(ir: &str, limit: Duration) -> Result<Proc, String> {
        let dir = cache()?;
        let exe = dir.join(format!("ct-{:x}-{:x}", fnv(ir.as_bytes()), fnv(RUNTIME.as_bytes())));
        if !exe.exists() {
            prune(&dir);
            let tmp = dir.join(format!("ct-new-{}", std::process::id()));
            // `comptime` code cannot call C, but the rest of the program may mention C libraries.
            let lazy = if cfg!(target_os = "macos") { "-Wl,-undefined,dynamic_lookup" } else { "-Wl,--unresolved-symbols=ignore-all" };
            build(ir, &tmp, &[lazy.into()], quick())?;
            fs::rename(&tmp, &exe).map_err(|e| e.to_string())?;
        }
        let mut child = Command::new(&exe).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
        let mut o = child.stdout.take().unwrap();
        let (tx, out) = channel();
        std::thread::spawn(move || {
            let mut n = [0; 4];
            while o.read_exact(&mut n).is_ok() {
                let mut b = vec![0; u32::from_le_bytes(n) as usize];
                if o.read_exact(&mut b).is_err() || tx.send(b).is_err() { break; }
            }
        });
        Ok(Proc { limit, child, out })
    }
    fn ask(&mut self, b: Option<&[u8]>) -> Result<Vec<u8>, String> {
        if let Some(b) = b {
            let i = self.child.stdin.as_mut().unwrap();
            let _ = i.write_all(&(b.len() as u32).to_le_bytes()).and_then(|_| i.write_all(b)).and_then(|_| i.flush());
        }
        self.out.recv_timeout(self.limit).map_err(|e| match e {
            RecvTimeoutError::Timeout => { let n = self.limit.as_secs(); format!("did not finish within {n} second{}; `--macro-timeout=SECONDS` changes the limit", if n == 1 { "" } else { "s" }) },
            RecvTimeoutError::Disconnected => "crashed, perhaps because it recursed too deeply".to_string(),
        })
    }
}
fn u32_at(b: &[u8], i: usize) -> u32 { u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()) }
/// The payload, or where and why the program stopped.
fn answer(b: &[u8]) -> Result<Vec<u8>, (Pos, String)> {
    if u32_at(b, 0) == 0 { return Ok(b[4..].to_vec()); }
    Err((Pos { file: u32_at(b, 1), line: u32_at(b, 2), col: u32_at(b, 3) }, String::from_utf8_lossy(&b[16..]).into()))
}
fn decode(b: &mut &[u8]) -> Node {
    const KINDS: [Kind; 13] = [Kind::Id, Kind::Num, Kind::Str, Kind::Char, Kind::Op, Kind::Dir, Kind::Parens, Kind::Brackets, Kind::Braces, Kind::Angles, Kind::Block, Kind::Group, Kind::Top];
    let v: Vec<u32> = (0..6).map(|i| u32_at(b, i)).collect();
    *b = &b[24..];
    let mut n = Node::tree(KINDS[v[0] as usize], Pos { file: v[1], line: v[2], col: v[3] }, vec![]);
    n.mark = v[4];
    if v[0] < 6 { let (t, rest) = b.split_at(v[5] as usize); n.text = String::from_utf8_lossy(t).into(); *b = rest; }
    else { n.kids = (0..v[5]).map(|_| decode(b)).collect(); }
    n
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode { Main, Tests, Check }

/// The program's IR, or a printed error. `flags` are `-I` options for C headers. `limit` is how long one macro call or
/// one piece of `comptime` code may run.
pub fn compile(main: &Path, mode: Mode, release: bool, flags: &[String], limit: Duration) -> Result<String, String> {
    let mut l = Loader { flags: flags.to_vec(), limit, ..Default::default() };
    let r = l.load(main).and_then(|mods| {
        let marks = mark_mods(&l.log);
        let gen = |rs| Gen::new(mods.clone(), l.names(), marks.clone(), rs, release).program(match mode { Mode::Main => Entry::Main, Mode::Tests => Entry::Tests, Mode::Check => Entry::Check });
        let first = gen(None)?;
        if first.sites.is_empty() { return Ok(first.ir); }
        // Run the `comptime` code, then compile again with its results as data.
        let mut p = Proc::start(&first.ir, limit).or_else(|e| err("E130", first.sites[0].pos, e))?;
        let mut rs = HashMap::new();
        for s in first.sites {
            match p.ask(None).map(|b| answer(&b)) {
                Ok(Ok(b)) => { rs.insert(s.key, (s.ty, b)); }
                Ok(Err((_, m))) => return err("E130", s.pos, m),
                Err(e) => return err("E130", s.pos, format!("this code {e}")),
            }
        }
        gen(Some(rs)).map(|o| o.ir)
    });
    r.map_err(|e| l.show(&e))
}

/// The text of a file as `water fmt` writes it.
pub fn format(name: &str, text: &str) -> Result<String, String> {
    let l = Loader { files: vec![Source { path: name.into(), text: text.into() }], ..Default::default() };
    crate::fmt::format(text, 0).map_err(|e| l.show(&e))
}

/// FNV-1a.
fn fnv(b: &[u8]) -> u64 { b.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3)) }
/// Where the compiler keeps programs that it runs. Nobody else may write there.
pub fn cache() -> Result<PathBuf, String> {
    let d = env::var("XDG_CACHE_HOME").map(PathBuf::from).or_else(|_| env::var("HOME").map(|h| PathBuf::from(h).join(".cache"))).map_err(|_| "set HOME or XDG_CACHE_HOME; the compiler runs programs from its cache, so it does not use a shared folder")?.join("water");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}
/// Deletes compile-time programs that are more than a week old.
fn prune(dir: &Path) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(7 * 86400)));
        let name = f.file_name().to_string_lossy().to_string();
        if old && (name.starts_with("ct-") || name.starts_with("run-")) { let _ = fs::remove_file(f.path()); }
    }
}

fn tool(cmd: &mut Command) -> Result<(), String> {
    let name = cmd.get_program().to_string_lossy().to_string();
    let out = cmd.output().map_err(|e| format!("cannot run {name}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{name} failed. This is a bug in the Water compiler.\n{}", String::from_utf8_lossy(&out.stderr))) }
}

/// What turns the IR into machine code. Programs behave the same with each of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Backend { Qbe, Cranelift }
impl Backend {
    pub fn named(n: &str) -> Option<Backend> { match n { "qbe" => Some(Backend::Qbe), "cranelift" => Some(Backend::Cranelift), _ => None } }
    /// The Cranelift backend is a program of its own, next to the compiler. Without it, QBE does the work.
    fn helper() -> PathBuf {
        if let Ok(p) = env::var("WATER_CRANELIFT") { return p.into(); }
        env::current_exe().unwrap_or_default().with_file_name("water-cranelift")
    }
    pub fn quick() -> Backend { if Backend::helper().exists() { Backend::Cranelift } else { Backend::Qbe } }
}
/// The backend for programs that run while the compiler works.
fn quick() -> Backend { env::var("WATER_BACKEND").ok().and_then(|b| Backend::named(&b)).unwrap_or_else(Backend::quick) }

/// `flags` go to the linker.
pub fn build(ir: &str, exe: &Path, flags: &[String], backend: Backend) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let cc = env::var("CC").unwrap_or("cc".into());
    if cfg!(debug_assertions) || env::var("WATER_VERIFY").is_ok() { crate::ir::parse(ir).and_then(|m| crate::ir::verify(&m)).map_err(|e| format!("{e}\nThis is a bug in the Water compiler."))?; }
    let cache = cache()?;
    // The runtime is compiled again only when it changes.
    let rt = cache.join(format!("rt-{:x}.o", fnv(RUNTIME.as_bytes())));
    let dir = cache.join(format!("build-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(io)?;
    let run = || {
        if !rt.exists() {
            let (c, o) = (dir.join("rt.c"), dir.join("rt.o"));
            fs::write(&c, RUNTIME).map_err(io)?;
            tool(Command::new(&cc).args(["-O2", "-c", "-o"]).arg(&o).arg(&c))?;
            fs::rename(&o, &rt).map_err(io)?;
        }
        // Lines of C for calls that need the C compiler. They rarely change, so the result stays in the cache for a while.
        let c = crate::ir::c_part(ir);
        let shims = cache.join(format!("ct-c-{:x}.o", fnv(format!("{cc}\n{c}").as_bytes())));
        if !c.is_empty() && !shims.exists() {
            let (f, o) = (dir.join("shims.c"), dir.join("shims.o"));
            fs::write(&f, &c).map_err(io)?;
            tool(Command::new(&cc).args(["-O2", "-w", "-fno-strict-aliasing", "-fno-builtin", "-c", "-o"]).arg(&o).arg(&f))?;
            fs::rename(&o, &shims).map_err(io)?;
        }
        let code = match backend {
            Backend::Qbe => {
                let (ssa, asm, o) = (dir.join("out.ssa"), dir.join("out.s"), dir.join("out.o"));
                fs::write(&ssa, crate::ir::qbe(ir)).map_err(io)?;
                tool(Command::new("qbe").arg("-o").arg(&asm).arg(&ssa))?;
                // A step of its own, because the linker would write a random name into the program.
                tool(Command::new(&cc).args(["-c", "-o"]).arg(&o).arg(&asm))?;
                o
            }
            Backend::Cranelift => {
                let (text, o) = (dir.join("out.ir"), dir.join("out.o"));
                fs::write(&text, ir).map_err(io)?;
                tool(Command::new(Backend::helper()).arg(&text).arg(&o))?;
                o
            }
        };
        tool(Command::new(&cc).arg("-o").arg(exe).arg(&code).args(Some(&shims).filter(|_| !c.is_empty())).arg(&rt).args(flags).args(["-lpthread", "-lm"]))
    };
    let r = run();
    if env::var("WATER_KEEP").is_err() { let _ = fs::remove_dir_all(&dir); }
    r
}
