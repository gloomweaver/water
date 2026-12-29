use std::io::{Read, Write};
fn main() {
    // Hidden command for the differential test: NUL-separated sources in, one outcome per line out.
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(|s| s.as_str()) == Some("syntax-outcomes") {
        let mut b = String::new();
        std::io::stdin().read_to_string(&mut b).unwrap();
        let mut o = std::io::stdout().lock();
        for s in b.split('\u{1f}') { writeln!(o, "{}", water::parser::outcome(&a[2], s)).unwrap(); }
    }
}
