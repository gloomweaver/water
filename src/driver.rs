//! Loads modules, and turns IR into a program with qbe and the C compiler.
use crate::ast::*;
use crate::gen::{Decl, Gen, Module};
use crate::parser::{collect_macros, parse, Cx};
use crate::reader::{err, read, Error, Pos, Res};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::{env, fs};

const PRELUDE: &str = include_str!("../std/prelude.water");
const RUNTIME: &str = include_str!("../runtime/rt.c");
/// Modules whose contents are in the prelude.
const IN_PRELUDE: &[&str] = &["std.core", "std.fs", "std.sync", "std.mem", "std.test"];

pub struct Source { pub path: String, pub text: String }
#[derive(Default)]
pub struct Loader { pub files: Vec<Source>, mods: Vec<Module>, done: HashMap<String, usize>, root: PathBuf, loading: Vec<String> }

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
        Ok(std::mem::take(&mut self.mods))
    }
    fn module(&mut self, name: &str, path: String, text: String) -> Res<usize> {
        let file = self.files.len() as u32;
        self.files.push(Source { path, text });
        let top = read(&self.files[file as usize].text, file)?;
        let mut macros = HashMap::new();
        collect_macros(&top, &mut macros);
        let items = parse(&top, &Cx { macros: Some(macros), ..Default::default() })?;
        let mut m = Module { name: name.into(), ..Default::default() };
        for it in items {
            let (n, d) = match it {
                Item::Import(pos, p, a) => {
                    let alias = a.map_or(p.rsplit('.').next().unwrap().to_string(), |n| n.s);
                    let k = self.import(&p, pos)?;
                    m.imports.insert(alias, k);
                    continue;
                }
                Item::CImport(pos, ..) => return err("E199", pos, "`#import` of C headers is not implemented yet"),
                Item::Test(p, n, ps, b) => { m.tests.push((p, n, ps, b)); continue; }
                Item::Macro(..) => continue,
                Item::MacroCall(g) => return err("E091", g.pos, "no such macro"),
                Item::Fun(f) => (f.name.clone(), Decl::Fun(Rc::new(f))),
                Item::Cap(n, g, fs) => (n, Decl::Cap(Rc::new((g, fs)))),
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
            if crate::gen::prim(&n.s).is_some() || ["print", "eprint", "str", "assert", "panic", "SoA", "Task", "Self"].contains(&n.s.as_str()) { return err("E122", n.pos, format!("`{}` is built in", n.s)); }
            if m.decls.insert(n.s.clone(), d).is_some() { return err("E122", n.pos, format!("`{}` is declared twice", n.s)); }
        }
        self.mods.push(m);
        Ok(self.mods.len() - 1)
    }
    fn import(&mut self, p: &str, pos: Pos) -> Res<usize> {
        if IN_PRELUDE.contains(&p) { return Ok(0); }
        if p.starts_with("std.") { return err("E199", pos, format!("`{p}` is not written yet")); }
        if let Some(k) = self.done.get(p) { return Ok(*k); }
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
        format!("{}:{}:{}: error[{}]: {}\n  {line}\n  {}^", f.path, e.pos.line, e.pos.col, e.code, e.msg, " ".repeat(e.pos.col.saturating_sub(1) as usize))
    }
}

/// The program's IR, or a printed error.
pub fn compile(main: &Path, tests: bool, check_only: bool) -> Result<String, String> {
    let mut l = Loader::default();
    let r = l.load(main).and_then(|mods| Gen::new(mods, l.files.iter().map(|f| f.path.clone()).collect()).program(tests, check_only));
    r.map_err(|e| l.show(&e))
}

fn tool(cmd: &mut Command) -> Result<(), String> {
    let name = cmd.get_program().to_string_lossy().to_string();
    let out = cmd.output().map_err(|e| format!("cannot run {name}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{name} failed. This is a bug in the Water compiler.\n{}", String::from_utf8_lossy(&out.stderr))) }
}

pub fn build(ir: &str, exe: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let cc = env::var("CC").unwrap_or("cc".into());
    let cache = env::var("XDG_CACHE_HOME").map(PathBuf::from).or_else(|_| env::var("HOME").map(|h| PathBuf::from(h).join(".cache"))).unwrap_or(env::temp_dir()).join("water");
    fs::create_dir_all(&cache).map_err(io)?;
    // FNV-1a, to compile the runtime again only when it changes.
    let hash = RUNTIME.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let rt = cache.join(format!("rt-{hash:x}.o"));
    let dir = cache.join(format!("build-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(io)?;
    let run = || {
        if !rt.exists() {
            let (c, o) = (dir.join("rt.c"), dir.join("rt.o"));
            fs::write(&c, RUNTIME).map_err(io)?;
            tool(Command::new(&cc).args(["-O2", "-c", "-o"]).arg(&o).arg(&c))?;
            fs::rename(&o, &rt).map_err(io)?;
        }
        let (ssa, asm) = (dir.join("out.ssa"), dir.join("out.s"));
        fs::write(&ssa, ir).map_err(io)?;
        tool(Command::new("qbe").arg("-o").arg(&asm).arg(&ssa))?;
        tool(Command::new(&cc).arg("-o").arg(exe).arg(&asm).arg(&rt).args(["-lpthread", "-lm"]))
    };
    let r = run();
    if env::var("WATER_KEEP").is_err() { let _ = fs::remove_dir_all(&dir); }
    r
}
