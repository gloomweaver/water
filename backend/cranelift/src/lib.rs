//! Turns Water IR (`docs/ir.md`) into machine code with Cranelift: an object file here, or code in memory in `../jit`.
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{self, types, AbiParam, InstBuilder, MemFlags, Signature, StackSlot, StackSlotData, StackSlotKind, Type, UserExternalName, UserFuncName, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module as _, ModuleReloc};
use cranelift_object::{object, ObjectBuilder, ObjectModule};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

pub mod water;
use water::{Bin, Class, Cmp, Data, End, Exact, Fun, Ins, Item, Lane, Mem, Module, Un, Val, Vop};

pub type R<X> = Result<X, String>;
pub fn text(e: impl std::fmt::Debug) -> String { format!("{e:?}") }

fn class(c: Class) -> Type { match c { Class::W => types::I32, Class::L => types::I64, Class::S => types::F32, Class::D => types::F64, Class::V => types::I8X16 } }
fn width(m: Mem) -> Type { match m { Mem::B(_) => types::I8, Mem::H(_) => types::I16, Mem::W(_) => types::I32, Mem::L => types::I64, Mem::S => types::F32, Mem::D => types::F64, Mem::V => types::I8X16 } }
fn lanes(k: Lane) -> Type { match k { Lane::B => types::I8X16, Lane::H => types::I16X8, Lane::W => types::I32X4, Lane::L => types::I64X2, Lane::S => types::F32X4, Lane::D => types::F64X2 } }

/// water-cranelift [--inner] IN.ir OUT.o
pub fn main(mut a: Vec<String>) -> i32 {
    let inner = a.first().is_some_and(|x| x == "--inner");
    if inner { a.remove(0); }
    let [from, to] = &a[..] else { eprintln!("usage: water-cranelift IN.ir OUT.o"); return 2 };
    match std::fs::read_to_string(from).map_err(text).and_then(|s| object(&s, inner)).and_then(|o| std::fs::write(to, o).map_err(text)) { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } }
}

/// What a name stands for. All of them are known before the first function is compiled.
#[derive(Clone)]
pub enum Name { Fun(FuncId, Signature, bool), Data(DataId) }

/// `inner` is for a program that lives inside of another one: its runtime has the prefix `rtw_`, and it starts with `water_inner`.
pub fn object(s: &str, inner: bool) -> R<Vec<u8>> {
    let m = water::parse(s)?;
    let mut flags = settings::builder();
    // Programs that are built for speed use another backend. Optimizing here gains little.
    let verify = if std::env::var("WATER_VERIFY").is_ok() { "true" } else { "false" };
    for (k, v) in [("opt_level", "none"), ("is_pic", "true"), ("unwind_info", "false"), ("enable_probestack", "false"), ("enable_verifier", verify)] { flags.set(k, v).map_err(text)?; }
    let isa = cranelift_native::builder()?.finish(settings::Flags::new(flags)).map_err(text)?;
    let mut o = ObjectModule::new(ObjectBuilder::new(isa.clone(), "water", cranelift_module::default_libcall_names()).map_err(text)?);
    let names = declare(&m, &mut o, inner)?;
    for d in &m.data { data(d, &names, &mut o)?; }
    for c in functions(None, &m, &names, &*isa)? { o.define_function_bytes(c.id, c.align, &c.code, &c.relocs).map_err(text)?; }
    let mut done = o.finish();
    // Cranelift calls the platform unknown when it runs on macOS, and Apple's linker rejects that.
    if cfg!(target_os = "macos") {
        let mut v = object::write::MachOBuildVersion::default();
        (v.platform, v.minos) = (object::macho::PLATFORM_MACOS, 11 << 16);
        done.object.set_macho_build_version(v);
    }
    done.emit().map_err(text)
}

/// Compiles all functions, with several threads if there are many.
pub fn functions<'a>(fuel: Option<i64>, m: &Module<'a>, names: &HashMap<&'a str, Name>, isa: &dyn TargetIsa) -> R<Vec<Compiled>> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8).min(m.funs.len() / 40 + 1);
    let work = || -> R<Vec<(usize, Compiled)>> {
        let (mut cx, mut fcx, mut out) = (Context::new(), FunctionBuilderContext::new(), vec![]);
        loop {
            // A few at a time, so that the threads rarely meet.
            let at = next.fetch_add(8, Ordering::Relaxed);
            if at >= m.funs.len() { return Ok(out); }
            for i in at..m.funs.len().min(at + 8) { out.push((i, function(fuel, &m.funs[i], names, isa, &mut cx, &mut fcx).map_err(|e| format!("${}: {e}", m.funs[i].name))?)); }
        }
    };
    let mut done = std::thread::scope(|s| -> R<Vec<_>> {
        let hs: Vec<_> = (1..threads).map(|_| s.spawn(work)).collect();
        let mut all = work()?;
        for h in hs { all.extend(h.join().map_err(|_| "a thread panicked")??); }
        Ok(all)
    })?;
    // The order of the output must not depend on the threads.
    done.sort_by_key(|d| d.0);
    Ok(done.into_iter().map(|d| d.1).collect())
}

fn signature(params: impl Iterator<Item = Class>, ret: Option<Class>, conv: CallConv) -> Signature {
    let mut s = Signature::new(conv);
    s.params = params.map(|c| AbiParam::new(class(c))).collect();
    s.returns = ret.iter().map(|c| AbiParam::new(class(*c))).collect();
    s
}

pub fn declare<'a>(m: &Module<'a>, o: &mut impl cranelift_module::Module, inner: bool) -> R<HashMap<&'a str, Name>> {
    let outside = |n: &str| if !inner { n.to_string() } else if n == "water_main" { "water_inner".to_string() } else if let Some(n) = n.strip_prefix("rt_") { format!("rtw_{n}") } else { n.to_string() };
    let conv = o.isa().default_call_conv();
    let mut names = HashMap::new();
    for f in &m.funs {
        let s = signature(f.params.iter().map(|p| p.0), f.ret, conv);
        names.insert(f.name, Name::Fun(o.declare_function(&outside(f.name), if f.export { Linkage::Export } else { Linkage::Local }, &s).map_err(text)?, s, true));
    }
    for d in &m.data { names.insert(d.name, Name::Data(o.declare_data(d.name, Linkage::Local, false, false).map_err(text)?)); }
    // Functions of C. The first call tells what they take, and any call that uses the result what they return.
    let mut calls: Vec<(&str, Signature)> = vec![];
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut plain: Vec<&str> = vec![];
    for i in m.funs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.ins) {
        let mut seen = |v: &Val<'a>| if let Val::Sym(n) = v { if !names.contains_key(n) { plain.push(n); } };
        match i {
            Ins::Call(r, to, args) => {
                for a in args { seen(&a.1); }
                let Val::Sym(n) = to else { continue };
                if names.contains_key(n) { continue; }
                let k = *at.entry(n).or_insert_with(|| { calls.push((n, signature(args.iter().map(|a| a.0), None, conv))); calls.len() - 1 });
                if let (Some((_, c)), true) = (r, calls[k].1.returns.is_empty()) { calls[k].1.returns.push(AbiParam::new(class(*c))); }
            }
            Ins::Store(_, v, _) | Ins::Un(_, _, _, v) | Ins::Vec(_, _, _, _, v, _) => seen(v),
            Ins::Bin(_, _, _, a, b) => { seen(a); seen(b); }
            _ => {}
        }
    }
    for i in m.data.iter().flat_map(|d| &d.items) { if let Item::Sym(n) = i { if !names.contains_key(n) { plain.push(n); } } }
    calls.extend(plain.into_iter().filter(|n| !at.contains_key(n)).map(|n| (n, Signature::new(conv))));
    for (n, s) in calls {
        if names.contains_key(n) { continue; }
        names.insert(n, Name::Fun(o.declare_function(&outside(n), Linkage::Import, &s).map_err(text)?, s, false));
    }
    Ok(names)
}

pub fn data(d: &Data, names: &HashMap<&str, Name>, o: &mut impl cranelift_module::Module) -> R<()> {
    let (mut b, mut refs) = (vec![], vec![]);
    for i in &d.items {
        match i { Item::Bytes(x) => b.extend(x), Item::Long(n) => b.extend(n.to_le_bytes()), Item::Zeros(n) => b.resize(b.len() + n, 0), Item::Sym(n) => { refs.push((b.len() as u32, *n)); b.extend([0; 8]); } }
    }
    let mut x = DataDescription::new();
    x.set_align(d.align.into());
    x.define(b.into());
    for (at, n) in refs {
        match &names[n] {
            Name::Fun(id, ..) => { let f = o.declare_func_in_data(*id, &mut x); x.write_function_addr(at, f); }
            Name::Data(id) => { let g = o.declare_data_in_data(*id, &mut x); x.write_data_addr(at, g, 0); }
        }
    }
    let Name::Data(id) = names[d.name] else { unreachable!() };
    o.define_data(id, &x).map_err(text)
}

pub struct Compiled { pub id: FuncId, pub align: u64, pub code: Vec<u8>, pub relocs: Vec<ModuleReloc> }

/// What a register holds.
#[derive(Clone, Copy)]
enum Held {
    None,
    Value(Value),
    /// A comparison, as the single byte that Cranelift gives.
    Flag(Value),
    /// An address on the stack, or some value, plus a number. Computed where it is needed, because loads and stores can add it themselves.
    Slot(u32, i32),
    Plus(Value, i32),
}
/// Memory on the stack. If only plain loads and stores reach it, each part of it becomes a variable.
struct Slot { size: u32, memory: bool, parts: Vec<(i32, Type, Option<Variable>)>, slot: Option<StackSlot> }

struct Tr<'a, 'b> { b: FunctionBuilder<'b>, names: &'a HashMap<&'a str, Name>, held: Vec<Held>, slots: Vec<Slot>, funs: HashMap<&'a str, ir::FuncRef>, datas: HashMap<&'a str, ir::GlobalValue>, conv: CallConv, fuel: Option<i64>,
    /// The operation that the last instruction checked, and its result
    exact: Option<(Bin, Val<'a>, Val<'a>, Value)>,
    /// Whether the processor is an x86-64 that can look up 16 bytes at once
    pshufb: bool }

/// `fuel` is the address of a number that each call and each round of a loop makes smaller. The code stops with a trap below 0.
pub fn function<'a>(fuel: Option<i64>, f: &Fun<'a>, names: &'a HashMap<&'a str, Name>, isa: &dyn TargetIsa, cx: &mut Context, fcx: &mut FunctionBuilderContext) -> R<Compiled> {
    let Name::Fun(id, sig, _) = &names[f.name] else { unreachable!() };
    cx.clear();
    cx.func.signature = sig.clone();
    cx.func.name = UserFuncName::user(0, id.as_u32());
    let mut t = Tr { b: FunctionBuilder::new(&mut cx.func, fcx), names, held: vec![Held::None; f.regs.len()], slots: vec![], funs: HashMap::new(), datas: HashMap::new(), conv: isa.default_call_conv(), fuel, exact: None, pshufb: isa.isa_flags().iter().any(|f| f.name == "has_ssse3" && f.as_bool() == Some(true)) };
    t.body(f)?;
    t.b.finalize();
    let c = cx.compile(isa, &mut ControlPlane::default()).map_err(|e| format!("{:?}", e.inner))?;
    let (code, align, rs) = (c.code_buffer().to_vec(), c.buffer.alignment as u64, c.buffer.relocs().to_vec());
    let relocs = rs.iter().map(|r| ModuleReloc::from_mach_reloc(r, &cx.func, *id)).collect();
    Ok(Compiled { id: *id, align: align.max(4), code, relocs })
}

/// The blocks that can run, each after those that every way to it goes through.
fn order(f: &Fun) -> Vec<usize> {
    let next = |b: usize| match f.blocks[b].end { End::Jmp(a) => vec![a as usize], End::Jnz(_, a, b) => vec![b as usize, a as usize], _ => vec![] };
    let (mut seen, mut out, mut stack) = (vec![false; f.blocks.len()], vec![], vec![(0, next(0))]);
    seen[0] = true;
    while let Some((b, ns)) = stack.last_mut() {
        match ns.pop() {
            Some(n) => if !std::mem::replace(&mut seen[n], true) { stack.push((n, next(n))); },
            None => { out.push(*b); stack.pop(); }
        }
    }
    out.reverse();
    out
}

/// Whether a copy is one of a few words, such as a text or a list. Those can stay in registers.
fn by_words(n: u32) -> bool { n <= 32 && n % 8 == 0 }

impl<'a> Tr<'a, '_> {
    /// Finds the stack memory that can live in registers.
    fn slots(&mut self, f: &Fun<'a>) {
        let mut at: Vec<Option<(u32, i32)>> = vec![None; f.regs.len()];
        for i in &f.blocks[0].ins { if let Ins::Alloc(r, n) = i { at[*r as usize] = Some((self.slots.len() as u32, 0)); self.slots.push(Slot { size: *n, memory: false, parts: vec![], slot: None }); } }
        // Offsets from them. An `add` comes before its uses in this order, too, because the compiler writes it so; others make it memory.
        for b in &f.blocks { for i in &b.ins { if let Ins::Bin(r, Class::L, Bin::Add, Val::Reg(a), Val::Num(n)) = i { if let (Some((s, o)), Ok(n)) = (at[*a as usize], i32::try_from(*n)) { at[*r as usize] = o.checked_add(n).map(|o| (s, o)); } } } }
        let slots = &mut self.slots;
        let mut escape = |v: &Val| if let Val::Reg(r) = v { if let Some((s, _)) = at[*r as usize] { slots[s as usize].memory = true; } };
        let mut uses = vec![];
        for b in &f.blocks {
            for i in &b.ins {
                match i {
                    Ins::Alloc(..) | Ins::Begin(_) | Ins::End(_) => {}
                    Ins::Bin(r, _, _, x, y) => if at[*r as usize].is_none() { escape(x); escape(y); },
                    Ins::Un(_, _, _, x) => escape(x),
                    Ins::Vec(_, _, _, _, x, y) => { escape(x); if let Some(y) = y { escape(y); } }
                    Ins::Load(_, _, m, a) => uses.push((a, 0, width(*m))),
                    Ins::Store(m, v, a) => { escape(v); uses.push((a, 0, width(*m))); }
                    Ins::Blit(a, b, n) if by_words(*n) => for o in (0..*n as i32).step_by(8) { uses.push((a, o, types::I64)); uses.push((b, o, types::I64)); },
                    Ins::Blit(a, b, _) => { escape(a); escape(b); }
                    Ins::Call(_, to, xs) => { escape(to); for x in xs { escape(&x.1); } }
                }
            }
            match &b.end { End::Ret(Some(v)) | End::Jnz(v, ..) => escape(v), _ => {} }
        }
        for (a, more, t) in uses {
            let Val::Reg(r) = a else { continue };
            let Some((s, o)) = at[*r as usize] else { continue };
            let (s, o) = (&mut self.slots[s as usize], o + more);
            if s.memory || s.parts.iter().any(|p| p.0 == o && p.1 == t) { continue; }
            let clash = s.parts.iter().any(|p| o < p.0 + p.1.bytes() as i32 && p.0 < o + t.bytes() as i32);
            if clash || o < 0 || o as u32 + t.bytes() > s.size { s.memory = true; } else { s.parts.push((o, t, None)); }
        }
        // Slots that are never in use at the same time share a room. The code between a `Begin` and its first `End` stands in one piece.
        let mut rooms: Vec<(u32, Vec<usize>)> = vec![];
        let (mut free, mut open): (Vec<usize>, HashMap<u32, usize>) = (vec![], HashMap::new());
        for i in f.blocks.iter().flat_map(|b| &b.ins) {
            let (Ins::Begin(r) | Ins::End(r)) = i else { continue };
            let Some((s, 0)) = at[*r as usize] else { continue };
            if !self.slots[s as usize].memory { continue; }
            if let Ins::End(_) = i { free.extend(open.remove(&s)); continue; }
            let size = self.slots[s as usize].size;
            // The smallest one that is large enough, or else the largest one grows.
            let best = (0..free.len()).min_by_key(|k| { let n = rooms[free[*k]].0; if n >= size { (0, n) } else { (1, u32::MAX - n) } });
            let k = match best { Some(k) => free.swap_remove(k), None => { rooms.push((0, vec![])); rooms.len() - 1 } };
            rooms[k].0 = rooms[k].0.max(size); rooms[k].1.push(s as usize); open.insert(s, k);
        }
        for (size, all) in rooms {
            let room = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3));
            for s in all { self.slots[s].slot = Some(room); }
        }
        for s in &mut self.slots {
            if s.slot.is_some() { continue; }
            if s.memory { s.slot = Some(self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, s.size, 3))); }
            else { for p in &mut s.parts { p.2 = Some(self.b.declare_var(p.1)); } }
        }
        for (r, a) in at.iter().enumerate() { if let Some((s, o)) = a { self.held[r] = Held::Slot(*s, *o); } }
    }
    fn body(&mut self, f: &Fun<'a>) -> R<()> {
        self.slots(f);
        let order = order(f);
        let blocks: Vec<ir::Block> = f.blocks.iter().map(|_| self.b.create_block()).collect();
        let mut before = vec![0; blocks.len()];
        // A block that something behind it jumps to begins a loop.
        let mut at = vec![0; blocks.len()];
        for (i, b) in order.iter().enumerate() { at[*b] = i; }
        let mut heads = vec![false; blocks.len()];
        heads[0] = true;
        for b in &order { let mut to = |a: u32| if at[a as usize] <= at[*b] { heads[a as usize] = true; }; match f.blocks[*b].end { End::Jmp(a) => to(a), End::Jnz(_, a, b) => { to(a); to(b); } _ => {} } }
        for b in &order { match f.blocks[*b].end { End::Jmp(a) => before[a as usize] += 1, End::Jnz(_, a, b) => { before[a as usize] += 1; before[b as usize] += 1; } _ => {} } }
        self.b.append_block_params_for_function_params(blocks[0]);
        for (i, (_, r)) in f.params.iter().enumerate() { self.held[*r as usize] = Held::Value(self.b.block_params(blocks[0])[i]); }
        for b in order {
            let x = &f.blocks[b];
            self.b.switch_to_block(blocks[b]);
            if before[b] == 0 { self.b.seal_block(blocks[b]); }
            if matches!(x.end, End::Hlt) && b > 0 { self.b.set_cold_block(blocks[b]); }
            if let (Some(at), true) = (self.fuel, heads[b]) {
                let at = self.b.ins().iconst(types::I64, at);
                let left = self.b.ins().load(types::I64, MemFlags::trusted(), at, 0);
                let left = self.b.ins().iadd_imm(left, -1);
                self.b.ins().store(MemFlags::trusted(), left, at, 0);
                let empty = self.b.ins().icmp_imm(IntCC::SignedLessThan, left, 0);
                self.b.ins().trapnz(empty, ir::TrapCode::unwrap_user(2));
            }
            for i in &x.ins { self.ins(i)?; }
            match &x.end {
                End::Ret(None) => { self.b.ins().return_(&[]); }
                End::Ret(Some(v)) => { let v = self.val(v, class(f.ret.unwrap())); self.b.ins().return_(&[v]); }
                End::Jmp(a) => { self.b.ins().jump(blocks[*a as usize], &[]); }
                End::Jnz(v, a, b) => {
                    let c = match v { Val::Reg(r) => match self.held[*r as usize] { Held::Flag(v) => v, _ => self.val(v, types::I32) }, _ => self.val(v, types::I32) };
                    self.b.ins().brif(c, blocks[*a as usize], &[], blocks[*b as usize], &[]);
                }
                End::Hlt => { self.b.ins().trap(ir::TrapCode::unwrap_user(1)); }
            }
            let mut left = |b: u32| { let k = &mut before[b as usize]; *k -= 1; if *k == 0 { self.b.seal_block(blocks[b as usize]); } };
            match x.end { End::Jmp(a) => left(a), End::Jnz(_, a, b) => { left(a); left(b); } _ => {} }
        }
        Ok(())
    }
    fn fun(&mut self, n: &'a str) -> ir::FuncRef {
        if let Some(f) = self.funs.get(n) { return *f; }
        let Name::Fun(id, sig, near) = &self.names[n] else { panic!("${n} is no function") };
        let signature = self.b.func.import_signature(sig.clone());
        let name = ir::ExternalName::user(self.b.func.declare_imported_user_function(UserExternalName { namespace: 0, index: id.as_u32() }));
        let f = self.b.func.import_function(ir::ExtFuncData { name, signature, colocated: *near, patchable: false });
        self.funs.insert(n, f);
        f
    }
    fn sym(&mut self, n: &'a str) -> Value {
        let Name::Data(id) = &self.names[n] else { let f = self.fun(n); return self.b.ins().func_addr(types::I64, f) };
        let g = match self.datas.get(n) { Some(g) => *g, None => {
            let name = ir::ExternalName::user(self.b.func.declare_imported_user_function(UserExternalName { namespace: 1, index: id.as_u32() }));
            let g = self.b.func.create_global_value(ir::GlobalValueData::Symbol { name, offset: 0.into(), colocated: true, tls: false });
            self.datas.insert(n, g);
            g
        } };
        self.b.ins().global_value(types::I64, g)
    }
    /// An operand. `t` may be smaller than the register.
    /// The bytes of `a` at the places in `i`, of which the lowest 4 bits count
    fn table(&mut self, a: Value, i: Value) -> Value {
        let low = self.b.ins().iconst(types::I8, 15);
        let low = self.b.ins().splat(types::I8X16, low);
        let i = self.b.ins().band(i, low);
        if !cfg!(target_arch = "x86_64") { return self.b.ins().swizzle(a, i); }
        if self.pshufb { return self.b.ins().x86_pshufb(a, i); }
        // The first processors do not have the instruction, so this goes through memory.
        let s = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 48, 4));
        self.b.ins().stack_store(a, s, 0);
        self.b.ins().stack_store(i, s, 16);
        let from = self.b.ins().stack_addr(types::I64, s, 0);
        for k in 0..16 {
            let n = self.b.ins().stack_load(types::I8, s, 16 + k);
            let n = self.b.ins().uextend(types::I64, n);
            let at = self.b.ins().iadd(from, n);
            let x = self.b.ins().load(types::I8, MemFlags::trusted(), at, 0);
            self.b.ins().stack_store(x, s, 32 + k);
        }
        self.b.ins().stack_load(types::I8X16, s, 32)
    }
    fn val(&mut self, v: &Val<'a>, t: Type) -> Value {
        let x = match v {
            Val::Num(n) => return match t { types::F32 => self.b.ins().f32const(ir::immediates::Ieee32::with_bits(*n as u32)), types::F64 => self.b.ins().f64const(ir::immediates::Ieee64::with_bits(*n as u64)), types::I32 => self.b.ins().iconst(t, *n as u32 as i64), _ => self.b.ins().iconst(t, *n) },
            Val::Sym(n) => self.sym(n),
            Val::Reg(r) => match self.held[*r as usize] {
                Held::Value(v) => v,
                Held::Flag(v) => return self.b.ins().uextend(t, v),
                Held::Slot(s, o) => { let s = self.slots[s as usize].slot.unwrap(); self.b.ins().stack_addr(types::I64, s, o) }
                Held::Plus(v, o) => { let o = self.b.ins().iconst(types::I64, o as i64); self.b.ins().iadd(v, o) }
                Held::None => unreachable!("a register without a value"),
            },
        };
        if t == types::I32 && self.b.func.dfg.value_type(x) == types::I64 { self.b.ins().ireduce(t, x) } else { x }
    }
    fn addr(&mut self, v: &Val<'a>) -> (Value, i32) {
        if let Val::Reg(r) = v { if let Held::Plus(v, o) = self.held[*r as usize] { return (v, o); } }
        (self.val(v, types::I64), 0)
    }
    fn part(&self, a: &Val, more: i32, t: Type) -> Option<Variable> {
        let Val::Reg(r) = a else { return None };
        let Held::Slot(s, o) = self.held[*r as usize] else { return None };
        let o = o + more;
        self.slots[s as usize].parts.iter().find(|p| p.0 == o && p.1 == t).and_then(|p| p.2)
    }
    fn set(&mut self, r: u32, v: Value) { self.held[r as usize] = Held::Value(v); }

    fn ins(&mut self, i: &Ins<'a>) -> R<()> {
        // Memory that C gave out may lie anywhere, so nothing is said about its alignment.
        let mut flags = MemFlags::new();
        flags.set_notrap();
        let exact = self.exact.take();
        match i {
            Ins::Alloc(..) | Ins::Begin(_) | Ins::End(_) => {}
            Ins::Bin(r, c, op, x, y) => {
                let t = class(*c);
                if let Bin::Over(k, signed) = op {
                    let (a, b) = (self.val(x, types::I64), self.val(y, types::I64));
                    let i = self.b.ins();
                    let (v, bad) = match (k, signed) {
                        (Exact::Add, true) => i.sadd_overflow(a, b), (Exact::Sub, true) => i.ssub_overflow(a, b), (Exact::Mul, true) => i.smul_overflow(a, b),
                        (Exact::Add, _) => i.uadd_overflow(a, b), (Exact::Sub, _) => i.usub_overflow(a, b), (Exact::Mul, _) => i.umul_overflow(a, b),
                    };
                    self.exact = Some((match k { Exact::Add => Bin::Add, Exact::Sub => Bin::Sub, Exact::Mul => Bin::Mul }, *x, *y, v));
                    self.held[*r as usize] = Held::Flag(bad);
                    return Ok(());
                }
                if let Some((o, a, b, v)) = exact { if (o, a, b, Class::L) == (*op, *x, *y, *c) { self.set(*r, v); return Ok(()); } }
                if let (Bin::Add, Class::L, Val::Reg(a), Val::Num(n)) = (op, c, x, y) {
                    if let Held::Slot(..) = self.held[*r as usize] { return Ok(()); }
                    if let Ok(n) = i32::try_from(*n) {
                        if let Held::Plus(v, o) = self.held[*a as usize] { if let Some(o) = o.checked_add(n) { self.held[*r as usize] = Held::Plus(v, o); return Ok(()); } }
                        let v = self.val(x, types::I64);
                        self.held[*r as usize] = Held::Plus(v, n);
                        return Ok(());
                    }
                }
                if let Bin::Cmp(k, c) = op {
                    let (a, b) = (self.val(x, class(*c)), self.val(y, class(*c)));
                    let v = if matches!(c, Class::S | Class::D) {
                        let k = match k { Cmp::Eq => FloatCC::Equal, Cmp::Ne => FloatCC::NotEqual, Cmp::Slt => FloatCC::LessThan, Cmp::Sle => FloatCC::LessThanOrEqual, Cmp::Sgt => FloatCC::GreaterThan, _ => FloatCC::GreaterThanOrEqual };
                        self.b.ins().fcmp(k, a, b)
                    } else {
                        let k = match k {
                            Cmp::Eq => IntCC::Equal, Cmp::Ne => IntCC::NotEqual, Cmp::Slt => IntCC::SignedLessThan, Cmp::Sle => IntCC::SignedLessThanOrEqual, Cmp::Sgt => IntCC::SignedGreaterThan, Cmp::Sge => IntCC::SignedGreaterThanOrEqual,
                            Cmp::Ult => IntCC::UnsignedLessThan, Cmp::Ule => IntCC::UnsignedLessThanOrEqual, Cmp::Ugt => IntCC::UnsignedGreaterThan, Cmp::Uge => IntCC::UnsignedGreaterThanOrEqual,
                        };
                        self.b.ins().icmp(k, a, b)
                    };
                    self.held[*r as usize] = Held::Flag(v);
                    return Ok(());
                }
                // The place of a byte in a list
                if let (Bin::Mul, Class::L, Val::Num(1)) = (op, c, y) { let v = self.val(x, t); self.set(*r, v); return Ok(()); }
                let (a, b) = (self.val(x, t), self.val(y, if matches!(op, Bin::Shl | Bin::Shr | Bin::Sar) { types::I32 } else { t }));
                let i = self.b.ins();
                let v = match (op, t.is_float()) {
                    (Bin::Add, true) => i.fadd(a, b), (Bin::Sub, true) => i.fsub(a, b), (Bin::Mul, true) => i.fmul(a, b), (Bin::Div, true) => i.fdiv(a, b),
                    (Bin::Add, _) => i.iadd(a, b), (Bin::Sub, _) => i.isub(a, b), (Bin::Mul, _) => i.imul(a, b), (Bin::Div, _) => i.sdiv(a, b), (Bin::Rem, _) => i.srem(a, b),
                    (Bin::Udiv, _) => i.udiv(a, b), (Bin::Urem, _) => i.urem(a, b), (Bin::And, _) => i.band(a, b), (Bin::Or, _) => i.bor(a, b), (Bin::Xor, _) => i.bxor(a, b),
                    (Bin::Shl, _) => i.ishl(a, b), (Bin::Shr, _) => i.ushr(a, b), (Bin::Sar, _) => i.sshr(a, b), (Bin::Cmp(..) | Bin::Over(..), _) => unreachable!(),
                };
                self.set(*r, v);
            }
            Ins::Un(r, c, op, x) => {
                let t = class(*c);
                let from = match op { Un::Copy | Un::Neg | Un::Sqrt | Un::Floor | Un::Ceil | Un::Trunc | Un::Abs | Un::Ctz | Un::Clz | Un::Popcnt => t, Un::Exts | Un::Stosi | Un::Stoui => types::F32, Un::Truncd | Un::Dtosi | Un::Dtoui => types::F64, Un::Sltof | Un::Ultof => types::I64, _ => types::I32 };
                // A comparison is 0 or 1 in every size.
                if let (Un::Extuw | Un::Extub, Val::Reg(a)) = (op, x) { if let Held::Flag(v) = self.held[*a as usize] { self.held[*r as usize] = Held::Flag(v); return Ok(()); } }
                let x = self.val(x, from);
                let small = |g: &mut Self, s: Type, signed: bool| { let v = g.b.ins().ireduce(s, x); if signed { g.b.ins().sextend(t, v) } else { g.b.ins().uextend(t, v) } };
                let v = match op {
                    Un::Sqrt => self.b.ins().sqrt(x), Un::Floor => self.b.ins().floor(x), Un::Ceil => self.b.ins().ceil(x), Un::Trunc => self.b.ins().trunc(x), Un::Abs => self.b.ins().fabs(x),
                    Un::Copy => x, Un::Ctz => self.b.ins().ctz(x), Un::Clz => self.b.ins().clz(x), Un::Popcnt => self.b.ins().popcnt(x), Un::Neg => if t.is_float() { self.b.ins().fneg(x) } else { self.b.ins().ineg(x) },
                    Un::Extsb => small(self, types::I8, true), Un::Extub => small(self, types::I8, false), Un::Extsh => small(self, types::I16, true), Un::Extuh => small(self, types::I16, false),
                    Un::Extsw => self.b.ins().sextend(t, x), Un::Extuw => self.b.ins().uextend(t, x), Un::Exts => self.b.ins().fpromote(t, x), Un::Truncd => self.b.ins().fdemote(t, x),
                    Un::Sltof => self.b.ins().fcvt_from_sint(t, x), Un::Ultof => self.b.ins().fcvt_from_uint(t, x),
                    Un::Stosi | Un::Dtosi => self.b.ins().fcvt_to_sint_sat(t, x), Un::Stoui | Un::Dtoui => self.b.ins().fcvt_to_uint_sat(t, x),
                };
                self.set(*r, v);
            }
            Ins::Vec(r, _, op, k, x, y) => {
                let t = lanes(*k);
                let bytes = MemFlags::new().with_endianness(ir::Endianness::Little);
                let v = if *op == Vop::Splat {
                    let x = self.val(x, match k { Lane::B | Lane::H | Lane::W => types::I32, _ => t.lane_type() });
                    let x = if matches!(k, Lane::B | Lane::H) { self.b.ins().ireduce(t.lane_type(), x) } else { x };
                    self.b.ins().splat(t, x)
                } else if matches!(op, Vop::Shr | Vop::Sar) {
                    let a = self.val(x, types::I8X16);
                    let a = if t == types::I8X16 { a } else { self.b.ins().bitcast(t, bytes, a) };
                    let n = self.val(y.as_ref().unwrap(), types::I32);
                    if *op == Vop::Shr { self.b.ins().ushr(a, n) } else { self.b.ins().sshr(a, n) }
                } else if *op == Vop::At {
                    let (a, i) = (self.val(x, t), self.val(y.as_ref().unwrap(), t));
                    self.table(a, i)
                } else {
                    let vec = |g: &mut Self, v: &Val<'a>| { let v = g.val(v, types::I8X16); if t == types::I8X16 { v } else { g.b.ins().bitcast(t, bytes, v) } };
                    let a = vec(self, x);
                    let b = y.as_ref().map_or(a, |y| vec(self, y));
                    // x86-64 cannot multiply lanes of 8 bits. The low half of a product of 16 bits is right for the even lanes, and
                    // for the odd ones after a shift.
                    if *op == Vop::Mul && t == types::I8X16 && cfg!(target_arch = "x86_64") {
                        let (a, b) = (self.b.ins().bitcast(types::I16X8, bytes, a), self.b.ins().bitcast(types::I16X8, bytes, b));
                        let even = self.b.ins().imul(a, b);
                        let even = self.b.ins().ishl_imm(even, 8);
                        let even = self.b.ins().ushr_imm(even, 8);
                        let (a, b) = (self.b.ins().ushr_imm(a, 8), self.b.ins().ushr_imm(b, 8));
                        let odd = self.b.ins().imul(a, b);
                        let odd = self.b.ins().ishl_imm(odd, 8);
                        let v = self.b.ins().bor(even, odd);
                        let v = self.b.ins().bitcast(types::I8X16, bytes, v);
                        self.set(*r, v);
                        return Ok(());
                    }
                    let (i, float) = (self.b.ins(), t.lane_type().is_float());
                    match op {
                        Vop::Add => if float { i.fadd(a, b) } else { i.iadd(a, b) }, Vop::Sub => if float { i.fsub(a, b) } else { i.isub(a, b) }, Vop::Mul => if float { i.fmul(a, b) } else { i.imul(a, b) }, Vop::Div => i.fdiv(a, b),
                        Vop::And => i.band(a, b), Vop::Or => i.bor(a, b), Vop::Xor => i.bxor(a, b), Vop::Not => i.bnot(a),
                        Vop::Sqrt => i.sqrt(a), Vop::Floor => i.floor(a), Vop::Ceil => i.ceil(a), Vop::Trunc => i.trunc(a), Vop::Abs => i.fabs(a),
                        Vop::Eq => if float { i.fcmp(FloatCC::Equal, a, b) } else { i.icmp(IntCC::Equal, a, b) }, Vop::Lt => if float { i.fcmp(FloatCC::LessThan, a, b) } else { i.icmp(IntCC::SignedLessThan, a, b) },
                        Vop::Ult => i.icmp(IntCC::UnsignedLessThan, a, b), Vop::Le => i.fcmp(FloatCC::LessThanOrEqual, a, b),
                        Vop::Bits => { let v = i.vhigh_bits(types::I32, a); self.set(*r, v); return Ok(()); }
                        Vop::Sum => {
                            // Pairs of lanes next to each other become one of twice the size, until two are left.
                            let (mut v, mut t) = (a, t);
                            for wide in [types::I16X8, types::I32X4, types::I64X2] {
                                if wide.lane_bits() <= t.lane_bits() { continue; }
                                let (low, high) = (self.b.ins().uwiden_low(v), self.b.ins().uwiden_high(v));
                                (v, t) = (self.b.ins().iadd(low, high), wide);
                            }
                            let (x, y) = (self.b.ins().extractlane(v, 0), self.b.ins().extractlane(v, 1));
                            let v = self.b.ins().iadd(x, y);
                            self.set(*r, v);
                            return Ok(());
                        }
                        Vop::Any => { let v = i.vany_true(a); self.held[*r as usize] = Held::Flag(v); return Ok(()); }
                        Vop::Splat | Vop::At | Vop::Shr | Vop::Sar => unreachable!(),
                    }
                };
                let v = if self.b.func.dfg.value_type(v) == types::I8X16 { v } else { self.b.ins().bitcast(types::I8X16, bytes, v) };
                self.set(*r, v);
            }
            Ins::Load(r, c, m, a) => {
                let (t, w) = (class(*c), width(*m));
                let v = match self.part(a, 0, w) { Some(x) => self.b.use_var(x), None => { let (a, o) = self.addr(a); self.b.ins().load(w, flags, a, o) } };
                let v = match m { _ if w == t => v, Mem::B(true) | Mem::H(true) | Mem::W(true) => self.b.ins().sextend(t, v), _ => self.b.ins().uextend(t, v) };
                self.set(*r, v);
            }
            Ins::Store(m, v, a) => {
                let w = width(*m);
                let v = if matches!(m, Mem::B(_) | Mem::H(_)) { let v = self.val(v, types::I32); self.b.ins().ireduce(w, v) } else { self.val(v, w) };
                match self.part(a, 0, w) { Some(x) => self.b.def_var(x, v), None => { let (a, o) = self.addr(a); self.b.ins().store(flags, v, a, o); } }
            }
            // By words, as they were stored. Reading two of them at once makes the processor wait until both have left for the cache.
            Ins::Blit(from, to, n) if by_words(*n) => for at in (0..*n as i32).step_by(8) {
                let v = match self.part(from, at, types::I64) { Some(x) => self.b.use_var(x), None => { let (a, o) = self.addr(from); self.b.ins().load(types::I64, flags, a, o + at) } };
                match self.part(to, at, types::I64) { Some(x) => self.b.def_var(x, v), None => { let (b, o) = self.addr(to); self.b.ins().store(flags, v, b, o + at); } }
            },
            Ins::Blit(from, to, n) => {
                let ((a, x), (b, y)) = (self.addr(from), self.addr(to));
                let mut at = 0;
                while at < *n as i32 {
                    let left = *n as i32 - at;
                    let t = if left >= 16 { types::I8X16 } else if left >= 8 { types::I64 } else if left >= 4 { types::I32 } else if left >= 2 { types::I16 } else { types::I8 };
                    let v = self.b.ins().load(t, flags, a, x + at);
                    self.b.ins().store(flags, v, b, y + at);
                    at += t.bytes() as i32;
                }
            }
            Ins::Call(r, to, args) => {
                let i = match to {
                    Val::Sym(n) => {
                        let f = self.fun(n);
                        let xs: Vec<Value> = args.iter().map(|(c, v)| self.val(v, class(*c))).collect();
                        self.b.ins().call(f, &xs)
                    }
                    _ => {
                        let s = signature(args.iter().map(|a| a.0), r.map(|r| r.1), self.conv);
                        let s = self.b.import_signature(s);
                        let to = self.val(to, types::I64);
                        let xs: Vec<Value> = args.iter().map(|(c, v)| self.val(v, class(*c))).collect();
                        self.b.ins().call_indirect(s, to, &xs)
                    }
                };
                if let Some((r, _)) = r { let v = self.b.inst_results(i)[0]; self.set(*r, v); }
            }
        }
        Ok(())
    }
}
