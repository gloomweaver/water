use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::time::Duration;
use water::driver::{build, compile, Mode, LIMIT};

const USAGE: &str = "usage: water <command> [options] file.water

  build file.water [-o out]   compile to a native program
  run file.water [args...]    compile and run
  check file.water            report errors without building
  test file.water             run the file's tests
  ir file.water               print the QBE IR

  --release, with build or check, rejects `dbg`.
  Before the file name:
  -lNAME, -LDIR and -IDIR are for C libraries that the program uses.
  --macro-timeout=SECONDS changes how long one macro call or one piece of `comptime` code may run (10).";

fn fail(m: impl std::fmt::Display) -> ! { eprintln!("{m}"); exit(1) }

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let release = a.first().is_some_and(|c| c == "build" || c == "check") && a.iter().position(|x| x == "--release").map(|i| a.remove(i)).is_some();
    // Options for the C compiler go before the file name, so that `run` can pass on everything after it.
    let mut flags = vec![];
    let mut limit = LIMIT;
    while a.len() > 1 {
        if let Some(n) = a[1].strip_prefix("--macro-timeout=") {
            limit = match n.parse::<u32>() { Ok(n) if n > 0 => Duration::from_secs(n.into()), _ => fail("--macro-timeout needs a whole number of seconds, such as --macro-timeout=30") };
            a.remove(1);
        } else if ["-l", "-L", "-I"].iter().any(|f| a[1].starts_with(f)) { flags.push(a.remove(1)); } else { break; }
    }
    let (cmd, file) = (a.first().map_or("", |s| s), a.get(1));
    if cmd == "syntax-outcomes" { return outcomes(&a[1]); }
    let Some(file) = file.filter(|_| ["build", "run", "check", "test", "ir"].contains(&cmd)) else { fail(USAGE) };
    let ir = compile(Path::new(file), match cmd { "test" => Mode::Tests, "check" => Mode::Check, _ => Mode::Main }, release, &flags, limit).unwrap_or_else(|e| fail(e));
    match cmd {
        "check" => {}
        "ir" => print!("{ir}"),
        "build" => {
            let out = match (a.get(2).map(|s| s.as_str()), a.get(3)) { (None, _) => Path::new(file).with_extension(""), (Some("-o"), Some(o)) => PathBuf::from(o), _ => fail(USAGE) };
            if out == Path::new(file) { fail("the output would overwrite the source; use -o"); }
            build(&ir, &out, &flags).unwrap_or_else(|e| fail(e));
        }
        _ => {
            let exe = std::env::temp_dir().join(format!("water-run-{}", std::process::id()));
            build(&ir, &exe, &flags).unwrap_or_else(|e| fail(e));
            let st = Command::new(&exe).args(a.iter().skip(2)).status();
            let _ = std::fs::remove_file(&exe);
            match st { Ok(s) => exit(s.code().unwrap_or(1)), Err(e) => fail(e) }
        }
    }
}

/// Hidden command for tests/syntax/differential.py: sources in, one outcome per line out.
fn outcomes(layer: &str) {
    let mut b = String::new();
    std::io::stdin().read_to_string(&mut b).unwrap();
    let mut o = std::io::stdout().lock();
    for s in b.split('\u{1f}') { writeln!(o, "{}", water::parser::outcome(layer, s)).unwrap(); }
}
