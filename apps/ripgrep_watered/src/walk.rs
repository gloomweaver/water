// Which files are searched: those in the folders that were given, without what ignore files, globs and types leave out. `src/walk.water`
use crate::args::{wrong, Args, Wrong};
use crate::glob::{self, Answer};
use crate::rt::fs::{DirEntry, FileInfo, Stream};
use crate::rt::*;
use crate::types;
use crate::wstd::path;

pub struct Options<'a> {
    pub a: &'a Args,
    cwd: Str,
    globs: glob::Rules, // -g
    types: types::Types,
    user: glob::Rules, // the file with ignore rules for all of somebody's repositories
    more: Vec<glob::Rules>, // --ignore-file
    out: Stream,       // where the output goes, which is not searched
}

// The ignore files of a folder
struct Level {
    dir: Str,                // from the root, without a `/` at the end
    above: bool,             // above the folder that was given
    top: bool,               // the top of a repository
    lists: Vec<glob::Rules>, // as in LISTS, and then `.git/info/exclude`
}

const LISTS: [&str; 3] = [".rgignore", ".ignore", ".gitignore"];
const DOT_GIT: Int = 8;
const GIT_FILE: Int = 16;
const JJ: Int = 32;

pub struct Job {
    shown: Str, // the path to print. Empty for the current folder if nobody named it
    full: Str,  // from the root
    depth: Int,
    above: Int,      // how many of the folders of `full` are above the one that was given
    marks: Vec<Int>, // for each folder of `full`, which ignore files it has
    ids: Vec<Int>, // device and inode of each folder since the one that was given, if links are followed
}

#[derive(Default)]
pub struct Item {
    pub shown: Str,
    full: Str, // only for a folder
    pub is_dir: bool,
    device: Int,
    inode: Int,
}

// ---- options

pub fn options<'a>(a: &'a Args, cwd: &[u8], out: Stream) -> Result<Options<'a>, Wrong> {
    let mut globs = chosen(&a.globs, a.globs_no_case)?;
    for g in &a.iglobs {
        add_glob(&mut globs, g, true)?;
    }
    let mut more = vec![];
    if !a.no_files {
        for f in &a.ignore_files {
            more.push(read_rules(f, a, true, true));
        }
    }
    let user = if a.no_vcs || a.no_global {
        glob::Rules::default()
    } else {
        read_rules(&user_file(), a, true, false)
    };
    Ok(Options {
        a,
        cwd: cwd.to_vec(),
        globs,
        types: if a.types.is_empty() {
            types::Types::default()
        } else {
            types::new(&a.types)?
        },
        user,
        more,
        out,
    })
}

pub fn chosen(all: &[Str], no_case: bool) -> Result<glob::Rules, Wrong> {
    let mut globs = glob::Rules::default();
    for g in all {
        add_glob(&mut globs, g, no_case)?;
    }
    Ok(globs)
}
fn add_glob(rs: &mut glob::Rules, g: &[u8], no_case: bool) -> Result<(), Wrong> {
    match rs.add(g, no_case, false) {
        Err(r) => wrong(text!("error parsing glob '", g, "': ", r.msg)),
        Ok(()) => Ok(()),
    }
}

// Where git's settings say that the rules for all repositories are
fn user_file() -> Str {
    let home = env::get("HOME").unwrap_or_default();
    let xdg = env::get("XDG_CONFIG_HOME").unwrap_or_default();
    let config = if !xdg.is_empty() {
        xdg
    } else {
        text!(home, "/.config")
    };
    for file in [text!(home, "/.gitconfig"), text!(config, "/git/config")] {
        let Ok(text) = fs::read(&file) else {
            continue;
        };
        if let Some(named) = excludes_file(&text) {
            return if named == b"~" || named.starts_with(b"~/") {
                text!(home, named.rest(1))
            } else {
                named
            };
        }
    }
    text!(config, "/git/ignore")
}
fn excludes_file(text: &[u8]) -> Option<Str> {
    for line in text.lines() {
        let Some(eq) = line.find(b"=") else {
            continue;
        };
        if line.cut(0, eq).trimmed().lower() != b"excludesfile" {
            continue;
        }
        let mut v = line.rest(eq + 1).trimmed();
        if v.starts_with(b"\"") {
            v = v.rest(1).trimmed();
        }
        if v.ends_with(b"\"") {
            v = v.cut(0, v.n() - 1).trimmed();
        }
        if !v.is_empty() && !v.has(b" ") {
            return Some(v.to_vec());
        }
    }
    None
}

fn read_rules(file: &[u8], a: &Args, tell: bool, must: bool) -> glob::Rules {
    let mut rs = glob::Rules::default();
    let say = tell && !a.no_ignore_messages && !a.no_messages;
    let text = match fs::read(file) {
        Ok(text) => text,
        Err(e) => {
            if must && say {
                io::eprint(&text!("wgrep: ", e.msg));
            }
            return rs;
        }
    };
    let mut n: Int = 0;
    for line in (if text.starts_with(b"\xef\xbb\xbf") {
        text.rest(3)
    } else {
        &text
    })
    .lines()
    {
        n += 1;
        if let Err(r) = rs.add(line, a.ignore_no_case, true) {
            if say {
                io::eprint(&text!(
                    "wgrep: ",
                    file,
                    ": line ",
                    n,
                    ": error parsing glob '",
                    line,
                    "': ",
                    r.msg
                ));
            }
        }
    }
    rs
}

// ---- ignore files

// One of the `lists` of a level
struct Used {
    level: usize,
    list: usize,
}

#[derive(Default)]
pub struct Chain {
    levels: Vec<Level>,
    used: Vec<Used>, // the lists with rules, in the order in which they are asked
    git: bool,       // whether we are in a repository
}
impl Chain {
    // Makes the levels fit a folder. Only what changed since the last one is read.
    pub fn go(&mut self, o: &Options, job: &Job, marks: &[Int], tell: bool) {
        let mut ends = vec![0];
        for i in 1..job.full.n() {
            if job.full[u(i)] == 47 {
                ends.push(i);
            }
        }
        if !job.full.is_empty() {
            ends.push(job.full.n());
        }
        let mut same = 0;
        while same < self.levels.len()
            && same < ends.len()
            && self.levels[same].dir == job.full.cut(0, ends[same])
            && self.levels[same].above == ((same as Int) < job.above)
        {
            same += 1;
        }
        while self.levels.len() > same {
            self.levels.pop();
        }
        for i in same..ends.len() {
            self.levels.push(level(
                o,
                job.full.cut(0, ends[i]),
                marks[i],
                (i as Int) < job.above,
                tell && i == ends.len() - 1,
            ));
        }
        self.git = o.a.no_git || self.levels.iter().any(|l| l.top);
        self.used.clear();
        for k in 0..if self.git { 4 } else { 2 } {
            let mut i = self.levels.len();
            while i > 0 {
                i -= 1;
                if self.levels[i].above && o.a.no_parent {
                    break;
                }
                if !self.levels[i].lists[k].is_empty() {
                    self.used.push(Used { level: i, list: k });
                }
                if k >= 2 && self.levels[i].top {
                    break;
                }
            }
        }
    }
}

fn level(o: &Options, dir: &[u8], marks: Int, above: bool, tell: bool) -> Level {
    let mut l = Level {
        dir: dir.to_vec(),
        above,
        top: marks & (DOT_GIT | GIT_FILE | JJ) != 0,
        lists: vec![],
    };
    for k in 0..3 {
        let wanted = marks >> k & 1 == 1 && !(if k < 2 { o.a.no_dot } else { o.a.no_vcs });
        l.lists.push(if wanted {
            read_rules(&text!(dir, "/", LISTS[k]), o.a, tell, false)
        } else {
            glob::Rules::default()
        });
    }
    let git = if marks & DOT_GIT != 0 {
        text!(dir, "/.git")
    } else if marks & GIT_FILE != 0 {
        common_dir(&text!(dir, "/.git"))
    } else {
        vec![]
    };
    l.lists
        .push(if git.is_empty() || o.a.no_vcs || o.a.no_exclude {
            glob::Rules::default()
        } else {
            read_rules(&text!(git, "/info/exclude"), o.a, tell, false)
        });
    l
}
// `.git` is a file in a worktree, which says where the rest is.
fn common_dir(file: &[u8]) -> Str {
    let text = fs::read(file).unwrap_or_default();
    if !text.starts_with(b"gitdir: ") {
        return vec![];
    }
    let dir = text.lines()[0].rest(8);
    let common = fs::read(&text!(dir, "/commondir")).unwrap_or_default();
    if common.is_empty() {
        return vec![];
    }
    let name = common.lines()[0];
    if name.starts_with(b".") {
        text!(dir, "/", name)
    } else {
        name.to_vec()
    }
}

fn mark_of(name: &[u8], is_dir: bool) -> Int {
    match name {
        b".rgignore" => 1,
        b".ignore" => 2,
        b".gitignore" => 4,
        b".git" => {
            if is_dir {
                DOT_GIT
            } else {
                GIT_FILE
            }
        }
        b".jj" => JJ,
        _ => 0,
    }
}

// `dir` is the folder from the root.
fn decide(o: &Options, c: &Chain, dir: &[u8], shown: &[u8], name: &[u8], is_dir: bool) -> Answer {
    if !o.globs.is_empty() {
        let d = o.globs.choose(&o.cwd, shown, name, is_dir);
        if d != Answer::None {
            return d;
        }
    }
    let by_file = by_files(o, c, dir, shown, name, is_dir);
    if by_file == Answer::Ignore || is_dir || !o.types.has_picks() {
        return by_file;
    }
    let by_type = o.types.decide(name);
    if by_type == Answer::None {
        by_file
    } else {
        by_type
    }
}

fn by_files(o: &Options, c: &Chain, dir: &[u8], shown: &[u8], name: &[u8], is_dir: bool) -> Answer {
    for used in &c.used {
        let top = c.levels[used.level].dir.n();
        // The path that is relative to that folder. Below the folder that was given, it is the end of what is shown.
        let n = dir.n() + name.n() - top;
        let rules = &c.levels[used.level].lists[used.list];
        let d = if c.levels[used.level].above {
            rules.decide(
                text!(dir, "/", name).cut(top + 1, top + 1 + n),
                name,
                is_dir,
            )
        } else {
            rules.decide(shown.rest(shown.n() - n), name, is_dir)
        };
        if d != Answer::None {
            return d;
        }
    }
    if c.git && !o.user.is_empty() {
        let d = o.user.decide(glob::relative(&o.cwd, shown), name, is_dir);
        if d != Answer::None {
            return d;
        }
    }
    let mut i = o.more.len();
    while i > 0 {
        i -= 1;
        let d = o.more[i].decide(glob::relative(&o.cwd, shown), name, is_dir);
        if d != Answer::None {
            return d;
        }
    }
    Answer::None
}

// ---- folders

fn join(dir: &[u8], name: &[u8]) -> Str {
    if dir.is_empty() {
        name.to_vec()
    } else if dir.ends_with(b"/") {
        text!(dir, name)
    } else {
        text!(dir, "/", name)
    }
}

// A folder to begin with
pub fn root(o: &Options, shown: &[u8], info: &FileInfo) -> Job {
    let real = fs::real_path(if shown.is_empty() { b"." } else { shown }).unwrap_or(b"/".to_vec());
    let mut job = Job {
        shown: shown.to_vec(),
        full: if real == b"/" { vec![] } else { real },
        depth: 0,
        above: 0,
        marks: vec![],
        ids: vec![],
    };
    if o.a.follow || o.a.one_file_system {
        job.ids = vec![info.device, info.inode];
    }
    // The folders above it
    let mut dir = vec![];
    let parts = job.full.split_by(b"/");
    if !job.full.is_empty() {
        for i in 0..parts.len() - 1 {
            if i > 0 {
                add!(dir, "/", parts[i]);
            }
            let mut marks = 0;
            for name in [".rgignore", ".ignore", ".gitignore", ".git", ".jj"] {
                if let Ok(there) = fs::info(&text!(dir, "/", name)) {
                    marks |= mark_of(name.as_bytes(), there.is_dir);
                }
            }
            job.marks.push(marks);
        }
    }
    job.above = job.marks.n();
    job
}

#[derive(Default)]
pub struct Visit {
    pub entries: Vec<DirEntry>,
    pub items: Vec<Item>,
    pub marks: Vec<Int>, // for `deeper`
    pub failed: bool,
}

// What is in a folder: first `open`, then `chain.go`, and then `choose` leaves out what is not wanted.
pub fn open(o: &Options, job: &Job) -> Visit {
    let mut out = Visit::default();
    if o.a.max_depth >= 0 && job.depth >= o.a.max_depth {
        return out;
    }
    let mut entries = match fs::entries(if job.shown.is_empty() {
        b"."
    } else {
        &job.shown
    }) {
        Ok(entries) => entries,
        Err(e) => {
            if !o.a.no_messages {
                io::eprint(&text!("wgrep: ", e.msg));
            }
            out.failed = true;
            return out;
        }
    };
    if o.a.sort == b"path" {
        entries.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let mut marks = 0;
    for e in &entries {
        if e.name.starts_with(b".") {
            marks |= mark_of(&e.name, e.is_dir);
        }
    }
    out.marks = job.marks.clone();
    out.marks.push(marks);
    out.entries = entries;
    out
}
pub fn choose(o: &Options, chain: &Chain, job: &Job, v: Visit) -> Visit {
    let mut out = Visit {
        marks: v.marks,
        failed: v.failed,
        ..Visit::default()
    };
    for e in &v.entries {
        let shown = join(&job.shown, &e.name);
        let mut is_dir = e.is_dir;
        let mut is_file = e.is_file;
        let mut device = 0;
        let mut inode = 0;
        if e.is_link {
            if !o.a.follow {
                continue;
            }
            let to = match fs::info(&shown) {
                Ok(to) => to,
                Err(x) => {
                    if !o.a.no_messages {
                        io::eprint(&text!("wgrep: ", x.msg));
                    }
                    out.failed = true;
                    continue;
                }
            };
            is_dir = to.is_dir;
            is_file = to.is_file;
            device = to.device;
            inode = to.inode;
        }
        let d = decide(o, chain, &job.full, &shown, &e.name, is_dir);
        if d == Answer::Ignore || d == Answer::None && !o.a.hidden && e.name.starts_with(b".") {
            continue;
        }
        if is_dir {
            if o.a.follow && e.is_link {
                let up = above(&job.ids, device, inode);
                if up >= 0 {
                    if !o.a.no_messages {
                        io::eprint(&text!(
                            "wgrep: File system loop found: ",
                            shown,
                            " points to an ancestor ",
                            ancestor(job, up)
                        ));
                    }
                    out.failed = true;
                    continue;
                }
            }
            if (o.a.follow || o.a.one_file_system) && inode == 0 {
                let Ok(i) = fs::info(&shown) else {
                    continue;
                };
                device = i.device;
                inode = i.inode;
            }
            if o.a.one_file_system && device != job.ids[0] {
                continue;
            }
            out.items.push(Item {
                shown,
                full: text!(job.full, "/", e.name),
                is_dir: true,
                device,
                inode,
            });
        } else if is_file {
            if o.a.max_filesize >= 0 || o.out.is_file {
                let Ok(i) = fs::info(&shown) else {
                    continue;
                };
                if o.a.max_filesize >= 0 && i.size > o.a.max_filesize
                    || o.out.is_file && i.device == o.out.device && i.inode == o.out.inode
                {
                    continue;
                }
            }
            out.items.push(Item {
                shown,
                ..Item::default()
            });
        }
    }
    out
}

fn above(ids: &[Int], device: Int, inode: Int) -> Int {
    for i in 0..ids.len() / 2 {
        if ids[i * 2] == device && ids[i * 2 + 1] == inode {
            return i as Int;
        }
    }
    -1
}
fn ancestor(job: &Job, up: Int) -> &[u8] {
    let mut p = &job.shown[..];
    for _ in 0..job.ids.n() / 2 - 1 - up {
        p = path::parent(p);
    }
    p
}

// The job for a folder that `choose` found
pub fn deeper(o: &Options, job: &Job, marks: &[Int], item: &Item) -> Job {
    let mut ids = job.ids.clone();
    if o.a.follow {
        ids.push(item.device);
        ids.push(item.inode);
    }
    Job {
        shown: item.shown.clone(),
        full: item.full.clone(),
        depth: job.depth + 1,
        above: job.above,
        marks: marks.to_vec(),
        ids,
    }
}
