//! Runs tests/syntax against the compiler's own reader and parser.
use std::{fs, io::Write, path::Path, process::{Command, Stdio}};

fn tokens(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut it) = (vec![], String::new(), s.chars().peekable());
    while let Some(c) = it.next() {
        match c {
            '(' | ')' => { if !cur.is_empty() { out.push(std::mem::take(&mut cur)); } out.push(c.to_string()); }
            c if c.is_whitespace() => if !cur.is_empty() { out.push(std::mem::take(&mut cur)); },
            '"' | '\'' => {
                cur.push(c);
                while let Some(d) = it.next() {
                    cur.push(d);
                    if d == '\\' { cur.push(it.next().unwrap()); } else if d == c { break; }
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

/// `WATER_BIN` names another compiler to test.
fn outcome(layer: &str, src: &str) -> String {
    let Ok(bin) = std::env::var("WATER_BIN") else { return water::parser::outcome(layer, src) };
    let mut c = Command::new(bin).args(["syntax-outcomes", layer]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(src.as_bytes()).unwrap();
    String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap().trim_end_matches('\n').into()
}

fn run(layer: &str) {
    let mut bad = 0;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/syntax").join(layer);
    for f in fs::read_dir(dir).unwrap() {
        let f = f.unwrap().path();
        let text = format!("\n{}", fs::read_to_string(&f).unwrap());
        for case in text.split("\n=== ").skip(1) {
            let (name, rest) = case.split_once('\n').unwrap();
            let rest = format!("\n{rest}");
            let (src, want) = rest.split_once("\n--- ").unwrap();
            let src = src.strip_prefix('\n').unwrap_or("").replace('␉', "\t").replace('␍', "\r").replace('␀', "\0").replace('␄', "\u{feff}");
            let got = outcome(layer, &src);
            if tokens(&got) != tokens(want) { bad += 1; println!("{}: {name}\n  want {want}\n  got  {got}", f.display()); }
        }
    }
    assert_eq!(bad, 0, "{bad} cases failed");
}

#[test] fn reader() { run("reader"); }
#[test] fn grammar() { run("grammar"); }
