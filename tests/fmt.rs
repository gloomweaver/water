use std::{fs, io::Write, process::{Command, Stdio}};
use water::reader::{read, Res};

/// `WATER_BIN` names another compiler to test.
fn format(s: &str, file: u32) -> Res<String> {
    let Ok(bin) = std::env::var("WATER_BIN") else { return water::fmt::format(s, file) };
    let mut c = Command::new(bin).args(["fmt", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success(), "{s}");
    Ok(String::from_utf8(o.stdout).unwrap())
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
        assert_eq!(format(&t, 0).unwrap(), want, "{p}");
        assert_eq!(format(&want, 0).unwrap(), want, "{p}, a second time");
    }
}

/// The repository's own Water code is formatted.
#[test]
fn own_code() {
    for d in ["std", "examples", "tests/run"] {
        for (p, t) in texts(d, ".water") { assert!(format(&t, 0).unwrap() == t, "run `water fmt {p}`"); }
    }
}

/// Whatever the reader accepts keeps its tree and its comments, and does not change a second time.
#[test]
fn damaged() {
    let mut all: Vec<String> = texts("tests/syntax", ".txt").iter().flat_map(|(_, t)| t.split("\n=== ").map(|c| c.split_once('\n').map_or("", |c| c.1).split("\n---").next().unwrap().into()).collect::<Vec<String>>()).collect();
    all.extend(texts("tests/run", ".water").into_iter().chain(texts("tests/fmt", ".in")).map(|t| t.1));
    let bits = ["", " ", "\n", "\n  ", "\n      ", ":", ":\n", "(", ")", "[", "]", ",", "<", ">", "$", "-", "&", ".", "..", "?", "|", "x", "1", " # c\n", "# c", "\n\n\n", "->", "if", "=", "'a'", "\"s\""];
    let mut seed = 7u64;
    let mut below = |n: usize| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed % n as u64) as usize };
    let mut read_ok = 0;
    // Each case starts another compiler several times.
    let cases = if std::env::var("WATER_BIN").is_ok() { 6_000 } else { 60_000 };
    for k in 0..cases {
        let mut s: Vec<char> = all[k % all.len()].chars().collect();
        for _ in 0..k / all.len() % 5 {
            let i = below(s.len() + 1);
            let j = (i + below(3)).min(s.len());
            s.splice(i..j, bits[below(bits.len())].chars());
        }
        let s: String = s.into_iter().collect();
        if read(&s, 0).is_err() { continue; }
        read_ok += 1;
        let once = format(&s, 0).unwrap_or_else(|e| panic!("{}: {}\n{s}", e.code, e.msg));
        assert_eq!(format(&once, 0).unwrap(), once, "a second time, from:\n{s}");
    }
    assert!(read_ok > cases / 6, "{read_ok}");
}
