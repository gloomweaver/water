#![allow(dead_code)] // what it would take
                     // What the search needs from PCRE2, for `-P`. As in `main.water`, this program has no such engine. `src/pcre.water`
use crate::rt::*;

#[derive(Default)]
pub struct Options {
    pub no_case: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub crlf: bool,
}

pub struct Pattern {
    pub names: Vec<Str>, // of the groups. Empty for those without one.
}

#[derive(Default)]
pub struct Room;

pub struct Wrong {
    pub msg: Str,
}

pub fn version() -> Str {
    vec![]
}
pub fn compile(_pattern: &[u8], _o: Options) -> Result<Pattern, Wrong> {
    Err(Wrong {
        msg: b"PCRE2 is not available in this build of wgrep".to_vec(),
    })
}
pub fn work(_p: &Pattern) -> Room {
    Room
}
pub fn has_match(_p: &Pattern, _room: &Room, _text: &[u8]) -> Result<bool, Wrong> {
    Ok(false)
}
pub fn find(
    _p: &Pattern,
    _room: &Room,
    _text: &[u8],
    _at: Int,
    _n: Int,
) -> Result<Vec<Int>, Wrong> {
    Ok(vec![])
}
