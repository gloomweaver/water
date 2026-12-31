//! `water-cranelift` while the compiler is built. The one that comes with Water also runs code, see `../run`.
fn main() { std::process::exit(water_cranelift::main(std::env::args().skip(1).collect())); }
