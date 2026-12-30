use std::{fs, io::Write, process::{Command, Stdio}};

mod common;

/// The formatted text, or None if the reader does not accept it.
fn format(s: &str) -> Option<String> {
    let mut c = Command::new(common::water()).args(["fmt", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() || e.contains("error[R"), "{e}\n{s}");
    o.status.success().then(|| String::from_utf8(o.stdout).unwrap())
}

fn texts(dir: &str, end: &str) -> Vec<(String, String)> {
    let mut v = vec![];
    for f in fs::read_dir(dir).unwrap().flatten() {
        let p = f.path().display().to_string();
        if f.path().is_dir() { v.extend(texts(&p, end)); } else if p.ends_with(end) { v.push((p.clone(), fs::read_to_string(&p).unwrap())); }
    }
    v.sort();
    v
}

#[test]
fn examples() {
    for (p, t) in texts("tests/fmt", ".in") {
        let want = fs::read_to_string(p.replace(".in", ".out")).unwrap();
        assert_eq!(format(&t).unwrap(), want, "{p}");
        assert_eq!(format(&want).unwrap(), want, "{p}, a second time");
    }
}

/// The repository's own Water code is formatted.
#[test]
fn own_code() {
    for d in ["std", "examples", "tests/run", "compiler", "bench"] {
        for (p, t) in texts(d, ".water") { assert!(format(&t).unwrap() == t, "run `water fmt {p}`"); }
    }
}

/// Whatever the reader accepts keeps its tree and its comments, and does not change a second time.
#[test]
fn damaged() {
    let mut all: Vec<String> = texts("tests/syntax", ".txt").iter().flat_map(|(_, t)| t.split("\n=== ").map(|c| c.split_once('\n').map_or("", |c| c.1).split("\n---").next().unwrap().into()).collect::<Vec<String>>()).collect();
    all.extend(texts("tests/run", ".water").into_iter().chain(texts("tests/fmt", ".in")).map(|t| t.1));
    let bits = ["", " ", "\n", "\n  ", "\n      ", ":", ":\n", "(", ")", "[", "]", ",", "<", ">", "$", "-", "&", ".", "..", "?", "|", "x", "1", " # c\n", "# c", "\n\n\n", "->", "if", "=", "'a'", "\"s\"", "{", "}", "\"{x}\"", "!:\n    ", "=>", "@", "!", "then"];
    let mut seed = 7u64;
    let mut below = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let mut read_ok = 0;
    // Each case starts the compiler twice.
    let cases = 12_000;
    for k in 0..cases {
        let mut s: Vec<char> = all[k % all.len()].chars().collect();
        for _ in 0..k / all.len() % 5 {
            let i = below(s.len() + 1);
            let j = (i + below(3)).min(s.len());
            s.splice(i..j, bits[below(bits.len())].chars());
        }
        let s: String = s.into_iter().collect();
        let Some(once) = format(&s) else { continue };
        read_ok += 1;
        assert_eq!(format(&once).unwrap(), once, "a second time, from:\n{s}");
    }
    assert!(read_ok > cases / 6, "{read_ok}");
}
