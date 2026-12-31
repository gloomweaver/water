//! Turns Water IR into machine code in memory, for `eval`. Memory is writable first and executable afterwards, never both: the
//! memory provider of cranelift-jit changes it once, and does not fill up what is executable already.
use cranelift_codegen::settings::{self, Configurable};
use cranelift_jit::{ArenaMemoryProvider, JITBuilder, JITModule};
use cranelift_module::Module;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::sync::{Arc, Mutex};
use water_cranelift::{data, declare, functions, text, water, Name, R};

/// A function of the runtime that the code may call. A name of 0 ends the list.
#[repr(C)]
pub struct Symbol { name: *const c_char, at: *const c_void }

/// The address space for one piece of code. Only what it uses takes memory.
const ROOM: usize = 64 << 20;

/// Where a function of C is that the code calls, if it may
pub type Find = Box<dyn Fn(&str) -> Option<*const u8> + Send>;

/// `fuel` is for `functions`, and `room` as `ROOM`. `tell` gets the name and the address of every function that C may call.
pub fn compile(s: &str, entry: &str, find: Find, fuel: Option<i64>, room: usize, tell: impl Fn(&str, *const u8)) -> R<(JITModule, *const u8)> {
    let m = water::parse(s)?;
    let mut flags = settings::builder();
    for (k, v) in [("opt_level", "none"), ("is_pic", "false"), ("unwind_info", "false"), ("enable_probestack", "true"), ("probestack_strategy", "inline"), ("enable_verifier", "false")] { flags.set(k, v).map_err(text)?; }
    let isa = cranelift_native::builder()?.finish(settings::Flags::new(flags)).map_err(text)?;
    let mut b = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
    b.memory_provider(Box::new(ArenaMemoryProvider::new_with_size(room).map_err(text)?));
    let found = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let seen = found.clone();
    b.symbol_lookup_fn(Box::new(move |n| seen.lock().unwrap().get(n).map(|at| *at as *const u8)));
    let mut j = JITModule::new(b);
    let done = (|| {
        let names = declare(&m, &mut j, false)?;
        // The crate would look for them in the whole program, and end it if there is none.
        for (n, x) in &names { if matches!(x, Name::Fun(_, _, false)) { let Some(at) = find(n) else { return Err(format!("${n} is not for code in memory")) }; found.lock().unwrap().insert(n.to_string(), at as usize); } }
        for d in &m.data { data(d, &names, &mut j)?; }
        for c in functions(fuel, &m, &names, &*isa)? { j.define_function_bytes(c.id, c.align, &c.code, &c.relocs).map_err(text)?; }
        j.finalize_definitions().map_err(text)?;
        for f in m.funs.iter().filter(|f| f.export) { if let Name::Fun(id, ..) = &names[f.name] { tell(f.name, j.get_finalized_function(*id)); } }
        let Some(Name::Fun(id, _, true)) = names.get(entry) else { return Err(format!("no ${entry}")) };
        Ok(j.get_finalized_function(*id))
    })();
    // Safety: nothing can call the code yet.
    match done { Ok(at) => Ok((j, at)), Err(e) => { unsafe { j.free_memory() }; Err(e) } }
}

/// Compiles `ir` and gives the address of `entry`, or 0 with a message in `why`. `held` is for `water_jit_free`.
///
/// # Safety
/// The pointers must be valid: `ir` for `n` bytes, `why` for `room`, and `known` up to its end.
/// The code writes to `fuel`.
#[no_mangle]
pub unsafe extern "C" fn water_jit(ir: *const u8, n: usize, entry: *const c_char, known: *const Symbol, fuel: *const i64, held: *mut *mut c_void, why: *mut u8, room: usize) -> *const u8 {
    let mut names = HashMap::new();
    let mut k = known;
    while !(*k).name.is_null() { names.insert(CStr::from_ptr((*k).name).to_str().unwrap_or(""), (*k).at as usize); k = k.add(1); }
    let made = std::str::from_utf8(std::slice::from_raw_parts(ir, n)).map_err(text).and_then(|s| compile(s, CStr::from_ptr(entry).to_str().unwrap_or(""), Box::new(move |n| names.get(n).map(|at| *at as *const u8)), Some(fuel as i64), ROOM, |_, _| ()));
    match made {
        Ok((j, at)) => { *held = Box::into_raw(Box::new(j)).cast(); at }
        Err(e) => {
            let e = &e.as_bytes()[..e.len().min(room - 1)];
            std::ptr::copy_nonoverlapping(e.as_ptr(), why, e.len());
            *why.add(e.len()) = 0;
            std::ptr::null()
        }
    }
}

/// Gives the memory of the code back.
///
/// # Safety
/// Nothing may run the code any more, and `held` must come from `water_jit` and not be freed yet.
#[no_mangle]
pub unsafe extern "C" fn water_jit_free(held: *mut c_void) { Box::from_raw(held.cast::<JITModule>()).free_memory(); }
