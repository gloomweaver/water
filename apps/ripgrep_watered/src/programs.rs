// The other programs that `wgrep` starts: with `-z` to unpack files, and with `--pre` whatever turns a file into text. `src/programs.water`
use crate::glob::Answer;
use crate::plan::Plan;
use crate::rt::*;
use crate::wstd::path;

// The command for a file, or nothing if it is searched as it is
pub fn command(p: &Plan, path_: &[u8]) -> Vec<Str> {
    // A name such as `-x.gz` must not become a flag.
    let file = if path_.starts_with(b"-") {
        text!("./", path_)
    } else {
        path_.to_vec()
    };
    if !p.a.pre.is_empty() {
        return if p.pre_globs.is_empty()
            || p.pre_globs.choose(&p.cwd, path_, path::name(path_), false) != Answer::Ignore
        {
            vec![p.a.pre.clone(), file]
        } else {
            vec![]
        };
    }
    if !p.a.search_zip {
        return vec![];
    }
    let end = path_.split_by(b".");
    let words: &[&str] = match if end.len() > 1 {
        end[end.len() - 1]
    } else {
        b""
    } {
        b"gz" | b"tgz" => &["gzip", "-d", "-c"],
        b"bz2" | b"tbz2" => &["bzip2", "-d", "-c"],
        b"xz" | b"txz" => &["xz", "-d", "-c"],
        b"lz4" => &["lz4", "-d", "-c"],
        b"lzma" => &["xz", "--format=lzma", "-d", "-c"],
        b"br" => &["brotli", "-d", "-c"],
        b"zst" | b"zstd" => &["zstd", "-q", "-d", "-c"],
        b"Z" => &["uncompress", "-c"],
        _ => return vec![],
    };
    let mut out: Vec<Str> = words.iter().map(|w| text!(w)).collect();
    out.push(file);
    out
}

// What the program makes of the file, or None if the file is searched as it is. Its input is the file, too. All of its output is in memory at once.
pub fn text_of(p: &Plan, path: &[u8]) -> Result<Option<Output>, FsError> {
    let command = command(p, path);
    if command.is_empty() {
        return Ok(None);
    }
    let pre = !p.a.pre.is_empty();
    let input = if !pre { None } else { Some(fs::map(path)?) };
    match capture(&command, input.as_deref().unwrap_or(b"")) {
        Ok(r) => Ok(Some(r)),
        // Without the program for unpacking, the packed file is searched.
        Err(_) if !pre => Ok(None),
        Err(e) => Err(FsError {
            msg: text!(
                path,
                ": preprocessor command could not start: '",
                p.a.pre,
                " ",
                path,
                "': ",
                e.msg
            ),
        }),
    }
}
pub fn failure(p: &Plan, path: &[u8], r: &Output) -> FsError {
    let line = "-".repeat(79);
    let text = r.err.trimmed();
    let what = if !p.a.pre.is_empty() {
        text!("preprocessor command failed: '", p.a.pre, " ", path, "': ")
    } else {
        vec![]
    };
    let said = if text.is_empty() {
        text!("<stderr is empty>")
    } else {
        text!("\n", line, "\n", text, "\n", line)
    };
    FsError {
        msg: text!(path, ": ", what, said),
    }
}
