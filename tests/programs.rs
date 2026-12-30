//! Compiles and runs whole programs, and checks the rules that reject bad ones. `WATER_BIN` names another compiler to test.
use std::{fs, path::{Path, PathBuf}, process::Command};

fn root() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests") }
fn option_bin() -> Option<String> { std::env::var("WATER_BIN").ok() }
const BACKENDS: [&str; 2] = ["qbe", "cranelift"];
/// The compiler, with a backend that is known to be there.
fn compiler(backend: &str) -> Command {
    static HELPER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let helper = HELPER.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(Command::new(env!("CARGO")).args(["build", "--quiet", "--release", "-p", "water-cranelift"]).current_dir(root).status().unwrap().success());
        root.join("target/release/water-cranelift")
    });
    let mut c = Command::new(option_bin().unwrap_or(env!("CARGO_BIN_EXE_water").into()));
    c.env("WATER_BACKEND", backend).env("WATER_CRANELIFT", helper).env("WATER_VERIFY", "1");
    c
}
fn water(args: &[&str]) -> (String, String, i32) { water_with("cranelift", args) }
fn water_with(backend: &str, args: &[&str]) -> (String, String, i32) {
    let o = compiler(backend).args(args).output().unwrap();
    (String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap(), o.status.code().unwrap_or(-1))
}

/// Builds the C code that some programs call, and returns the options for it.
fn clib(name: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("water-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let ok = |c: &mut Command| assert!(c.status().unwrap().success());
    ok(Command::new("cc").args(["-g", "-c", "-o"]).arg(dir.join("calls.o")).arg(root().join("run/util/calls.c")));
    ok(Command::new("ar").arg("rcs").arg(dir.join("libcalls.a")).arg(dir.join("calls.o")));
    let l = format!("-L{}", dir.display());
    (dir, l)
}

#[test]
fn run() {
    let (dir, lib) = clib("run");
    for f in fs::read_dir(root().join("run")).unwrap() {
        let f = f.unwrap().path();
        if f.extension().is_none_or(|e| e != "water") { continue; }
        let test = f.file_stem().unwrap() == "proptest";
        for b in BACKENDS {
            let (out, e, code) = water_with(b, &[if test { "test" } else { "run" }, &lib, "-lcalls", f.to_str().unwrap()]);
            let out = out.replace(root().parent().unwrap().to_str().unwrap(), "");
            assert_eq!(out, fs::read_to_string(f.with_extension("out")).unwrap(), "{} with {b}\n{e}", f.display());
            assert_eq!(code, test as i32, "{} with {b}\n{e}", f.display());
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Runs the programs with a runtime and allocator that report leaks and uses of freed memory.
#[test]
fn memory() {
    let (dir, lib) = clib("memory");
    let cc = dir.join("cc");
    fs::write(&cc, "#!/bin/sh\nexec cc -fsanitize=address -g \"$@\"\n").unwrap();
    assert!(Command::new("chmod").arg("+x").arg(&cc).status().unwrap().success());
    for f in fs::read_dir(root().join("run")).unwrap() {
        let f = f.unwrap().path();
        // The checker cannot find leaks on macOS.
        // Failing property tests stop in the middle of a function, which leaves its memory behind.
        if f.extension().is_none_or(|e| e != "water") || f.file_stem().unwrap() == "proptest" { continue; }
        let o = compiler("qbe").args(["run", &lib, "-lcalls"]).arg(&f).env("CC", &cc).env("XDG_CACHE_HOME", &dir)
            .env("ASAN_OPTIONS", if cfg!(target_os = "macos") { "detect_leaks=0" } else { "detect_leaks=1:max_free_fill_size=100000:free_fill_byte=90" }).output().unwrap();
        assert!(o.status.success(), "{}\n{}", f.display(), String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout), fs::read_to_string(f.with_extension("out")).unwrap(), "{}", f.display());
    }
    fs::remove_dir_all(dir).unwrap();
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

#[test]
fn macro_timeout() {
    let p = std::env::temp_dir().join(format!("water-slow-{}.water", std::process::id()));
    let spin = "macro spin(x):\n  while true:\n    ()\n  x\nfn main():\n  let _ = spin(1)\n";
    let value = "fn spin() -> Int:\n  while true:\n    ()\nfn main():\n  let _ = comptime(spin())\n";
    for (src, code) in [(spin, "E094"), (value, "E130")] {
        fs::write(&p, src).unwrap();
        for cmd in ["check", "run"] {
            let (_, e, status) = water(&[cmd, "--macro-timeout=1", p.to_str().unwrap()]);
            assert!(status == 1 && e.contains(code) && e.contains("within 1 second;"), "{e}");
        }
    }
    for bad in ["--macro-timeout=0", "--macro-timeout=x", "--macro-timeout="] { assert_eq!(water(&["check", bad, p.to_str().unwrap()]).2, 1); }
    fs::remove_file(p).unwrap();
}
