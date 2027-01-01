// Everything that is decided before the search: what the flags mean together, the pattern, colors and links. `src/plan.water`
use crate::args::{self, wrong, Args, Case, Engine, Wrong};
use crate::rt::*;
use crate::wstd::regex_sets as ranges;
use crate::wstd::regex_syntax as syntax;
use crate::{glob, pcre, regex};

pub struct Plan {
    pub a: Args,
    pub mode: Int,
    pub paths: Vec<Str>,
    pub bare: bool, // nobody named a path, so they are printed without `./`
    pub one: bool,  // one file
    pub re: regex::Regex,
    pub possible: bool, // whether anything can match at all
    pub before: Int,
    pub after: Int,
    pub heading: bool,
    pub column: bool,
    pub numbers: bool,
    pub names: bool, // whether to print paths
    pub color: bool,
    // Before the text of a kind. Empty means no color.
    pub path_color: Str,
    pub line_color: Str,
    pub column_color: Str,
    pub match_color: Str,
    pub highlight: Str,
    pub link: Str,
    pub link_line: bool,      // whether the link is different for each line
    pub between: Option<Str>, // what stands between two files
    pub term: u8,             // what ends a line
    pub eol: &'static str,    // what the output has there
    pub multi: bool,          // a match can go over several lines
    pub slow: bool,           // each line has to be looked at
    pub spans: bool,          // whether it matters where in a line the matches are
    pub simple: bool,         // a line is printed as it is, behind the path and its number
    pub tally: bool,          // only the number of lines is wanted
    pub map: bool,            // files become a part of the memory
    pub mapped: bool, // files are searched as a whole, which changes where zeros are looked for
    pub quit_early: bool,
    pub split: bool, // several tasks may search one file
    pub cwd: Str,
    pub pre_globs: glob::Rules, // --pre-glob
}
impl Plan {
    pub fn new(a: Args, re: regex::Regex, multi: bool, cwd: Str, pre_globs: glob::Rules) -> Plan {
        Plan {
            mode: a.mode,
            paths: a.rest.clone(),
            a,
            bare: false,
            one: false,
            re,
            possible: true,
            before: 0,
            after: 0,
            heading: false,
            column: false,
            numbers: false,
            names: false,
            color: false,
            path_color: vec![],
            line_color: vec![],
            column_color: vec![],
            match_color: vec![],
            highlight: vec![],
            link: vec![],
            link_line: false,
            between: None,
            term: 10,
            eol: "\n",
            multi,
            slow: false,
            spans: false,
            simple: false,
            tally: false,
            map: false,
            mapped: false,
            quit_early: false,
            split: false,
            cwd,
            pre_globs,
        }
    }
    pub fn stats(&self) -> bool {
        self.a.stats && self.mode < args::LIST_FILES || self.mode == args::JSON
    }
}

fn escape(p: &[u8]) -> Str {
    let mut out = vec![];
    for i in 0..p.n() {
        if syntax::is_mark(p[u(i)] as Int) {
            add!(out, "\\");
        }
        add!(out, p.cut(i, i + 1));
    }
    out
}

// Whether `-S` ignores the case: a pattern has something that stands for itself, but no capital letter does.
fn is_small(p: &[u8]) -> bool {
    let all = syntax::chars(p).unwrap_or_default();
    let capitals = ranges::property(b"uppercase").unwrap_or_default();
    let mut i = 0;
    let mut any = false;
    while i < all.len() {
        let c = all[i];
        i += 1;
        if c == 92 && i < all.len() {
            let e = all[i];
            i += 1;
            if (e == 112 || e == 80) && i < all.len() {
                if all[i] == 123 {
                    while i < all.len() && all[i] != 125 {
                        i += 1;
                    }
                }
                i += 1;
            } else if syntax::is_mark(e) || b"aftnrv".has(&byte(e)) {
                any = true;
            } else if e == 120 || e == 117 || e == 85 {
                let mut n = 0;
                let braces = i < all.len() && all[i] == 123;
                i += braces as usize;
                while i < all.len() && syntax::hex_digit(all[i]) >= 0 {
                    n = n * 16 + syntax::hex_digit(all[i]);
                    i += 1;
                }
                if ranges::has(&capitals, n) {
                    return false;
                }
                any = true;
            }
        } else if c == 40 && i < all.len() && all[i] == 63 {
            while i < all.len() && all[i] != 58 && all[i] != 41 && all[i] != 62 {
                i += 1;
            }
        } else if c == 123 {
            while i < all.len() && all[i] != 125 {
                i += 1;
            }
        } else if ranges::has(&capitals, c) {
            return false;
        } else if !b".[]()*+?|^$}".has(&byte(c)) {
            any = true;
        }
    }
    any
}

fn byte(c: Int) -> Str {
    if c < 128 {
        vec![c as u8]
    } else {
        b"~".to_vec()
    }
}

fn has_zero(n: &syntax::Node) -> bool {
    match n.kind {
        syntax::TEXT => n.text.has(b"\0"),
        syntax::SET => n.set.len() == 1 && n.set[0].lo == 0 && n.set[0].hi == 0,
        _ => n.kids.iter().any(has_zero),
    }
}
fn may_have(n: &syntax::Node, c: Int) -> bool {
    match n.kind {
        syntax::TEXT => n.text.has(&[c as u8]),
        syntax::SET => ranges::has(&n.set, c),
        _ => n.kids.iter().any(|k| may_have(k, c)),
    }
}

// Whether it asks for the start or the end of a line or of the text, which depends on what is around
fn has_edge(n: &syntax::Node) -> bool {
    n.kind == syntax::LOOK && n.n <= syntax::CRLF_END || n.kids.iter().any(has_edge)
}

// Where each line is a text of its own, its start is the start of the text.
fn by_line(n: &syntax::Node, start: Int) -> syntax::Node {
    let mut out = n.clone();
    if n.kind == syntax::LOOK && (n.n == syntax::START || n.n == syntax::END) {
        out.n = start + n.n;
    }
    out.kids = n.kids.iter().map(|k| by_line(k, start)).collect();
    out
}

pub struct Made {
    pub re: regex::Regex,
    pub multi: bool,
}

pub fn pattern(a: &Args, patterns: &[Str]) -> Result<Made, Wrong> {
    if a.engine == Engine::Pcre2 {
        return by_pcre2(a, patterns);
    }
    match by_own(a, patterns) {
        Ok(made) => Ok(made),
        Err(e) => {
            if a.engine == Engine::Own {
                if pcre::version().is_empty()
                    || !(e.msg.has(b"backreferences") || e.msg.has(b"look-around"))
                {
                    return Err(e);
                }
                return wrong(text!(e.msg, "\n\nConsider enabling PCRE2 with the --pcre2 flag, which can handle backreferences\nand look-around."));
            }
            by_pcre2(a, patterns).or_else(|other| {
                let line = "~".repeat(79);
                wrong(text!(
                    "regex could not be compiled with either the default regex engine or with PCRE2.\n\ndefault regex engine error:\n", line, "\n", e.msg, "\n", line,
                    "\n\nPCRE2 regex engine error:\n", other.msg
                ))
            })
        }
    }
}

fn by_pcre2(a: &Args, patterns: &[Str]) -> Result<Made, Wrong> {
    let mut one = patterns
        .iter()
        .map(|p| text!("(?:", if a.fixed { quoted(p) } else { p.clone() }, ")"))
        .collect::<Vec<_>>()
        .join(&b"|"[..]);
    let smart = a.case == Case::Smart && !has_any_capital(&one);
    if patterns.is_empty() {
        one = b"[^\\S\\s]".to_vec();
    }
    if a.whole_line {
        one = text!("(?m:^)(?:", one, ")(?m:$)");
    } else if a.whole_word {
        one = text!("(?<!\\w)(?:", one, ")(?!\\w)");
    }
    let p = match pcre::compile(
        &one,
        pcre::Options {
            no_case: a.case == Case::Ignore || smart,
            dot_all: a.multiline && a.dot_all,
            unicode: a.unicode,
            crlf: a.crlf,
        },
    ) {
        Ok(p) => p,
        Err(e) => return wrong(e.msg),
    };
    let mut re = regex::Regex::from_tree(&syntax::set(vec![], false), p.names.clone(), 200000)
        .ok()
        .expect("an empty set");
    re.pcre = Some(p);
    Ok(Made {
        re,
        multi: a.multiline,
    })
}
fn quoted(p: &[u8]) -> Str {
    let mut out = vec![];
    for i in 0..p.n() {
        if b"\\.+*?()|[]{}^$#-".has(p.cut(i, i + 1)) {
            add!(out, "\\");
        }
        add!(out, p.cut(i, i + 1));
    }
    out
}
// As `rg` does it here: only what stands behind a backslash does not count.
fn has_any_capital(p: &[u8]) -> bool {
    let all = syntax::chars(p).unwrap_or_default();
    let capitals = ranges::property(b"uppercase").unwrap_or_default();
    let mut i = 0;
    while i < all.len() {
        if all[i] != 92 && ranges::has(&capitals, all[i]) {
            return true;
        }
        i += if all[i] == 92 { 2 } else { 1 };
    }
    false
}

fn by_own(a: &Args, patterns: &[Str]) -> Result<Made, Wrong> {
    let smart = a.case == Case::Smart
        && is_small(
            &patterns
                .iter()
                .map(|p| if a.fixed { escape(p) } else { p.clone() })
                .collect::<Vec<_>>()
                .join(&b"|"[..]),
        );
    let flags = syntax::Flags {
        case: a.case == Case::Ignore || smart,
        lines: true,
        dot_all: a.multiline && a.dot_all,
        unicode: a.unicode,
        wide: a.unicode,
        crlf: a.crlf,
        ..Default::default()
    };
    let mut tree = syntax::set(vec![], false);
    let mut names = vec![vec![]];
    if !patterns.is_empty() {
        let one = patterns
            .iter()
            .map(|p| text!("(?:", if a.fixed { escape(p) } else { p.clone() }, ")"))
            .collect::<Vec<_>>()
            .join(&b"|"[..]);
        let p = match syntax::read(&one, flags) {
            Ok(p) => p,
            Err(e) => {
                return wrong(text!(
                    "regex parse error:\n    ",
                    one,
                    "\n    ",
                    " ".repeat(u(e.at)),
                    "^\nerror: ",
                    e.msg
                ))
            }
        };
        tree = p.tree;
        names = p.names;
    }
    if !a.as_text && !a.null_data && has_zero(&tree) {
        return wrong(text!(
            "pattern contains \"\\0\" but it is impossible to match\n\nConsider enabling text mode with the --text flag (or -a for short). Otherwise,\nbinary detection is enabled and matching a NUL byte is impossible."
        ));
    }
    let mut multi = false;
    if !a.multiline {
        tree = by_line(
            &tree,
            if a.crlf {
                syntax::CRLF_START
            } else {
                syntax::LINE_START
            },
        );
    }
    if a.multiline {
        multi = if a.null_data {
            may_have(&tree, 0)
        } else {
            may_have(&tree, 10) || has_edge(&tree)
        };
    } else {
        let ends: &[Int] = if a.null_data {
            &[0]
        } else if a.crlf {
            &[13, 10]
        } else {
            &[10]
        };
        for &c in ends {
            tree = match syntax::never(&tree, c) {
                Ok(rest) => rest,
                Err(e) => return wrong(text!(e.msg, "\n\nConsider enabling multiline mode with the --multiline flag (or -U for short).\nWhen multiline mode is enabled, new line characters can be matched.")),
            };
        }
    }
    if a.whole_line {
        let k = if a.crlf {
            syntax::CRLF_START
        } else {
            syntax::LINE_START
        };
        tree = syntax::all_of(vec![syntax::look(k), tree, syntax::look(k + 1)]);
    } else if a.whole_word {
        let k = if a.unicode { syntax::UNICODE } else { 0 };
        tree = syntax::all_of(vec![
            syntax::look(syntax::WORD_START_HALF + k),
            tree,
            syntax::look(syntax::WORD_END_HALF + k),
        ]);
    }
    let Ok(mut re) = regex::Regex::from_tree(
        &tree,
        names,
        if a.size_limit < 0 {
            2000000
        } else {
            a.size_limit / 50
        },
    ) else {
        return wrong(text!(
            "compiled regex exceeds size limit of ",
            if a.size_limit < 0 {
                100 * MB
            } else {
                a.size_limit
            }
        ));
    };
    re.crlf = a.crlf;
    Ok(Made { re, multi })
}

// ---- colors

#[derive(Default)]
struct Color {
    fg: Str,
    bg: Str,
    bold: bool,
    intense: bool,
    underline: bool,
    italic: bool,
}
impl Color {
    fn code(&self) -> Str {
        if self.fg.is_empty() && self.bg.is_empty() && !self.bold && !self.underline && !self.italic
        {
            return vec![];
        }
        let mut s = text!("\x1b[0m");
        if self.bold {
            add!(s, "\x1b[1m");
        }
        if self.italic {
            add!(s, "\x1b[3m");
        }
        if self.underline {
            add!(s, "\x1b[4m");
        }
        text!(
            s,
            paint(&self.fg, 3, self.intense),
            paint(&self.bg, 4, self.intense)
        )
    }
}
fn paint(c: &[u8], kind: Int, intense: bool) -> Str {
    if c.is_empty() {
        return vec![];
    }
    if c.starts_with(b"#") {
        return text!("\x1b[", kind, "8;2;", c.rest(1), "m");
    }
    if c.starts_with(b"=") {
        return text!("\x1b[", kind, "8;5;", c.rest(1), "m");
    }
    if intense {
        text!("\x1b[", kind, "8;5;", c.parse_int().unwrap_or(0) + 8, "m")
    } else {
        text!("\x1b[", kind, c, "m")
    }
}

fn number(s: &[u8]) -> Int {
    let n = if s.starts_with(b"0x") {
        args::hex(s.rest(2))
    } else {
        s.parse_int().unwrap_or(-1)
    };
    if n > 255 {
        -1
    } else {
        n
    }
}
fn color(s: &[u8]) -> Result<Str, Wrong> {
    let known = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ]
    .iter()
    .position(|c| c.as_bytes() == s.lower());
    if let Some(known) = known {
        return Ok(str(known as Int));
    }
    let parts: Vec<Int> = s.split_by(b",").into_iter().map(number).collect();
    if parts.iter().any(|n| *n < 0) || parts.len() != 1 && parts.len() != 3 {
        let plain = !s.has(b",") && s.parse_int().is_none() && !s.starts_with(b"0x");
        return wrong(if plain {
            text!(
                "unrecognized color name '",
                s,
                "'. Choose from: black, blue, green, red, cyan, magenta, yellow, white"
            )
        } else if parts.len() == 1 {
            text!("unrecognized ansi256 color number, should be '[0-255]' (or a hex number), but is '", s, "'")
        } else {
            text!("unrecognized RGB color triple, should be '[0-255],[0-255],[0-255]' (or a hex triple), but is '", s, "'")
        });
    }
    Ok(if parts.len() == 1 {
        text!("=", parts[0])
    } else {
        text!("#", parts[0], ";", parts[1], ";", parts[2])
    })
}

pub fn set_colors(p: &mut Plan, specs: &[Str]) -> Result<(), Wrong> {
    let kinds = ["path", "line", "column", "match", "highlight"];
    let fg = |c: &[u8]| Color {
        fg: c.to_vec(),
        ..Color::default()
    };
    let mut all = [
        fg(b"5"),
        fg(b"2"),
        Color::default(),
        Color {
            bold: true,
            ..fg(b"1")
        },
        Color::default(),
    ];
    for s in specs {
        let parts = s.split_by(b":");
        let bad = || {
            wrong(text!(
                "error parsing flag --colors: invalid color spec format: '",
                s,
                "'. Valid format is '(path|line|column|match|highlight):(fg|bg|style):(value)'."
            ))
        };
        if parts.len() < 2 || parts.len() > 3 {
            return bad();
        }
        let Some(k) = kinds.iter().position(|x| x.as_bytes() == parts[0].lower()) else {
            return wrong(text!(
                "error parsing flag --colors: unrecognized output type '",
                parts[0],
                "'. Choose from: path, line, column, match, highlight."
            ));
        };
        match &parts[1].lower()[..] {
            b"none" => all[k] = Color::default(),
            b"fg" | b"bg" => {
                if parts.len() < 3 {
                    return bad();
                }
                let c = match color(parts[2]) {
                    Ok(c) => c,
                    Err(e) => return wrong(text!("error parsing flag --colors: ", e.msg)),
                };
                if parts[1].lower() == b"fg" {
                    all[k].fg = c;
                } else {
                    all[k].bg = c;
                }
            }
            b"style" => {
                if parts.len() < 3 {
                    return bad();
                }
                let style = parts[2].lower();
                let on = !style.starts_with(b"no");
                match if on { &style[..] } else { style.rest(2) } {
                    b"bold" => all[k].bold = on,
                    b"intense" => all[k].intense = on,
                    b"underline" => all[k].underline = on,
                    b"italic" => all[k].italic = on,
                    _ => {
                        return wrong(text!(
                            "error parsing flag --colors: unrecognized style attribute '", parts[2],
                            "'. Choose from: nobold, bold, nointense, intense, nounderline, underline, noitalic, italic."
                        ))
                    }
                }
            }
            _ => {
                return wrong(text!(
                    "error parsing flag --colors: unrecognized spec type '",
                    parts[1],
                    "'. Choose from: fg, bg, style, none."
                ))
            }
        }
    }
    if p.color {
        p.path_color = all[0].code();
        p.line_color = all[1].code();
        p.column_color = all[2].code();
        p.match_color = all[3].code();
        p.highlight = all[4].code();
    }
    Ok(())
}

// ---- links

pub fn link(format: &[u8]) -> Result<Str, Wrong> {
    let f = match format {
        b"default" | b"file" => text!("file://{host}{path}"),
        b"none" => vec![],
        b"cursor" | b"vscode" | b"vscode-insiders" | b"vscodium" => {
            text!(format, "://file{path}:{line}:{column}")
        }
        b"grep+" => text!("grep+://{path}:{line}"),
        b"kitty" => text!("file://{host}{path}#{line}"),
        b"macvim" => text!("mvim://open?url=file://{path}&line={line}&column={column}"),
        b"textmate" => text!("txmt://open?url=file://{path}&line={line}&column={column}"),
        _ => format.to_vec(),
    };
    if f.is_empty() {
        return Ok(vec![]);
    }
    let start = "error parsing flag --hyperlink-format: invalid hyperlink format: ";
    let mut names: Vec<&[u8]> = vec![];
    let mut i = 0;
    while i < f.n() {
        if f[u(i)] == b'}' {
            return wrong(text!(
                start,
                "unopened variable: found '}' without a corresponding '{' preceding it"
            ));
        }
        if f[u(i)] == b'{' {
            let Some(end) = f.rest(i).find(b"}") else {
                return wrong(text!(
                    start,
                    "unclosed variable: found '{' without a corresponding '}' following it"
                ));
            };
            let name = f.cut(i + 1, i + end);
            if ![&b"path"[..], b"line", b"column", b"host", b"wslprefix"].contains(&name) {
                return wrong(text!(
                    start,
                    "invalid hyperlink format variable: '",
                    name,
                    "', choose from: path, line, column, host, wslprefix"
                ));
            }
            names.push(name);
            i += end;
        }
        i += 1;
    }
    if names.is_empty() {
        return wrong(text!(
            start,
            "at least a {path} variable is required in a hyperlink format, or otherwise use a valid alias: default, none, file, vscode, vscode-insiders, vscodium, cursor, macvim, textmate, grep+, kitty"
        ));
    }
    if !names.contains(&&b"path"[..]) {
        return wrong(text!(
            start,
            "the {path} variable is required in a hyperlink format"
        ));
    }
    if names.contains(&&b"column"[..]) && !names.contains(&&b"line"[..]) {
        return wrong(text!(
            start,
            "the hyperlink format contains a {column} variable, but no {line} variable is present"
        ));
    }
    let colon = f[..].find(b":").unwrap_or(0);
    let mut ok = colon > 0;
    for k in 0..colon {
        let d = f[u(k)];
        let c = d | 32;
        ok = ok
            && (c >= 97 && c <= 122
                || d >= b'0' && d <= b'9'
                || d == b'+'
                || d == b'-'
                || d == b'.');
    }
    if !ok {
        return wrong(text!(
            start,
            "the hyperlink format must start with a valid URL scheme, i.e., [0-9A-Za-z+-.]+:"
        ));
    }
    Ok(f)
}
