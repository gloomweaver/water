//! Runs Water IR in this process, for `water i`. The runtime is linked with it, and `dlsym` finds what the code calls there.
use std::ffi::{c_char, c_int, c_void, CString};

extern "C" { fn dlsym(from: *mut c_void, name: *const c_char) -> *const u8; }
#[cfg(target_os = "macos")]
const EVERYWHERE: *mut c_void = -2isize as *mut c_void;
#[cfg(not(target_os = "macos"))]
const EVERYWHERE: *mut c_void = std::ptr::null_mut();

fn find(name: &str) -> Option<*const u8> {
    let name = CString::new(name).ok()?;
    // Safety: the name ends with a zero, and a name that is not there gives 0.
    let at = unsafe { dlsym(EVERYWHERE, name.as_ptr()) };
    (!at.is_null()).then_some(at)
}
extern "C" fn missing() { eprintln!("this program calls a function of C that is not there"); std::process::abort() }

/// Lines of C that go with the code call its functions through these.
fn tell(name: &str, at: *const u8) {
    // Safety: the compiler made a place for an address under this name, and nothing else is called like this.
    if let Some(place) = find(&format!("water_at_{name}")) { unsafe { *(place as *mut *const u8) = at; } }
}

/// Compiles `ir` and gives the address of `water_main`, or 0 with a message on stderr. The code stays until the process ends. With `lazy`,
/// functions of C may be missing as long as nothing calls them.
///
/// # Safety
/// `ir` must be valid for `n` bytes.
#[no_mangle]
pub unsafe extern "C" fn water_load(ir: *const u8, n: usize, lazy: c_int) -> *const u8 {
    let s = std::str::from_utf8(std::slice::from_raw_parts(ir, n)).map_err(|e| e.to_string());
    let find = move |name: &str| find(name).or((lazy != 0).then_some(missing as *const u8));
    // Machine code takes less than its text. What stays unused takes no memory.
    match s.and_then(|s| water_jit::compile(s, "water_main", Box::new(find), None, (8 * n).max(1 << 20).next_multiple_of(1 << 16), tell)) {
        Ok((j, at)) => { std::mem::forget(j); at }
        Err(e) => {
            match e.strip_prefix('$').and_then(|e| e.strip_suffix(" is not for code in memory")) {
                Some(name) => eprintln!("no library has the C function `{name}`. Name the one with it: `-lNAME`, or `c_libs:` in project.water"),
                None => eprintln!("{e}"),
            }
            std::ptr::null()
        }
    }
}

/// What the program `water-cranelift` does: `[--inner] IN.ir OUT.o`.
///
/// # Safety
/// `args` must have `n` texts that end with a zero.
#[no_mangle]
pub unsafe extern "C" fn water_object(n: c_int, args: *const *const c_char) -> c_int {
    let args = (0..n as usize).map(|i| std::ffi::CStr::from_ptr(*args.add(i)).to_string_lossy().into_owned()).collect();
    water_cranelift::main(args)
}
