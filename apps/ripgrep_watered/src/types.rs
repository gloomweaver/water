// File types, such as `rust` for `*.rs`. The list in `types.txt` is the one of ripgrep. `src/types.water`
use crate::args::{self, wrong, Wrong};
use crate::glob::{self, Answer};
use crate::rt::*;

const DEFAULT: &[u8] = include_bytes!("../../wgrep/src/types.txt");

struct Type {
    name: Str,
    globs: Vec<Str>,
}

struct Pick {
    glob: glob::Glob,
    keep: bool,
}

#[derive(Default)]
pub struct Types {
    all: Vec<Type>,
    picks: Vec<Pick>,
    keeps: bool, // whether files of no type at all are left out
}
impl Types {
    pub fn has_picks(&self) -> bool {
        !self.picks.is_empty()
    }
    fn find(&self, name: &[u8]) -> Option<usize> {
        self.all.iter().position(|t| t.name == name)
    }
    fn add(&mut self, name: &[u8], globs: Vec<Str>) {
        if self.find(name).is_none() {
            self.all.push(Type {
                name: name.to_vec(),
                globs: vec![],
            });
        }
        let Some(i) = self.find(name) else {
            return;
        };
        for g in globs {
            self.all[i].globs.push(g);
        }
    }
    fn pick(&mut self, name: &[u8], keep: bool) -> Result<(), Wrong> {
        let mut globs: Vec<Str> = vec![];
        if name == b"all" {
            for t in &self.all {
                globs.extend_from_slice(&t.globs);
            }
        } else {
            let Some(i) = self.find(name) else {
                return wrong(text!("unrecognized file type: ", name));
            };
            globs = self.all[i].globs.clone();
        }
        for g in globs {
            let made = match glob::new(&g, false, true, false) {
                Ok(made) => made,
                Err(e) => return wrong(text!("error parsing glob '", g, "': ", e.msg)),
            };
            self.picks.push(Pick { glob: made, keep });
        }
        self.keeps = self.keeps || keep;
        Ok(())
    }
    // `name:*.x` or `name:include:other,types`
    fn define(&mut self, text: &[u8]) -> Result<(), Wrong> {
        let parts = text.split_by(b":");
        let bad = || {
            wrong(text!(
                "invalid definition (format is type:glob, e.g., html:*.html)"
            ))
        };
        if parts.iter().any(|p| p.is_empty()) || parts[0] == b"all" || !letters(parts[0]) {
            return bad();
        }
        if parts.len() == 2 {
            self.add(parts[0], vec![parts[1].to_vec()]);
            return Ok(());
        }
        if parts.len() != 3 || parts[1] != b"include" {
            return bad();
        }
        let mut globs: Vec<Str> = vec![];
        for other in parts[2].split_by(b",") {
            let Some(i) = self.find(other) else {
                return bad();
            };
            globs.extend_from_slice(&self.all[i].globs);
        }
        self.add(parts[0], globs);
        Ok(())
    }

    pub fn decide(&self, name: &[u8]) -> Answer {
        let mut i = self.picks.len();
        while i > 0 {
            i -= 1;
            if self.picks[i].glob.fits(name) {
                return if self.picks[i].keep {
                    Answer::Keep
                } else {
                    Answer::Ignore
                };
            }
        }
        if self.keeps {
            Answer::Ignore
        } else {
            Answer::None
        }
    }

    pub fn show(&self) -> Str {
        let mut all: Vec<&Type> = self.all.iter().collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        let mut out = vec![];
        for t in all {
            let mut globs = t.globs.clone();
            globs.sort();
            add!(out, t.name, ": ", globs.join(&b", "[..]), "\n");
        }
        out
    }
}

fn letters(s: &[u8]) -> bool {
    s.iter()
        .all(|&c| c >= 48 && c <= 57 || c >= 65 && c <= 90 || c >= 97 && c <= 122 || c > 127)
}

pub fn new(changes: &[args::Change]) -> Result<Types, Wrong> {
    let mut t = defaults();
    for c in changes {
        match c.how {
            args::How::Clear => t.all.retain(|x| x.name != c.text),
            args::How::Add => t.define(&c.text)?,
            args::How::Select => t.pick(&c.text, true)?,
            args::How::Negate => t.pick(&c.text, false)?,
        }
    }
    Ok(t)
}
fn defaults() -> Types {
    let mut t = Types::default();
    for line in DEFAULT.lines() {
        let words = line.split_by(b" ");
        t.all.push(Type {
            name: words[0].to_vec(),
            globs: words[1..].iter().map(|w| w.to_vec()).collect(),
        });
    }
    t
}
