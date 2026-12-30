//! water-cranelift [--inner] IN.ir OUT.o
use water_cranelift::{object, text};

fn main() {
    let mut a: Vec<String> = std::env::args().collect();
    let inner = a.get(1).is_some_and(|x| x == "--inner");
    if inner { a.remove(1); }
    let [_, from, to] = &a[..] else { eprintln!("usage: water-cranelift IN.ir OUT.o"); std::process::exit(2) };
    if let Err(e) = std::fs::read_to_string(from).map_err(text).and_then(|s| object(&s, inner)).and_then(|o| std::fs::write(to, o).map_err(text)) { eprintln!("{e}"); std::process::exit(1); }
}
