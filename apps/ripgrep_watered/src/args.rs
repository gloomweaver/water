// The command line. The flags are the ones of `rg`, and so are their meanings. `src/args.water`
use crate::rt::*;
use crate::wstd::cli::{self, usage, Fault, Given, Spec, UsageErr};
use crate::{encodings, generate};

pub const STANDARD: Int = 0;
pub const FILES_WITH: Int = 1;
pub const FILES_WITHOUT: Int = 2;
pub const COUNT: Int = 3;
pub const COUNT_MATCHES: Int = 4;
pub const JSON: Int = 5;
pub const LIST_FILES: Int = 6;
pub const LIST_TYPES: Int = 7;
pub const GENERATE: Int = 8;
// These end the program at once.
pub const HELP: Int = 9;
pub const LONG_HELP: Int = 10;
pub const VERSION: Int = 11;
pub const PCRE2_VERSION: Int = 12;

// The engines for the pattern
#[derive(Clone, Copy, PartialEq)]
pub enum Engine {
    Own,
    Pcre2,
    Both, // PCRE2 for what the own one does not know
}

#[derive(Clone, Copy, PartialEq)]
pub enum Case {
    Exact,
    Ignore,
    Smart,
}

#[derive(Clone, Copy, PartialEq)]
pub enum When {
    Auto,
    Never,
    Always,
}

const NO_SORT: &[u8] = b"";

pub struct Wrong {
    pub msg: Str,
}
pub fn wrong<T>(msg: Str) -> Result<T, Wrong> {
    Err(Wrong { msg })
}

pub struct Change {
    pub how: How,
    pub text: Str,
}
// What happens to a file type
pub enum How {
    Clear,
    Add,
    Select,
    Negate,
}

// `file` is set for a pattern from `-f`.
pub struct Source {
    pub text: Str,
    pub file: bool,
}

pub struct Args {
    pub rest: Vec<Str>,
    pub patterns: Vec<Source>,
    // What the program does
    pub mode: Int,
    pub generate: Str,
    // Lines around a match
    pub after: Option<Int>,
    pub before: Option<Int>,
    pub around: Int, // -C, which -A and -B override
    pub all_lines: bool,
    // The pattern
    pub case: Case,
    pub fixed: bool,
    pub invert: bool,
    pub unicode: bool,
    pub dot_all: bool,
    pub whole_line: bool,
    pub whole_word: bool,
    pub multiline: bool,
    pub stop_on_nonmatch: bool,
    pub crlf: bool,
    pub null_data: bool,
    pub engine: Engine,
    pub size_limit: Int,
    // The files
    pub binary: bool,
    pub as_text: bool,
    pub encoding: Str,
    pub follow: bool,
    pub globs: Vec<Str>,
    pub iglobs: Vec<Str>,
    pub globs_no_case: bool,
    pub hidden: bool,
    pub ignore_files: Vec<Str>,
    pub ignore_no_case: bool,
    pub max_depth: Int,
    pub max_filesize: Int,
    pub mmap: When, // files as a whole or in parts, which changes where zeros are looked for
    pub no_dot: bool,
    pub no_exclude: bool,
    pub no_files: bool,
    pub no_global: bool,
    pub no_parent: bool,
    pub no_vcs: bool,
    pub no_git: bool,
    unrestricted: Int,
    pub one_file_system: bool,
    pub types: Vec<Change>,
    pub pre: Str, // the program that turns files into text
    pub search_zip: bool,
    pub pre_globs: Vec<Str>,
    // The output
    pub byte_offset: bool,
    pub color: When,
    pub colors: Vec<Str>,
    pub column: Option<bool>,
    pub separator: Option<Str>,
    pub field_context: Str,
    pub field_match: Str,
    pub heading: Option<bool>,
    pub hostname_bin: Str,
    pub hyperlink: Str,
    pub include_zero: bool,
    pub line_buffered: bool,
    pub line_number: Option<bool>,
    pub max_columns: Int,
    pub max_columns_preview: bool,
    pub max_count: Int,
    pub null: bool,
    pub only_matching: bool,
    pub path_separator: Str,
    pub quiet: bool,
    pub replace: Option<Str>,
    pub sort: Str,
    pub reverse: bool,
    pub stats: bool,
    pub trim: bool,
    pub vimgrep: bool,
    pub with_filename: Option<bool>,
    // The program itself
    pub no_config: bool,
    pub no_ignore_messages: bool,
    pub no_messages: bool,
    pub threads: Int,
    pub split_files: bool, // not in `rg`
}
impl Args {
    fn new() -> Args {
        Args {
            rest: vec![],
            patterns: vec![],
            mode: STANDARD,
            generate: vec![],
            after: None,
            before: None,
            around: -1,
            all_lines: false,
            case: Case::Exact,
            fixed: false,
            invert: false,
            unicode: true,
            dot_all: false,
            whole_line: false,
            whole_word: false,
            multiline: false,
            stop_on_nonmatch: false,
            crlf: false,
            null_data: false,
            engine: Engine::Own,
            size_limit: -1,
            binary: false,
            as_text: false,
            encoding: b"auto".to_vec(),
            follow: false,
            globs: vec![],
            iglobs: vec![],
            globs_no_case: false,
            hidden: false,
            ignore_files: vec![],
            ignore_no_case: false,
            max_depth: -1,
            max_filesize: -1,
            mmap: When::Auto,
            no_dot: false,
            no_exclude: false,
            no_files: false,
            no_global: false,
            no_parent: false,
            no_vcs: false,
            no_git: false,
            unrestricted: 0,
            one_file_system: false,
            types: vec![],
            pre: vec![],
            search_zip: false,
            pre_globs: vec![],
            byte_offset: false,
            color: When::Auto,
            colors: vec![],
            column: None,
            separator: Some(b"--".to_vec()),
            field_context: b"-".to_vec(),
            field_match: b":".to_vec(),
            heading: None,
            hostname_bin: vec![],
            hyperlink: vec![],
            include_zero: false,
            line_buffered: false,
            line_number: None,
            max_columns: 0,
            max_columns_preview: false,
            max_count: -1,
            null: false,
            only_matching: false,
            path_separator: vec![],
            quiet: false,
            replace: None,
            sort: NO_SORT.to_vec(),
            reverse: false,
            stats: false,
            trim: false,
            vimgrep: false,
            with_filename: None,
            no_config: false,
            no_ignore_messages: false,
            no_messages: false,
            threads: 0,
            split_files: false,
        }
    }
}

// The lines of `command Args:`. `switch` has a name to turn it off or not, `value` is followed by one, and `on` runs some code.
macro_rules! switch {
    ($names:literal, $off:literal, $field:ident) => {
        Spec {
            names: $names,
            off: $off,
            value: false,
            read: |s: &mut Args, g: &Given| {
                s.$field = !g.off;
                Ok(())
            },
        }
    };
    ($names:literal, $off:literal, $field:ident?) => {
        Spec {
            names: $names,
            off: $off,
            value: false,
            read: |s: &mut Args, g: &Given| {
                s.$field = Some(!g.off);
                Ok(())
            },
        }
    };
}
macro_rules! value {
    ($names:literal, |$s:ident, $v:ident| $do:expr) => {
        Spec {
            names: $names,
            off: "",
            value: true,
            read: |$s: &mut Args, g: &Given| {
                let $v: &[u8] = &g.value;
                $do;
                Ok(())
            },
        }
    };
}
macro_rules! on {
    ($names:literal, |$s:ident| $do:expr) => {
        Spec {
            names: $names,
            off: "",
            value: false,
            read: |$s: &mut Args, _: &Given| {
                $do;
                Ok(())
            },
        }
    };
}

static SPECS: &[Spec<Args>] = &[
    value!("", |s, v| s.rest.push(v.to_vec())),
    value!("-e --regexp", |s, v| s.patterns.push(Source {
        text: v.to_vec(),
        file: false
    })),
    value!("-f --file", |s, v| s.patterns.push(Source {
        text: v.to_vec(),
        file: true
    })),
    // What the program does
    on!("-c --count", |s| set_mode(s, COUNT)),
    on!("--count-matches", |s| set_mode(s, COUNT_MATCHES)),
    on!("--files", |s| set_mode(s, LIST_FILES)),
    on!("-l --files-with-matches", |s| set_mode(s, FILES_WITH)),
    on!("--files-without-match", |s| set_mode(s, FILES_WITHOUT)),
    on!("--json", |s| set_mode(s, JSON)),
    on!("--no-json", |s| if s.mode == JSON {
        s.mode = STANDARD
    }),
    on!("--type-list", |s| set_mode(s, LIST_TYPES)),
    on!("-h", |s| set_mode(s, HELP)),
    on!("--help", |s| set_mode(s, LONG_HELP)),
    on!("-V --version", |s| set_mode(s, VERSION)),
    on!("--pcre2-version", |s| set_mode(s, PCRE2_VERSION)),
    value!("--generate", |s, v| {
        s.generate = known_kind(v)?;
        set_mode(s, GENERATE)
    }),
    // Lines around a match
    value!("-A --after-context", |s, v| {
        let n = number(v)?;
        s.all_lines = false;
        s.after = Some(n)
    }),
    value!("-B --before-context", |s, v| {
        let n = number(v)?;
        s.all_lines = false;
        s.before = Some(n)
    }),
    value!("-C --context", |s, v| {
        let n = number(v)?;
        s.all_lines = false;
        s.around = n
    }),
    on!("--passthru --passthrough", |s| {
        s.all_lines = true;
        s.after = None;
        s.before = None;
        s.around = -1
    }),
    // The pattern
    on!("-s --case-sensitive", |s| s.case = Case::Exact),
    on!("-i --ignore-case", |s| s.case = Case::Ignore),
    on!("-S --smart-case", |s| s.case = Case::Smart),
    switch!("-F --fixed-strings", "--no-fixed-strings", fixed),
    switch!("-v --invert-match", "--no-invert-match", invert),
    switch!(
        "--unicode --pcre2-unicode",
        "--no-unicode --no-pcre2-unicode",
        unicode
    ),
    switch!("--multiline-dotall", "--no-multiline-dotall", dot_all),
    on!("-x --line-regexp", |s| {
        s.whole_line = true;
        s.whole_word = false
    }),
    on!("-w --word-regexp", |s| {
        s.whole_word = true;
        s.whole_line = false
    }),
    on!("-U --multiline", |s| {
        s.multiline = true;
        s.stop_on_nonmatch = false
    }),
    on!("--no-multiline", |s| s.multiline = false),
    on!("--stop-on-nonmatch", |s| {
        s.stop_on_nonmatch = true;
        s.multiline = false
    }),
    on!("--crlf", |s| {
        s.crlf = true;
        s.null_data = false
    }),
    on!("--no-crlf", |s| s.crlf = false),
    on!("--null-data", |s| {
        s.null_data = true;
        s.crlf = false
    }),
    value!("--engine", |s, v| s.engine = engine_of(v)?),
    on!("-P --pcre2", |s| s.engine = Engine::Pcre2),
    on!("--auto-hybrid-regex", |s| s.engine = Engine::Both),
    on!("--no-pcre2 --no-auto-hybrid-regex", |s| s.engine =
        Engine::Own),
    value!("--regex-size-limit", |s, v| s.size_limit = size(v)?),
    value!("--dfa-size-limit", |_s, v| size(v)?),
    // The files
    on!("--binary", |s| {
        s.binary = true;
        s.as_text = false
    }),
    on!("-a --text", |s| {
        s.as_text = true;
        s.binary = false
    }),
    on!("--no-binary --no-text", |s| {
        s.as_text = false;
        s.binary = false
    }),
    Spec {
        names: "-E --encoding",
        off: "--no-encoding",
        value: true,
        read: |s, g| {
            s.encoding = if g.off {
                b"auto".to_vec()
            } else {
                encoding_of(&g.value)?
            };
            Ok(())
        },
    },
    switch!("-L --follow", "--no-follow", follow),
    value!("-g --glob", |s, v| s.globs.push(v.to_vec())),
    value!("--iglob", |s, v| s.iglobs.push(v.to_vec())),
    switch!(
        "--glob-case-insensitive",
        "--no-glob-case-insensitive",
        globs_no_case
    ),
    switch!("-. --hidden", "--no-hidden", hidden),
    value!("--ignore-file", |s, v| s.ignore_files.push(v.to_vec())),
    switch!(
        "--ignore-file-case-insensitive",
        "--no-ignore-file-case-insensitive",
        ignore_no_case
    ),
    value!("-d --max-depth --maxdepth", |s, v| s.max_depth = number(v)?),
    value!("--max-filesize", |s, v| s.max_filesize = size(v)?),
    on!("--mmap", |s| s.mmap = When::Always),
    on!("--no-mmap", |s| s.mmap = When::Never),
    switch!("--no-ignore-dot", "--ignore-dot", no_dot),
    switch!("--no-ignore-exclude", "--ignore-exclude", no_exclude),
    switch!("--no-ignore-files", "--ignore-files", no_files),
    switch!("--no-ignore-global", "--ignore-global", no_global),
    switch!("--no-ignore-parent", "--ignore-parent", no_parent),
    switch!("--no-ignore-vcs", "--ignore-vcs", no_vcs),
    switch!("--no-require-git", "--require-git", no_git),
    on!("--no-ignore", |s| no_ignore(s, true)),
    on!("--ignore", |s| no_ignore(s, false)),
    on!("-u --unrestricted", |s| {
        s.unrestricted += 1;
        match s.unrestricted {
            1 => no_ignore(s, true),
            2 => s.hidden = true,
            3 => {
                s.binary = true;
                s.as_text = false
            }
            _ => return Err(usage(text!("flag can only be repeated up to 3 times"))),
        }
    }),
    switch!("--one-file-system", "--no-one-file-system", one_file_system),
    value!("-t --type", |s, v| s.types.push(Change {
        how: How::Select,
        text: v.to_vec()
    })),
    value!("-T --type-not", |s, v| s.types.push(Change {
        how: How::Negate,
        text: v.to_vec()
    })),
    value!("--type-add", |s, v| s.types.push(Change {
        how: How::Add,
        text: v.to_vec()
    })),
    value!("--type-clear", |s, v| s.types.push(Change {
        how: How::Clear,
        text: v.to_vec()
    })),
    value!("--pre", |s, v| {
        s.pre = v.to_vec();
        s.search_zip = s.search_zip && v.is_empty()
    }),
    on!("--no-pre", |s| s.pre = vec![]),
    on!("-z --search-zip", |s| {
        s.search_zip = true;
        s.pre = vec![]
    }),
    on!("--no-search-zip", |s| s.search_zip = false),
    value!("--pre-glob", |s, v| s.pre_globs.push(v.to_vec())),
    // The output
    switch!("-b --byte-offset", "--no-byte-offset", byte_offset),
    value!("--color", |s, v| s.color = when(v)?),
    value!("--colors", |s, v| s.colors.push(v.to_vec())),
    switch!("--column", "--no-column", column?),
    value!("--context-separator", |s, v| s.separator =
        Some(unescape(v))),
    on!("--no-context-separator", |s| s.separator = None),
    value!("--field-context-separator", |s, v| s.field_context =
        unescape(v)),
    value!("--field-match-separator", |s, v| s.field_match =
        unescape(v)),
    switch!("--heading", "--no-heading", heading?),
    value!("--hostname-bin", |s, v| s.hostname_bin = v.to_vec()),
    value!("--hyperlink-format", |s, v| s.hyperlink = v.to_vec()),
    switch!("--include-zero", "--no-include-zero", include_zero),
    switch!(
        "--line-buffered",
        "--no-line-buffered --block-buffered --no-block-buffered",
        line_buffered
    ),
    switch!("-n --line-number", "-N --no-line-number", line_number?),
    value!("-M --max-columns", |s, v| s.max_columns = number(v)?),
    switch!(
        "--max-columns-preview",
        "--no-max-columns-preview",
        max_columns_preview
    ),
    value!("-m --max-count", |s, v| s.max_count = number(v)?),
    switch!("-0 --null", "", null),
    switch!("-o --only-matching", "", only_matching),
    value!("--path-separator", |s, v| s.path_separator = one_byte(v)?),
    on!("-p --pretty", |s| {
        s.color = When::Always;
        s.heading = Some(true);
        s.line_number = Some(true)
    }),
    switch!("-q --quiet", "", quiet),
    value!("-r --replace", |s, v| s.replace = Some(v.to_vec())),
    value!("--sort", |s, v| {
        s.sort = order_of(v)?;
        s.reverse = false
    }),
    value!("--sortr", |s, v| {
        s.sort = order_of(v)?;
        s.reverse = true
    }),
    on!("--sort-files", |s| {
        s.sort = b"path".to_vec();
        s.reverse = false
    }),
    on!("--no-sort-files", |s| s.sort = NO_SORT.to_vec()),
    switch!("--stats", "--no-stats", stats),
    switch!("--trim", "--no-trim", trim),
    switch!("--vimgrep", "", vimgrep),
    switch!("-H --with-filename", "-I --no-filename", with_filename?),
    // The program itself
    switch!("--no-config", "", no_config),
    switch!(
        "--no-ignore-messages",
        "--ignore-messages",
        no_ignore_messages
    ),
    switch!("--no-messages", "--messages", no_messages),
    value!("-j --threads", |s, v| s.threads = number(v)?),
    switch!("--split-files", "--no-split-files", split_files),
    on!("--debug --trace", |_s| ()),
];

fn read(args: &[Str]) -> Result<Args, UsageErr> {
    let scanned = cli::scan(SPECS, args);
    let mut out = Args::new();
    for given in &scanned.given {
        (SPECS[u(given.spec)].read)(&mut out, given).map_err(|e| cli::explained(e, given))?;
    }
    match scanned.stop {
        Some(stop) => Err(stop),
        None => Ok(out),
    }
}
pub fn parse(args: &[Str]) -> Result<Args, Wrong> {
    read(args).or_else(|e| {
        wrong(match e.kind {
            Fault::Unknown => text!("unrecognized flag ", e.flag),
            Fault::NoValue => text!(
                "missing value for flag ",
                e.flag,
                ": missing argument for option '",
                e.flag,
                "'"
            ),
            Fault::ExtraValue => {
                text!(
                    "invalid CLI arguments: unexpected argument for option '",
                    e.flag,
                    "': \"",
                    e.value.replaced(b"\\", b"\\\\").replaced(b"\"", b"\\\""),
                    "\""
                )
            }
            Fault::BadValue => text!("error parsing flag ", e.flag, ": ", e.reason),
        })
    })
}

// The last one counts, but nothing replaces the help and the version.
fn set_mode(a: &mut Args, m: Int) {
    if m >= HELP || a.mode < HELP {
        a.mode = m;
    }
}

fn no_ignore(a: &mut Args, on: bool) {
    a.no_dot = on;
    a.no_exclude = on;
    a.no_global = on;
    a.no_parent = on;
    a.no_vcs = on;
}

fn number(s: &[u8]) -> Result<Int, UsageErr> {
    if s.is_empty() {
        return Err(usage(text!(
            "value is not a valid number: cannot parse integer from empty string"
        )));
    }
    let digits = match s {
        [b'+', rest @ ..] if !rest.is_empty() => rest,
        _ => s,
    };
    match digits.parse_int() {
        Some(n) if n >= 0 => return Ok(n),
        _ => (),
    }
    if digits.iter().any(|c| !c.is_ascii_digit()) {
        return Err(usage(text!(
            "value is not a valid number: invalid digit found in string"
        )));
    }
    // Nothing has so many lines, so the largest number is as good as what `rg` also takes.
    let digits = digits.rest(digits.iter().take_while(|c| **c == b'0').count() as Int);
    if digits.n() < 20 || digits.n() == 20 && digits <= &b"18446744073709551615"[..] {
        return Ok(Int::MAX);
    }
    Err(usage(text!(
        "value is not a valid number: number too large to fit in target type"
    )))
}
// A number of bytes, such as `10K`
fn size(s: &[u8]) -> Result<Int, UsageErr> {
    let by = match if s.is_empty() { 0 } else { s[s.len() - 1] } {
        75 => KB,
        77 => MB,
        71 => GB,
        _ => 1,
    };
    let n = (if by > 1 { s.cut(0, s.n() - 1) } else { s })
        .parse_int()
        .unwrap_or(-1);
    if n < 0 {
        return Err(usage(text!("invalid size: invalid format for size '", s, "', which should be a non-empty sequence of digits followed by an optional 'K', 'M' or 'G' suffix")));
    }
    if n > Int::MAX / by {
        return Err(usage(text!("size '", s, "' is too large")));
    }
    Ok(n * by)
}

fn no_choice(s: &[u8]) -> UsageErr {
    usage(text!("choice '", s, "' is unrecognized"))
}
fn when(s: &[u8]) -> Result<When, UsageErr> {
    match s {
        b"never" => Ok(When::Never),
        b"auto" => Ok(When::Auto),
        b"always" | b"ansi" => Ok(When::Always),
        _ => Err(no_choice(s)),
    }
}
fn order_of(s: &[u8]) -> Result<Str, UsageErr> {
    match s {
        b"none" => Ok(NO_SORT.to_vec()),
        b"path" | b"modified" | b"accessed" | b"created" => Ok(s.to_vec()),
        _ => Err(no_choice(s)),
    }
}
fn known_kind(s: &[u8]) -> Result<Str, UsageErr> {
    if generate::KINDS.iter().any(|k| k.as_bytes() == s) {
        Ok(s.to_vec())
    } else {
        Err(no_choice(s))
    }
}
fn engine_of(s: &[u8]) -> Result<Engine, UsageErr> {
    match s {
        b"default" => Ok(Engine::Own),
        b"pcre2" => Ok(Engine::Pcre2),
        b"auto" => Ok(Engine::Both),
        _ => Err(usage(text!("unrecognized regex engine '", s, "'"))),
    }
}
fn encoding_of(s: &[u8]) -> Result<Str, UsageErr> {
    encodings::known(s).ok_or_else(|| usage(text!("grep config error: unknown encoding: ", s)))
}
fn one_byte(s: &[u8]) -> Result<Str, UsageErr> {
    let out = unescape(s);
    if out.len() > 1 {
        return Err(usage(text!(
            "A path separator must be exactly one byte, but the given separator is ",
            out.n(),
            " bytes: ",
            s,
            "\nIn some shells on Windows '/' is automatically expanded. Use '//' instead."
        )));
    }
    Ok(out)
}
// `\\t`, `\\x00` and the like
fn unescape(s: &[u8]) -> Str {
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        i += 1;
        if c != 92 || i >= s.len() {
            out.push(c);
            continue;
        }
        let e = s[i];
        i += 1;
        match e {
            110 => out.push(10),
            114 => out.push(13),
            116 => out.push(9),
            48 => out.push(0),
            92 => out.push(92),
            120 => {
                let n = if i + 2 <= s.len() {
                    hex(&s[i..i + 2])
                } else {
                    -1
                };
                if n < 0 {
                    out.push(92);
                    out.push(120);
                } else {
                    out.push(n as u8);
                    i += 2;
                }
            }
            _ => {
                out.push(92);
                out.push(e);
            }
        }
    }
    out
}
pub fn hex(s: &[u8]) -> Int {
    let mut n = 0;
    for &b in s {
        let c = b as Int | 32;
        let d = if c >= 48 && c <= 57 {
            c - 48
        } else if c >= 97 && c <= 102 {
            c - 87
        } else {
            -1
        };
        if d < 0 {
            return -1;
        }
        n = n * 16 + d;
    }
    n
}
