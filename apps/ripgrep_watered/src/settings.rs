// From the command line, the environment and what the program is connected to: the plan for the search. `src/settings.water`
use crate::args::{self, wrong, Args, When, Wrong};
use crate::plan::{self, Plan};
use crate::rt::*;
use crate::{programs, walk};
use std::collections::HashMap;

const NEEDS_PATTERN: &str = "wgrep requires at least one pattern to execute a search";

// The arguments, after the ones in the file that `RIPGREP_CONFIG_PATH` names
pub fn read_args() -> Result<Args, Wrong> {
    let given = env::args();
    let a = args::parse(&given)?;
    let file = env::get("RIPGREP_CONFIG_PATH").unwrap_or_default();
    if a.no_config || file.is_empty() || a.mode >= args::HELP {
        return Ok(a);
    }
    let text = match fs::read(&file) {
        Ok(text) => text,
        Err(e) => {
            if !a.no_messages {
                io::eprint(&text!(
                    "wgrep: failed to read the file specified in RIPGREP_CONFIG_PATH: ",
                    e.msg
                ));
            }
            return Ok(a);
        }
    };
    let mut all: Vec<Str> = text
        .lines()
        .iter()
        .map(|l| l.trimmed())
        .filter(|l| !l.is_empty() && !l.starts_with(b"#"))
        .map(|l| l.to_vec())
        .collect();
    all.extend(given);
    args::parse(&all)
}

pub fn settle(mut a: Args) -> Result<Plan, Wrong> {
    if a.mode == args::COUNT_MATCHES && a.invert {
        a.mode = args::COUNT;
    } else if a.mode == args::COUNT && a.only_matching {
        a.mode = args::COUNT_MATCHES;
    }
    let searches = a.mode < args::LIST_FILES;
    let mut patterns: Vec<Str> = vec![];
    let mut used_input = false;
    if searches {
        if a.patterns.is_empty() {
            if a.rest.is_empty() {
                return wrong(text!(NEEDS_PATTERN));
            }
            patterns = vec![a.rest.remove(0)];
        }
        let mut seen: HashMap<Str, bool> = HashMap::new();
        for s in &a.patterns {
            let text;
            let mut lines: Vec<&[u8]> = vec![&s.text];
            if s.file {
                if s.text == b"-" {
                    if used_input {
                        return wrong(text!(
                            "error reading -f/--file from stdin: stdin has already been consumed"
                        ));
                    }
                    used_input = true;
                    text = read_input();
                } else {
                    text = fs::read(&s.text).map_err(|e| Wrong { msg: e.msg })?;
                }
                lines = text.lines();
            }
            for l in lines {
                if !seen.contains_key(l) {
                    seen.insert(l.to_vec(), true);
                    patterns.push(l.to_vec());
                }
            }
        }
    }
    if used_input && a.rest.iter().any(|r| r == b"-") {
        return wrong(text!(
            "error: attempted to read patterns from stdin while also searching stdin"
        ));
    }
    let made = plan::pattern(&a, &patterns)?;
    let out = fs::stream(1);
    let input = fs::stream(0);
    let pre_globs = walk::chosen(&a.pre_globs, false)?;
    let mut p = Plan::new(
        a,
        made.re,
        made.multi,
        fs::real_path(b".").unwrap_or(b"/".to_vec()),
        pre_globs,
    );
    let pcre = p.re.pcre.is_some();
    if p.paths.is_empty() {
        p.bare = true;
        p.paths = vec![
            if (input.is_file || input.is_pipe) && !used_input && searches {
                b"-".to_vec()
            } else {
                b"./".to_vec()
            },
        ];
    }
    p.one = p.paths.len() == 1 && (p.paths[0] == b"-" || !is_dir(&p.paths[0]));
    p.before = if p.a.all_lines {
        0
    } else {
        p.a.before.unwrap_or(max(p.a.around, 0))
    };
    p.after = if p.a.all_lines {
        0
    } else {
        p.a.after.unwrap_or(max(p.a.around, 0))
    };
    p.heading = !p.a.vimgrep && p.a.heading.unwrap_or(out.is_terminal);
    p.column = p.a.column.unwrap_or(p.a.vimgrep);
    p.names = p.a.with_filename.unwrap_or(p.a.vimgrep || !p.one);
    p.numbers = p.a.line_number.unwrap_or(
        !p.a.quiet
            && (p.mode == args::JSON
                || p.mode == args::STANDARD
                    && (out.is_terminal && p.paths != [b"-"] || p.column || p.a.vimgrep)),
    );
    let term = env::get("TERM").unwrap_or(b"dumb".to_vec());
    p.color = p.a.color == When::Always
        || p.a.color == When::Auto
            && out.is_terminal
            && term != b"dumb"
            && env::get("NO_COLOR").is_none();
    let colors = std::mem::take(&mut p.a.colors);
    plan::set_colors(&mut p, &colors)?;
    let link = plan::link(&p.a.hyperlink)?;
    if !link.is_empty() && p.color {
        p.link = link
            .replaced(
                b"{host}",
                &if link.has(b"{host}") {
                    host(&p.a.hostname_bin)
                } else {
                    vec![]
                },
            )
            .replaced(b"{wslprefix}", b"");
        p.link_line = link.has(b"{line}");
    }
    if p.mode == args::STANDARD {
        p.between = if p.heading {
            Some(vec![])
        } else if p.before > 0 || p.after > 0 {
            p.a.separator.clone()
        } else {
            None
        };
    }
    p.term = if p.a.null_data { 0 } else { 10 };
    p.eol = if p.a.null_data {
        "\0"
    } else if p.a.crlf {
        "\r\n"
    } else {
        "\n"
    };
    p.slow = pcre || p.a.all_lines || p.a.null_data;
    p.spans = !p.match_color.is_empty()
        || p.column
        || p.a.only_matching
        || p.a.vimgrep
        || p.a.replace.is_some()
        || p.stats()
        || p.mode == args::COUNT_MATCHES
        || p.multi && p.mode == args::COUNT;
    p.simple = !(p.spans
        || p.multi
        || p.color
        || p.a.null
        || p.a.byte_offset
        || p.a.trim
        || p.a.max_columns > 0);
    p.map = !env::MACOS
        && (p.a.mmap == When::Always
            || p.a.mmap == When::Auto && p.paths.len() <= 10 && p.paths.iter().all(|f| f != b"-"));
    if p.a.mmap == When::Auto && p.map {
        for f in &p.paths {
            p.map = p.map && is_file(f);
        }
    }
    p.map = p.map && p.paths.iter().all(|f| programs::command(&p, f).is_empty());
    p.mapped = p.multi || p.map;
    p.tally = p.mode == args::COUNT
        && !(p.multi
            || p.stats()
            || p.a.quiet
            || p.a.invert
            || p.a.stop_on_nonmatch
            || max(p.before, p.after) > 0
            || p.a.max_count >= 0);
    p.possible = !searches || p.a.max_count != 0 && (!patterns.is_empty() || p.a.invert);
    p.quit_early = p.a.quiet && !p.stats();
    // What depends on the lines before is left to one task, and so is PCRE2, which can fail.
    p.split = p.a.split_files
        && !(p.multi
            || p.a.null_data
            || pcre
            || max(p.before, p.after) > 0
            || p.a.max_count >= 0
            || p.a.stop_on_nonmatch);
    Ok(p)
}

fn is_dir(path: &[u8]) -> bool {
    fs::info(path).map_or(false, |i| i.is_dir)
}
fn is_file(path: &[u8]) -> bool {
    fs::info(path).map_or(false, |i| i.is_file)
}
fn host(program: &[u8]) -> Str {
    if !program.is_empty() {
        if let Ok(said) = capture(&[program.to_vec()], b"") {
            if said.code == 0 && !said.out.trimmed().is_empty() {
                return said.out.trimmed().to_vec();
            }
        }
    }
    let name = fs::read(b"/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trimmed()
        .to_vec();
    if !name.is_empty() {
        name
    } else {
        env::get("HOSTNAME").unwrap_or_default()
    }
}

fn read_input() -> Str {
    let mut text = vec![];
    loop {
        let part = io::read(64 * KB).unwrap_or_default();
        if part.is_empty() {
            break;
        }
        add!(text, part);
    }
    text
}
