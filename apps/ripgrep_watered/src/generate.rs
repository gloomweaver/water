// The help, the manual page, and the completions of shells. All of them are made of `docs/flags.txt`, which has for each flag a line with its names and
// so on, a line that says what it does, and its part of the manual page. `src/generate.water`
use crate::rt::*;

pub const NAME: &str = "wgrep";
pub const VERSION: &str = "0.1";
pub const KINDS: [&str; 5] = [
    "man",
    "complete-bash",
    "complete-zsh",
    "complete-fish",
    "complete-powershell",
];
const PARTS: [&str; 7] = [
    "input",
    "search",
    "filter",
    "output",
    "output-modes",
    "logging",
    "other-behaviors",
];

macro_rules! docs {
    ($name:literal) => {
        &include_bytes!(concat!("../../wgrep/src/docs/", $name))[..]
    };
}

#[derive(Clone)]
struct Flag {
    name: Str,
    short: Str,
    negated: Str,
    value: Str, // what its value is called, if it has one
    part: Str,
    switch: bool,
    takes: Str, // the kind of the value
    choices: Str,
    brief: Str,
    text: Str,
}
impl Flag {
    fn negated_name(&self) -> Str {
        if self.negated.is_empty() {
            vec![]
        } else {
            text!("--", self.negated)
        }
    }
    // All that it is called, the long name first
    fn names(&self) -> Vec<Str> {
        let short = if self.short.is_empty() {
            vec![]
        } else {
            text!("-", self.short)
        };
        [text!("--", self.name), short, self.negated_name()]
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect()
    }
}

fn flags() -> Vec<Flag> {
    let all = docs!("flags.txt");
    let mut out = vec![];
    for block in all.cut(2, all.n() - 1).split_by(b"\n= ") {
        let a = block.find(b"\n").unwrap_or(0);
        let b = a + 1 + block.rest(a + 1).find(b"\n").unwrap_or(0);
        let f = block.cut(0, a).split_by(b"|");
        out.push(Flag {
            name: f[0].to_vec(),
            short: f[1].to_vec(),
            negated: f[2].to_vec(),
            value: f[3].to_vec(),
            part: f[4].to_vec(),
            switch: f[5] == b"switch",
            takes: f[6].to_vec(),
            choices: f[7].to_vec(),
            brief: block.cut(a + 1, b).to_vec(),
            text: block.rest(b + 1).to_vec(),
        });
    }
    out
}

// `template` with the flags of each part in their places
fn filled(template: &[u8], all: &[Flag], between: &str, show: impl Fn(&Flag) -> Str) -> Str {
    let mut out = template.replaced(b"!!VERSION!!", VERSION.as_bytes());
    for p in PARTS {
        let shown: Vec<Str> = all
            .iter()
            .filter(|f| f.part == p.as_bytes())
            .map(&show)
            .collect();
        out = out.replaced(&text!("!!", p, "!!"), &shown.join(between.as_bytes()));
    }
    out
}

pub fn made(kind: &[u8]) -> Str {
    match kind {
        b"man" => man(),
        b"complete-bash" => bash(),
        b"complete-zsh" => {
            docs!("complete.zsh").replaced(b"!ENCODINGS!", docs!("encodings.sh").trimmed())
        }
        b"complete-fish" => fish(),
        _ => powershell(),
    }
}

// ---- `-h` and `--help`

pub fn short_help() -> Str {
    let all = flags();
    let width = all.iter().fold(0, |n, f| max(n, left(f).len())) + 2;
    filled(docs!("short.txt"), &all, "\n", |f| {
        text!("  ", left(f), " ".repeat(width - left(f).len()), f.brief)
    })
}
fn left(f: &Flag) -> Str {
    let value = f
        .value
        .replaced(b"SEPARATOR", b"SEP")
        .replaced(b"REPLACEMENT", b"TEXT")
        .replaced(b"NUM+SUFFIX?", b"NUM");
    text!(
        if f.short.is_empty() {
            vec![]
        } else {
            text!("-", f.short, ", ")
        },
        "--",
        f.name,
        if value.is_empty() {
            vec![]
        } else {
            text!("=", value)
        }
    )
}

pub fn long_help() -> Str {
    let all = flags();
    filled(docs!("long.txt"), &all, "\n\n", |f| long_flag(&all, f))
}
fn with(before: &str, value: &[u8], after: &str) -> Str {
    if value.is_empty() {
        vec![]
    } else {
        text!(before, value, after)
    }
}
fn long_flag(all: &[Flag], f: &Flag) -> Str {
    let mut out = text!("    ");
    if !f.short.is_empty() {
        add!(out, "-", f.short, with(" ", &f.value, ""), ", ");
    }
    add!(out, "--", f.name, with("=", &f.value, ""), "\n");
    let mut text = plain(&linked(&f.text, all, false));
    if !f.negated.is_empty() && f.switch {
        add!(
            text,
            "\n\nThis flag can be disabled with --",
            f.negated,
            "."
        );
    }
    text!(
        out,
        text.split_by(b"\n\n")
            .into_iter()
            .map(paragraph)
            .collect::<Vec<_>>()
            .join(&b"\n\n"[..])
    )
}
fn paragraph(p: &[u8]) -> Str {
    let lines = p.lines();
    if lines.iter().all(|l| l.starts_with(b"    ")) {
        return lines
            .iter()
            .map(|l| text!(" ".repeat(8), l))
            .collect::<Vec<_>>()
            .join(&b"\n"[..]);
    }
    let mut out = vec![];
    let mut line = vec![];
    for w in lines.join(&b" "[..]).split_by(b" ") {
        if !line.is_empty() && width(&line) + 1 + width(w) > 71 {
            add!(out, " ".repeat(8), line, "\n");
            line = w.to_vec();
        } else {
            let sep = if line.is_empty() { "" } else { " " };
            add!(line, sep, w);
        }
    }
    text!(out, " ".repeat(8), line)
}

// How many characters it has
fn width(s: &[u8]) -> Int {
    let mut n = 0;
    for b in s {
        n += (b & 0xc0 != 0x80) as Int;
    }
    n
}

// Without the marks of a manual page
fn plain(text: &[u8]) -> Str {
    let mut out: Vec<Str> = vec![];
    for line in text.split_by(b"\n") {
        if line.starts_with(b".IP ") {
            out.push(
                line.split_by(b" ")[1]
                    .replaced(b"\\(bu", "•".as_bytes())
                    .replaced(b"\\fB", b"")
                    .replaced(b"\\fP", b":"),
            );
        } else if line.starts_with(b".IB ") || line.starts_with(b".BI ") {
            out.push(line.rest(4).replaced(b" ", b""));
        } else if line.starts_with(b".sp") || line.starts_with(b".PP") || line.starts_with(b".TP") {
            if !out.last().is_some_and(|l| l.is_empty()) {
                out.push(vec![]);
            }
        } else if line.starts_with(b"\\fB") && line.ends_with(b"\\fP") {
            out.push(text!(
                line.replaced(b"\\fB", b"").replaced(b"\\fP", b""),
                ":"
            ));
        } else if !line.starts_with(b".") {
            out.push(line.to_vec());
        }
    }
    out.join(&b"\n"[..])
        .replaced(b"\\fB", b"")
        .replaced(b"\\fI", b"")
        .replaced(b"\\fP", b"")
        .replaced(b"\\-", b"-")
        .replaced(b"\\\\", b"\\")
}

// `\flag{name}` and `\flag-negate{name}` as the names of that flag
fn linked(text: &[u8], all: &[Flag], roff: bool) -> Str {
    let mut out = vec![];
    let parts = text.split_by(b"\\flag");
    for i in 0..parts.len() {
        let p = parts[i];
        if i == 0 {
            add!(out, p);
            continue;
        }
        let from = p.find(b"{").unwrap_or(0);
        let to = p.find(b"}").unwrap_or(0);
        let name = p.cut(from + 1, to);
        for f in all {
            if f.name == name {
                let shown = if from > 0 {
                    f.negated_name()
                } else {
                    text!(with("-", &f.short, "/"), "--", name)
                };
                // Only the names of other flags have their dashes marked everywhere.
                add!(
                    out,
                    if !roff {
                        shown
                    } else if from > 0 {
                        text!("\\fB\\-\\-", f.negated, "\\fP")
                    } else {
                        text!("\\fB", dashes(&shown), "\\fP")
                    }
                );
            }
        }
        add!(out, p.rest(to + 1));
    }
    out
}
fn dashes(s: &[u8]) -> Str {
    s.replaced(b"-", b"\\-")
}

// ---- the manual page

fn man() -> Str {
    let all = flags();
    filled(docs!("man.txt"), &all, ".sp\n", |f| man_flag(&all, f))
}
fn man_flag(all: &[Flag], f: &Flag) -> Str {
    let mut out = vec![];
    if !f.short.is_empty() {
        add!(
            out,
            "\\fB\\-",
            f.short,
            "\\fP",
            with(" \\fI", &f.value, "\\fP"),
            ", "
        );
    }
    add!(
        out,
        "\\fB\\-\\-",
        dashes(&f.name),
        "\\fP",
        with("=\\fI", &f.value, "\\fP"),
        "\n.RS 4\n"
    );
    add!(out, linked(&f.text, all, true), "\n");
    if !f.negated.is_empty() && f.switch {
        add!(
            out,
            ".sp\nThis flag can be disabled with \\fB\\-\\-",
            f.negated,
            "\\fP.\n"
        );
    }
    text!(out, ".RE\n")
}

// ---- completions

fn bash() -> Str {
    let mut names = vec![];
    let mut cases = vec![];
    for f in flags() {
        // Here the short name is in the middle, as it is in the cases.
        for n in f.names() {
            add!(names, n, " ");
            let words = if f.choices.is_empty() {
                text!("-f")
            } else {
                text!("-W \"", f.choices, "\" --")
            };
            add!(
                cases,
                "\n        ",
                n,
                ")\n          COMPREPLY=($(compgen ",
                words,
                " \"${cur}\"))\n          return 0\n          ;;"
            );
        }
    }
    docs!("complete.bash")
        .replaced(b"!OPTS!", &text!(names, "<PATTERN> <PATH>..."))
        .replaced(b"!CASES!", &cases)
}

fn fish() -> Str {
    let mut out = text!(docs!("prelude.fish"), "\n");
    for f in flags() {
        let brief = f.brief.replaced(b"'", b"\\'");
        let short = with("-s ", &f.short, "");
        add!(
            out,
            "complete -c ",
            NAME,
            " ",
            short,
            " -l ",
            f.name,
            " -d '",
            brief,
            "'"
        );
        let takes = match &f.takes[..] {
            b"filename" => text!(" -r -F"),
            b"executable" => text!(" -r -f -a '(__fish_complete_command)'"),
            b"filetype" => text!(
                " -r -f -a '(",
                NAME,
                " --type-list | string replace : \\t)'"
            ),
            b"encoding" => text!(" -r -f -a '", docs!("encodings.sh"), "'"),
            _ => {
                if !f.choices.is_empty() {
                    text!(" -r -f -a '", f.choices, "'")
                } else if f.switch {
                    vec![]
                } else {
                    text!(" -r -f")
                }
            }
        };
        add!(out, takes);
        add!(out, "\n");
        if !f.negated.is_empty() {
            add!(
                out,
                "complete -c ",
                NAME,
                " -l ",
                f.negated,
                " -n '__",
                NAME,
                "_contains_opt ",
                f.name,
                " ",
                f.short,
                "' -d '",
                brief,
                "'\n"
            );
        }
    }
    out
}

fn powershell() -> Str {
    let mut lines: Vec<Str> = vec![];
    for f in flags() {
        for n in f.names() {
            let name = if n.starts_with(b"--") {
                n.rest(2)
            } else {
                n.rest(1)
            };
            lines.push(text!(
                "      [CompletionResult]::new('",
                n,
                "', '",
                name,
                "', [CompletionResultType]::ParameterName, '",
                f.brief.replaced(b"'", b"''"),
                "')"
            ));
        }
    }
    docs!("complete.ps1").replaced(b"!FLAGS!", &lines.join(&b"\n"[..]))
}
