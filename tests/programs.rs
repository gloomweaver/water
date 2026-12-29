//! Compiles and runs whole programs, and checks the rules that reject bad ones.
use std::{fs, path::{Path, PathBuf}, process::Command};

fn root() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests") }
fn water(args: &[&str]) -> (String, String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_water")).args(args).output().unwrap();
    (String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap(), o.status.code().unwrap_or(-1))
}

#[test]
fn run() {
    for f in fs::read_dir(root().join("run")).unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_none_or(|e| e != "water") { continue; }
        let test = f.file_stem().unwrap() == "proptest";
        let (out, e, code) = water(&[if test { "test" } else { "run" }, f.to_str().unwrap()]);
        let out = out.replace(root().parent().unwrap().to_str().unwrap(), "");
        assert_eq!(out, fs::read_to_string(f.with_extension("out")).unwrap(), "{}\n{e}", f.display());
        assert_eq!(code, test as i32, "{}\n{e}", f.display());
    }
}

#[test]
fn check() {
    let mut bad = 0;
    let dir = std::env::temp_dir().join(format!("water-check-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for f in fs::read_dir(root().join("check")).unwrap() {
        let text = format!("\n{}", fs::read_to_string(f.unwrap().path()).unwrap());
        for case in text.split("\n=== ").skip(1) {
            let (name, rest) = case.split_once('\n').unwrap();
            let (src, want) = rest.split_once("\n--- ").unwrap();
            let p = dir.join("t.water");
            fs::write(&p, src).unwrap();
            let (_, e, code) = water(&["check", p.to_str().unwrap()]);
            let got = match e.lines().next().and_then(|l| l.split_once(".water:")) {
                Some((_, r)) => { let (pos, m) = r.split_once(": error[").unwrap(); format!("error {} {pos}", &m[..4]) }
                None if code == 0 => "ok".into(),
                None => format!("crash {e}"),
            };
            if got != want.trim() { bad += 1; println!("{name}\n  want {}\n  got  {got}\n{e}", want.trim()); }
        }
    }
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(bad, 0, "{bad} cases failed");
}
