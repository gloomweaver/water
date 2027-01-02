// `wgrep`, translated from Water to Rust function by function. See README.md. `src/main.water`
#![allow(clippy::all)]
#[macro_use]
mod rt;
mod args;
mod encodings;
mod generate;
mod glob;
mod output;
mod pcre;
mod plan;
mod programs;
mod regex;
mod search;
mod settings;
mod types;
mod walk;
mod wstd;

use args::Wrong;
use output::{Output, Stats, SECOND};
use plan::Plan;
use regex::Work;
use rt::fs::File;
use rt::*;
use search::Search;
use std::time::Instant;
use wstd::bytes;

const PIECE: usize = 16; // how many files of a folder are given away together
const ENOUGH: Int = 64 * KB; // how much output is collected

// What all tasks share
struct Shared {
    threads: Int,
    jobs: Chan<Batch>,
    pending: AtomicInt, // batches that are not finished
    idle: AtomicInt,    // tasks that wait for a batch
    stop: AtomicInt,
    matched: AtomicInt,
    searched: AtomicInt,
    failed: AtomicInt,
    lost: AtomicInt, // The output goes nowhere.
    turn: Chan<Int>, // Who has its number may print. 1: something was printed already.
    stats: Chan<Stats>,
}

// A folder, or some files from one
#[derive(Default)]
struct Batch {
    folder: Vec<walk::Job>,
    files: Vec<Str>,
}

// What one task keeps
struct Worker {
    out: Output,
    chain: walk::Chain,
    stats: Stats,
}
fn worker(alone: bool) -> Worker {
    Worker {
        out: Output::new(alone),
        chain: walk::Chain::default(),
        stats: Stats::default(),
    }
}

fn main() {
    look_at_processor();
    let code = run().unwrap_or_else(|e| {
        io::eprint(&text!("wgrep: ", e.msg));
        2
    });
    if code != 0 {
        std::process::exit(code);
    }
}

fn run() -> Result<i32, Wrong> {
    let start = Instant::now();
    let a = settings::read_args()?;
    match a.mode {
        args::HELP => return Ok(say(&generate::short_help())),
        args::LONG_HELP => return Ok(say(&generate::long_help())),
        args::GENERATE => return Ok(say(&generate::made(&a.generate))),
        args::PCRE2_VERSION => {
            let known = pcre::version();
            let code = say(&if known.is_empty() {
                text!("PCRE2 is not available in this build of wgrep.\n")
            } else {
                text!(known, "\n")
            });
            return Ok(code.max(known.is_empty() as i32));
        }
        args::VERSION => return Ok(say(&text!(generate::NAME, " ", generate::VERSION, "\n"))),
        args::LIST_TYPES => return Ok(say(&types::new(&a.types)?.show())),
        _ => (),
    }
    let p = settings::settle(a)?;
    let o = walk::options(&p.a, &p.cwd, fs::stream(1))?;
    if !p.possible {
        return Ok(1);
    }
    let a = &p.a;
    let threads = if a.threads > 0 {
        a.threads
    } else {
        min(env::cores(), 12)
    };
    let tasks = if !a.sort.is_empty() || p.one {
        1
    } else {
        threads
    };
    let sh = Shared {
        threads,
        jobs: Chan::new(256),
        pending: AtomicInt::new(0),
        idle: AtomicInt::new(0),
        stop: AtomicInt::new(0),
        matched: AtomicInt::new(0),
        searched: AtomicInt::new(0),
        failed: AtomicInt::new(0),
        lost: AtomicInt::new(0),
        turn: Chan::new(1),
        stats: Chan::new(tasks + 1),
    };
    let _ = sh.turn.send(0);
    if !a.sort.is_empty() && (a.sort != b"path" || a.reverse) {
        sorted(&p, &o, &sh);
    } else if tasks == 1 {
        let mut me = worker(true);
        let mut w = p.re.work();
        let mut buf = vec![]; // what is read from the files, one after the other
        in_order(&p, &o, &sh, &mut me, &mut w, &mut buf);
        finish(&p, &sh, &mut me);
    } else {
        at_once(&p, &o, &sh, tasks);
    }
    if p.bare && p.mode < args::LIST_FILES && sh.searched.load() == 0 {
        sh.failed.store(1);
        if !a.no_messages {
            io::eprint(b"wgrep: No files were searched, which means wgrep probably applied a filter you didn't expect.\nRunning with --debug will show why files are being skipped.");
        }
    }
    let mut end = vec![];
    if p.stats() {
        let mut all = Stats::default();
        while let Some(s) = sh.stats.try_recv() {
            all.add(&s);
        }
        end = summary(&p, &all, start.elapsed().as_nanos() as Int);
    }
    if sh.lost.load() == 0 && say(&end) != 0 {
        sh.failed.store(1);
    }
    let matched = sh.matched.load() == 1;
    Ok(if matched && (a.quiet || sh.failed.load() == 0) {
        0
    } else if sh.failed.load() == 1 {
        2
    } else {
        1
    })
}

fn say(text: &[u8]) -> i32 {
    match io::write(text) {
        Err(e) if lost(&e) => 2,
        _ => 0,
    }
}

// ---- the order

fn in_order(
    p: &Plan,
    o: &walk::Options,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    buf: &mut Str,
) {
    for path in &p.paths {
        if let Some(job) = begin(p, o, sh, me, w, buf, path) {
            folder(p, o, sh, me, w, buf, &job);
        }
        if sh.stop.load() == 1 {
            return;
        }
    }
}
fn folder(
    p: &Plan,
    o: &walk::Options,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    buf: &mut Str,
    job: &walk::Job,
) {
    let all = walk::open(o, job);
    if !all.entries.is_empty() {
        me.chain.go(o, job, &all.marks, true);
    }
    let v = walk::choose(o, &me.chain, job, all);
    if v.failed {
        sh.failed.store(1);
    }
    for i in &v.items {
        if i.is_dir {
            folder(p, o, sh, me, w, buf, &walk::deeper(o, job, &v.marks, i));
        } else {
            one(p, sh, me, w, buf, &i.shown, false);
        }
        if sh.stop.load() == 1 {
            return;
        }
    }
}

struct Dated {
    path: Str,
    named: bool,
    key: Str,
}
// All files have to be known before the first is searched.
fn sorted(p: &Plan, o: &walk::Options, sh: &Shared) {
    let mut chain = walk::Chain::default();
    let mut all: Vec<Dated> = vec![];
    for path in &p.paths {
        let info = fs::info(path);
        match info {
            Ok(info) if info.is_dir => {
                let mut left = vec![walk::root(o, if p.bare { b"" } else { path }, &info)];
                while let Some(job) = left.pop() {
                    let v = walk::open(o, &job);
                    if !v.entries.is_empty() {
                        chain.go(o, &job, &v.marks, true);
                    }
                    let v = walk::choose(o, &chain, &job, v);
                    if v.failed {
                        sh.failed.store(1);
                    }
                    for i in v.items {
                        if i.is_dir {
                            left.push(walk::deeper(o, &job, &v.marks, &i));
                        } else {
                            all.push(Dated {
                                key: key(&o.a.sort, &i.shown),
                                path: i.shown,
                                named: false,
                            });
                        }
                    }
                }
            }
            _ => all.push(Dated {
                path: path.clone(),
                named: true,
                key: key(&o.a.sort, path),
            }),
        }
    }
    all.sort_by(|x, y| {
        if o.a.reverse {
            y.key.cmp(&x.key)
        } else {
            x.key.cmp(&y.key)
        }
    });
    let mut me = worker(true);
    let mut w = p.re.work();
    let mut buf = vec![]; // what is read from the files, one after the other
    for d in &all {
        one(p, sh, &mut me, &mut w, &mut buf, &d.path, d.named);
        if sh.stop.load() == 1 {
            break;
        }
    }
    finish(p, sh, &mut me);
}
fn key(by: &[u8], path: &[u8]) -> Str {
    if by == b"path" {
        return path.replaced(b"/", b"\0");
    }
    let Ok(i) = fs::info(path) else {
        return vec![];
    };
    let n = str(if by == b"modified" {
        i.modified
    } else if by == b"accessed" {
        i.accessed
    } else {
        i.created
    });
    text!("0".repeat(20 - n.len()), n)
}

fn at_once(p: &Plan, o: &walk::Options, sh: &Shared, tasks: Int) {
    let mut me = worker(false);
    let mut w = p.re.work();
    let mut buf = vec![]; // what is read from the files, one after the other
    let mut first: Vec<Batch> = vec![];
    for path in &p.paths {
        if let Some(job) = begin(p, o, sh, &mut me, &mut w, &mut buf, path) {
            first.push(Batch {
                folder: vec![job],
                files: vec![],
            });
        }
        if sh.stop.load() == 1 {
            break;
        }
    }
    finish(p, sh, &mut me);
    if first.is_empty() || sh.stop.load() == 1 {
        return;
    }
    sh.pending.store(first.n());
    std::thread::scope(|scope| {
        for _ in 0..tasks {
            // The first task gets them all.
            let mine = std::mem::take(&mut first);
            scope.spawn(|| work(p, o, sh, mine));
        }
    });
}

// One of the tasks: does what is in its own list, and gives away from it while others have nothing to do.
fn work(p: &Plan, o: &walk::Options, sh: &Shared, mine: Vec<Batch>) {
    let mut me = worker(false);
    let mut w = p.re.work();
    let mut buf = vec![]; // what is read from the files, one after the other
    let mut list = mine;
    loop {
        while list.len() > 1 && sh.idle.load() > 0 {
            // The first one is the largest, because it is nearest to the top.
            let b = std::mem::take(&mut list[0]);
            if let Err(b) = sh.jobs.try_send(b) {
                list[0] = b;
                break;
            }
            let Some(last) = list.pop() else {
                break;
            };
            list[0] = last;
        }
        let Some(next) = list.pop().or_else(|| wait(sh)) else {
            break;
        };
        if sh.stop.load() == 0 {
            for path in &next.files {
                one(p, sh, &mut me, &mut w, &mut buf, path, false);
            }
            for job in &next.folder {
                let all = walk::open(o, job);
                if !all.entries.is_empty() {
                    me.chain.go(o, job, &all.marks, true);
                }
                let v = walk::choose(o, &me.chain, job, all);
                if v.failed {
                    sh.failed.store(1);
                }
                for i in &v.items {
                    if i.is_dir {
                        give(
                            sh,
                            &mut list,
                            Batch {
                                folder: vec![walk::deeper(o, job, &v.marks, i)],
                                files: vec![],
                            },
                        );
                    }
                }
                // Those that nobody else has time for are done here.
                let mut files: Vec<Str> = vec![];
                for i in v.items {
                    if i.is_dir {
                        continue;
                    }
                    if sh.idle.load() == 0 {
                        one(p, sh, &mut me, &mut w, &mut buf, &i.shown, false);
                        continue;
                    }
                    files.push(i.shown);
                    if files.len() == PIECE {
                        give(
                            sh,
                            &mut list,
                            Batch {
                                folder: vec![],
                                files,
                            },
                        );
                        files = vec![];
                    }
                }
                for path in &files {
                    one(p, sh, &mut me, &mut w, &mut buf, path, false);
                }
            }
        }
        if sh.pending.sub(1) == 1 {
            sh.jobs.close();
        }
    }
    finish(p, sh, &mut me);
}
fn give(sh: &Shared, list: &mut Vec<Batch>, b: Batch) {
    sh.pending.add(1);
    let mut b = b;
    if sh.idle.load() > 0 {
        match sh.jobs.try_send(b) {
            Ok(()) => return,
            Err(back) => b = back,
        }
    }
    list.push(b);
}
fn wait(sh: &Shared) -> Option<Batch> {
    sh.idle.add(1);
    let next = sh.jobs.recv();
    sh.idle.sub(1);
    next
}
// Writes only once, because every write takes the value away from the other tasks.
fn mark(flag: &AtomicInt) {
    if flag.load() == 0 {
        flag.store(1);
    }
}

// ---- files

// Searches a path from the command line, or returns the folder it is.
fn begin(
    p: &Plan,
    o: &walk::Options,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    buf: &mut Str,
    path: &[u8],
) -> Option<walk::Job> {
    if path != b"-" {
        let info = match fs::info(path) {
            Ok(info) => info,
            Err(e) => {
                sh.failed.store(1);
                if !p.a.no_messages {
                    io::eprint(&text!("wgrep: ", e.msg));
                }
                return None;
            }
        };
        if info.is_dir {
            return Some(walk::root(o, if p.bare { b"" } else { path }, &info));
        }
    }
    one(p, sh, me, w, buf, path, true);
    None
}

fn one(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    buf: &mut Str,
    path: &[u8],
    named: bool,
) {
    let shown = if path == b"-" {
        text!("<stdin>")
    } else if !p.a.path_separator.is_empty() {
        path.replaced(b"/", &p.a.path_separator)
    } else {
        path.to_vec()
    };
    let url = if p.link.is_empty() || path == b"-" {
        vec![]
    } else {
        p.link.replaced(
            b"{path}",
            &encoded(&fs::real_path(path).unwrap_or_default()),
        )
    };
    if p.mode == args::LIST_FILES {
        mark(&sh.matched);
        if p.a.quiet {
            sh.stop.store(1);
            return;
        }
        me.out.begin(shown, url);
        me.out.line_for(p, -1);
        if me.out.text.n() > ENOUGH {
            me.stats.printed += flush(p, sh, &mut me.out);
        }
        return;
    }
    mark(&sh.searched);
    let start = if p.stats() {
        Some(Instant::now())
    } else {
        None
    };
    me.out.begin(shown, url);
    let found = match opened(p, sh, me, w, buf, path, named) {
        Ok(found) => found,
        Err(e) => {
            sh.failed.store(1);
            if !p.a.no_messages {
                io::eprint(&text!("wgrep: ", e.msg));
            }
            return;
        }
    };
    if !w.failed.is_empty() {
        sh.failed.store(1);
        if !p.a.no_messages {
            io::eprint(&text!("wgrep: ", path, ": ", w.failed));
        }
        w.failed = vec![];
        return;
    }
    if found {
        mark(&sh.matched);
        if p.quit_early {
            sh.stop.store(1);
        }
    }
    if let Some(start) = start {
        me.out.stats.time = start.elapsed().as_nanos() as Int;
        if p.mode == args::JSON && !p.a.quiet {
            let zero = me.out.zero;
            me.out.json_end(zero);
        }
        me.stats.add(&me.out.stats);
    }
    if me.out.text.n() > ENOUGH || p.a.line_buffered || p.heading {
        me.stats.printed += flush(p, sh, &mut me.out);
    }
}

fn opened(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    buf: &mut Str,
    path: &[u8],
    named: bool,
) -> Result<bool, FsError> {
    if path == b"-" {
        return file(
            p,
            sh,
            me,
            w,
            buf,
            &mut Source {
                file: None,
                text: None,
                at: 0,
            },
            named,
        );
    }
    if p.a.search_zip || !p.a.pre.is_empty() {
        if let Some(r) = programs::text_of(p, path)? {
            let had = me.out.text.len();
            let mut from = Source {
                file: None,
                text: Some(&r.out),
                at: 0,
            };
            let hit = file(p, sh, me, w, buf, &mut from, named)?;
            // Nobody would know of a mistake that comes after all that was wanted.
            if r.code == 0 || from.at < r.out.n() {
                return Ok(hit);
            }
            if p.mode != args::STANDARD && p.mode != args::JSON {
                me.out.text.truncate(had); // a number that is wrong
            }
            return Err(programs::failure(p, path, &r));
        }
    }
    if p.map && !named && read_whole(path, buf)? {
        return Ok(mapped(p, sh, me, w, buf, named));
    }
    if p.map && !(p.split && sh.threads > 1 && fs::info(path)?.size >= SPLIT) {
        let text = fs::map(path)?;
        return Ok(mapped(p, sh, me, w, &text, named));
    }
    let f = fs::open(path)?;
    file(
        p,
        sh,
        me,
        w,
        buf,
        &mut Source {
            file: Some(&f),
            text: None,
            at: 0,
        },
        named,
    )
}
// Reads a file of a folder if it is not large, and returns whether that is all of it. Giving a file to the memory and taking it away again takes
// longer than reading it, above all with several tasks, which have to wait for each other there.
fn read_whole(path: &[u8], buf: &mut Str) -> Result<bool, FsError> {
    let f = fs::open(path)?;
    let mut n = fs::read_next(&f, buf, buf.n(), READ)?;
    while n != 0 && buf.n() < WHOLE {
        n = fs::read_next(&f, buf, 0, buf.n())?;
    }
    Ok(n == 0)
}
fn mapped(p: &Plan, sh: &Shared, me: &mut Worker, w: &mut Work, text: &[u8], named: bool) -> bool {
    if encodings::is_coded(&p.a.encoding, text) {
        return search::all_of(
            p,
            w,
            &mut me.out,
            &encodings::decoded(&p.a.encoding, text),
            named,
        );
    }
    if p.multi {
        return search::all_of(p, w, &mut me.out, text, named);
    }
    let mut s = search::start(p, named);
    let zero = s.zero_in(&mut me.out, text.cut(0, min(search::PART, text.n())), 0);
    let from = if zero.is_some() && s.quit {
        text.n()
    } else {
        0
    };
    go_on(p, sh, me, w, &mut s, text, from)
}
// Searches what follows `from`, in steps, so that what was found can be printed in between.
fn go_on(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    s: &mut Search,
    text: &[u8],
    from: Int,
) -> bool {
    let mut end = from;
    while end < text.n() {
        end = next_end(p, text, end);
        if !s.step(p, w, &mut me.out, text.cut(0, end)) {
            break;
        }
        if me.out.alone && me.out.text.n() > ENOUGH {
            print_part(p, sh, me);
            if sh.stop.load() == 1 {
                break;
            }
        }
    }
    search::finish(p, &mut me.out, s)
}
// These four lines are at three places in Water.
fn print_part(p: &Plan, sh: &Shared, me: &mut Worker) {
    me.out.gone += me.out.text.n() - me.out.start;
    me.stats.printed += flush(p, sh, &mut me.out);
    me.out.start = 0;
}
fn next_end(p: &Plan, text: &[u8], from: Int) -> Int {
    let next = min(text.n(), from + WHOLE);
    match bytes::find(text.rest(next), p.term) {
        Some(more) => next + more + 1,
        None => text.n(),
    }
}

// ---- one file for several tasks, with `--split-files`

const SPLIT: Int = 4 * MB; // Smaller files are not worth it.

const STEP: Int = 960 * KB; // how far apart the parts begin
const READ: Int = MB; // Mostly enough for a part with the rest of its last line.

// The lines of a file that begin in one of its steps
struct Part {
    n: Int,
    // The number of its first line comes from the task that has the part before, and that of the next part goes to the task that has it.
    first: Chan<Int>,
    next: Chan<Int>,
}
struct Done {
    n: Int,
    lines: Result<Lines, FsError>,
    s: Search,
    out: Output,
    more: bool,
}
// Where they are in the text that was read, which begins at `base`
#[derive(Clone, Copy, Default)]
struct Lines {
    base: Int,
    from: Int,
    to: Int,
}

// Searches a large file with several tasks. None if that is not possible, and then nothing has happened.
fn in_parts(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    f: &File,
    start: &[u8],
    named: bool,
) -> Result<Option<bool>, FsError> {
    let info = fs::info(&f.path)?;
    if !info.is_file || info.size < SPLIT {
        return Ok(None);
    }
    let mut s = search::start(p, named);
    if bytes::find(start, 0).is_some() && !p.a.as_text {
        return Ok(None);
    }
    // With a zero, it matters how the file is read.
    if !p.map && !p.a.as_text && has_zero(sh, f, info.size)? {
        return Ok(None);
    }
    let end = split(p, sh, me, &mut s, f, info.size, named)?;
    if end == info.size {
        return Ok(Some(search::finish(p, &mut me.out, &s)));
    }
    // After a zero, the rest is for one task.
    Ok(Some(go_on(p, sh, me, w, &mut s, &fs::map(&f.path)?, end)))
}
// Whether a file may have one more task, when it has `n`. In a folder, the others have files of their own until they are idle, and each of those
// helps with one file only, until `give_back`.
fn one_more(sh: &Shared, n: Int) -> bool {
    if sh.pending.load() == 0 || n == 0 {
        return n < sh.threads;
    }
    if sh.idle.sub(1) > 0 {
        return true;
    }
    sh.idle.add(1);
    false
}
fn give_back(sh: &Shared, n: Int) {
    if sh.pending.load() > 0 && n > 1 {
        sh.idle.add(n - 1);
    }
}

fn has_zero(sh: &Shared, f: &File, size: Int) -> Result<bool, FsError> {
    let next = AtomicInt::new(0);
    std::thread::scope(|scope| {
        let mut all = vec![];
        while all.n() * READ < size && one_more(sh, all.n()) {
            all.push(scope.spawn(|| zero_in(f, size, &next)));
        }
        let n = all.n();
        let mut found = Ok(false);
        for t in all {
            let r = t.join().unwrap();
            if !matches!(r, Ok(false)) {
                found = r;
            }
        }
        give_back(sh, n);
        found
    })
}
fn zero_in(f: &File, size: Int, next: &AtomicInt) -> Result<bool, FsError> {
    let mut text = vec![];
    loop {
        let at = next.add(READ);
        if at >= size || fs::read_at(f, &mut text, at, READ)? == 0 {
            return Ok(false);
        }
        if bytes::find(&text, 0).is_some() {
            next.store(size);
            return Ok(true);
        }
    }
}

// Searches a file from its start with several tasks, and puts together what they find. Returns how far it got, which is the whole size if nothing is left to do.
fn split(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    s: &mut Search,
    f: &File,
    size: Int,
    named: bool,
) -> Result<Int, FsError> {
    let ahead = 2 * sh.threads; // how many parts there are at a time, so that not all of the output is in memory
    let parts: &Chan<Part> = &Chan::new(ahead);
    let done: &Chan<Done> = &Chan::new(ahead);
    let shown = &me.out.path.clone();
    let url = &me.out.url.clone();
    let over = &AtomicInt::new(0);
    let count = (size + STEP - 1) / STEP;
    let mut early: Vec<Done> = vec![]; // parts for which one before is missing
    let mut number = Chan::new(1);
    let _ = number.send(1);
    let mut given = 0;
    let mut taken = 0;
    let mut end = 0;
    let mut tasks = 0;
    let mut failed = None;
    std::thread::scope(|scope| {
        loop {
            while tasks < count && one_more(sh, tasks) {
                scope.spawn(move || search_parts(p, f, size, shown, url, named, parts, done, over));
                tasks += 1;
            }
            while given < min(count, taken + ahead) && over.load() == 0 {
                let next = Chan::new(1);
                let _ = parts.send(Part {
                    n: given,
                    first: number,
                    next: next.clone(),
                });
                number = next;
                given += 1;
            }
            if taken == given {
                break;
            }
            let Some(new) = done.recv() else {
                break;
            };
            early.push(new);
            while let Some(i) = early.iter().position(|d| d.n == taken) {
                let last = early.len() - 1;
                early.swap(i, last);
                let Some(d) = early.pop() else {
                    break;
                };
                taken += 1;
                if over.load() == 1 {
                    continue;
                }
                let l = match d.lines {
                    Ok(l) => l,
                    Err(e) => {
                        failed = Some(e);
                        over.store(1);
                        continue;
                    }
                };
                // None begin there if a line is that long.
                if l.from == l.to {
                    continue;
                }
                me.out.join(p, &d.out);
                s.join(&d.s, l.base + l.from);
                end = if d.more { l.base + l.to } else { size };
                if me.out.alone && me.out.text.n() > ENOUGH {
                    print_part(p, sh, me);
                }
                if !d.more || s.zero >= 0 || sh.stop.load() == 1 {
                    over.store(1);
                }
            }
        }
        parts.close();
    });
    give_back(sh, tasks);
    if let Some(failed) = failed {
        return Err(failed);
    }
    // Without a zero, nothing is left, also if the file became shorter in the meantime.
    Ok(if s.zero >= 0 && sh.stop.load() == 0 {
        end
    } else {
        size
    })
}
fn search_parts(
    p: &Plan,
    f: &File,
    size: Int,
    shown: &[u8],
    url: &[u8],
    named: bool,
    parts: &Chan<Part>,
    done: &Chan<Done>,
    over: &AtomicInt,
) {
    let mut w = p.re.work();
    let mut text = vec![]; // Its memory is used for one part after the other.
    while let Some(part) = parts.recv() {
        let lines = if over.load() == 0 {
            read_lines(p, f, size, part.n * STEP, &mut text)
        } else {
            Ok(Lines::default())
        };
        let l = if let Ok(lines) = &lines {
            *lines
        } else {
            Lines::default()
        };
        let piece = text.cut(l.from, l.to);
        let mut s = search::start(p, named);
        let mut next = 1;
        if p.numbers {
            let n = bytes::count(piece, p.term);
            s.number = part.first.recv().unwrap_or(1);
            next = s.number + n;
            let _ = part.next.send(next);
        }
        s.base = l.base + l.from;
        let mut out = Output::new(false);
        (out.path, out.url, out.fresh, out.begun) = (shown.to_vec(), url.to_vec(), false, true);
        let more = piece.is_empty() || over.load() == 0 && s.step(p, &mut w, &mut out, piece);
        s.number = next;
        let _ = done.send(Done {
            n: part.n,
            lines,
            s,
            out,
            more,
        });
    }
}
// Reads the lines that begin in the step at `at`, the last one to its end.
fn read_lines(p: &Plan, f: &File, size: Int, at: Int, text: &mut Str) -> Result<Lines, FsError> {
    let base = max(0, at - 1); // A line begins at `at` if one ends right before it.
    let to = min(size, at + STEP);
    fs::read_at(f, text, base, READ)?;
    let from = if at == 0 {
        0
    } else {
        line_after(p, text, 0).unwrap_or(text.n())
    };
    if from >= to - base {
        return Ok(Lines::default());
    }
    if to == size {
        return Ok(Lines {
            base,
            from,
            to: min(size - base, text.n()),
        });
    }
    let mut looked = min(text.n(), to - base - 1);
    loop {
        if let Some(end) = line_after(p, text, looked) {
            return Ok(Lines {
                base,
                from,
                to: end,
            });
        }
        looked = text.n();
        let mut more = vec![];
        if looked >= size - base || fs::read_at(f, &mut more, base + looked, READ)? == 0 {
            return Ok(Lines {
                base,
                from,
                to: looked,
            });
        }
        add!(*text, more);
    }
}
// Where the line begins that follows the first line end from `at` on
fn line_after(p: &Plan, text: &[u8], at: Int) -> Option<Int> {
    bytes::find(text.rest(at), p.term).map(|i| at + i + 1)
}

// Searches a file, or the input, usually part by part.
fn file(
    p: &Plan,
    sh: &Shared,
    me: &mut Worker,
    w: &mut Work,
    text: &mut Str,
    f: &mut Source,
    named: bool,
) -> Result<bool, FsError> {
    let mut rest: Str = vec![]; // what was read already
    let all = text.n();
    let mut last = more(text, f, all, search::PART)? == 0;
    let coded = encodings::is_coded(&p.a.encoding, text);
    if p.multi || coded {
        while !last {
            last = more(text, f, 0, MB)? == 0;
        }
        if !coded {
            return Ok(search::all_of(p, w, &mut me.out, text, named));
        }
        return Ok(search::all_of(
            p,
            w,
            &mut me.out,
            &encodings::decoded(&p.a.encoding, text),
            named,
        ));
    }
    if let Some(large) = f.file {
        if p.split && sh.threads > 1 && text.n() == search::PART {
            if let Some(hit) = in_parts(p, sh, me, w, large, text, named)? {
                return Ok(hit);
            }
        }
        // A small file is searched as a whole.
        if !last && text.n() < search::PART {
            let max = search::PART - text.n();
            last = more(text, f, 0, max)? == 0;
        }
    }
    let mut s = search::start(p, named);
    let zero = if s.quit || s.convert {
        bytes::find(text.cut(0, min(search::PART, text.n())), 0)
    } else {
        None
    };
    let mut known = text.n(); // up to where zeros were looked for
    if f.file.is_some()
        && !last
        && s.parts
        && max(p.before, p.after) == 0
        && !p.quit_early
        && p.mode != args::FILES_WITH
        && p.mode != args::FILES_WITHOUT
        && zero.is_none()
    {
        // Also a larger one, as long as there is no zero in it: where that is found depends on the parts, as do the lines
        // between two groups with context.
        let n = text.n();
        while !last && text.n() < WHOLE {
            let max = WHOLE - text.n();
            last = more(text, f, 0, max)? == 0;
        }
        if s.quit || s.convert {
            if bytes::find(text.rest(n), 0).is_some() {
                rest = text.rest(n).to_vec();
                text.truncate(u(n));
                last = false;
            }
        }
        known = text.n();
    }
    if s.parts && text.n() > 3 {
        // `rg` reads the first three bytes alone, because they could be the mark of an encoding. So it finds what is in them before a zero.
        if let (Some(i), Some(_), None) = (
            bytes::rfind(text.cut(0, 3), p.term),
            zero,
            bytes::find(text.cut(0, 3), 0),
        ) {
            if !s.step(p, w, &mut me.out, text.cut(0, i + 1)) {
                return Ok(search::finish(p, &mut me.out, &s));
            }
        }
    }
    if let Some(zero) = zero {
        s.zero_in(&mut me.out, text.cut(0, zero + 1), 0);
    }
    let mut new = 0; // where the part that was just read starts
    let mut size = search::PART;
    loop {
        let mut end = text.n();
        let zero = if s.parts && end > known {
            s.zero_in(&mut me.out, text.cut(new, end), new)
        } else {
            zero
        };
        known = 0;
        if zero.is_some() && s.quit {
            break;
        }
        if s.parts && s.convert && s.zero >= 0 {
            *text = text.replaced(b"\0", b"\n");
        }
        if !last {
            end = new + 1 + bytes::rfind(text.cut(new, end), p.term).unwrap_or(-1 - new);
        }
        let mut keep = 0;
        if end > 0 {
            if !s.step(p, w, &mut me.out, text.cut(0, end)) || last {
                break;
            }
            keep = s.roll(p, text.cut(0, end));
            if me.out.alone && me.out.text.n() > ENOUGH {
                print_part(p, sh, me);
                if sh.stop.load() == 1 {
                    break;
                }
            }
        } else if last {
            break;
        }
        new = text.n() - keep;
        while new >= size {
            size *= 2;
        }
        if !rest.is_empty() {
            let n = min(rest.n(), size - new);
            *text = text!(text.rest(keep), rest.cut(0, n));
            rest = rest.rest(n).to_vec();
        } else {
            last = more(text, f, keep, size - new)? == 0;
        }
    }
    Ok(search::finish(p, &mut me.out, &s))
}
// How much of a file is read before the search begins
const WHOLE: Int = MB;
// An open file, a text that is there already, or the input
struct Source<'a> {
    file: Option<&'a File>,
    text: Option<&'a [u8]>,
    at: Int, // how much of the text was used
}
// Keeps the text from `keep` on, and reads up to `max` bytes more.
fn more(text: &mut Str, f: &mut Source, keep: Int, max: Int) -> Result<Int, FsError> {
    if let Some(file) = f.file {
        return fs::read_next(file, text, keep, max);
    }
    let read;
    let new = match f.text {
        Some(all) => all.cut(f.at, min(all.n(), f.at + max)),
        None => {
            read = io::read(max)?;
            &read[..]
        }
    };
    f.at += new.n();
    *text = text!(text.rest(keep), new);
    Ok(new.n())
}

// Returns how much it printed between this text and an earlier one.
fn flush(p: &Plan, sh: &Shared, out: &mut Output) -> Int {
    if out.text.is_empty() {
        return 0;
    }
    let Some(before) = sh.turn.recv() else {
        return 0;
    };
    let sep = match &p.between {
        Some(between) if before == 1 && out.leads => text!(between, p.eol),
        _ => vec![],
    };
    let r = io::write(&text!(sep, out.text));
    out.text = vec![];
    out.leads = false;
    if let Err(e) = r {
        sh.stop.store(1);
        sh.lost.store(1);
        if lost(&e) {
            sh.failed.store(1);
        }
        sh.turn.close(); // Nobody else tries.
    } else {
        let _ = sh.turn.send(1);
    }
    if out.alone {
        sep.n()
    } else {
        0
    }
}
// Says why the output could not be written, unless nobody reads it any more, which is no mistake.
fn lost(e: &FsError) -> bool {
    if e.msg.ends_with(b"Broken pipe") {
        return false;
    }
    io::eprint(&text!("wgrep: ", e.msg));
    true
}
fn finish(p: &Plan, sh: &Shared, me: &mut Worker) {
    me.stats.printed += flush(p, sh, &mut me.out);
    if p.stats() && me.stats.files > 0 {
        let _ = sh.stats.try_send(std::mem::take(&mut me.stats));
    }
}

fn encoded(path: &[u8]) -> Str {
    let mut out = vec![];
    for i in 0..path.n() {
        let c = path[u(i)];
        if output::is_name(c) || c >= 128 || b"/:-.~".has(&[c]) {
            add!(out, path.cut(i, i + 1));
        } else {
            let n = c as usize;
            add!(out, "%", [HEX[n / 16], HEX[n % 16]][..]);
        }
    }
    out
}
const HEX: &[u8] = b"0123456789ABCDEF";

fn summary(p: &Plan, s: &Stats, total: Int) -> Str {
    let t = output::seconds(s.time);
    let all = output::seconds(total);
    if p.mode == args::JSON {
        return text!(
            "{\"data\":{\"elapsed_total\":{\"human\":\"",
            all,
            "s\",\"nanos\":",
            total % SECOND,
            ",\"secs\":",
            total / SECOND,
            "},\"stats\":{\"bytes_printed\":",
            s.printed,
            ",\"bytes_searched\":",
            s.searched,
            ",\"elapsed\":{\"human\":\"",
            t,
            "s\",\"nanos\":",
            s.time % SECOND,
            ",\"secs\":",
            s.time / SECOND,
            "},\"matched_lines\":",
            s.lines,
            ",\"matches\":",
            s.matches,
            ",\"searches\":",
            s.files,
            ",\"searches_with_match\":",
            s.found,
            "}},\"type\":\"summary\"}\n"
        );
    }
    text!(
        "\n",
        s.matches,
        " matches\n",
        s.lines,
        " matched lines\n",
        s.found,
        " files contained matches\n",
        s.files,
        " files searched\n",
        s.printed,
        " bytes printed\n",
        s.searched,
        " bytes searched\n",
        t,
        " seconds spent searching\n",
        all,
        " seconds total\n"
    )
}
