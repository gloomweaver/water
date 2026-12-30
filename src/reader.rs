//! Section 1 of docs/syntax.md: text to a tree of atoms, groups, brackets and blocks.
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Pos { pub file: u32, pub line: u32, pub col: u32 }

#[derive(Clone, Debug)]
pub struct Error { pub code: &'static str, pub pos: Pos, pub msg: String }
pub type Res<T> = Result<T, Error>;
pub fn err<T>(code: &'static str, pos: Pos, msg: impl Into<String>) -> Res<T> {
    Err(Error { code, pos, msg: msg.into() })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Id, Num, Str, Char, Op, Dir, Parens, Brackets, Braces, Angles, Block, Group, Top }

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub pos: Pos,
    pub text: String,
    pub kids: Vec<Node>,
    /// Hygiene: 0 for source text, otherwise the macro expansion that introduced the atom.
    pub mark: u32,
}

impl Node {
    pub fn atom(kind: Kind, pos: Pos, text: &str) -> Node { Node { kind, pos, text: text.into(), kids: vec![], mark: 0 } }
    pub fn tree(kind: Kind, pos: Pos, kids: Vec<Node>) -> Node { Node { kind, pos, text: String::new(), kids, mark: 0 } }
    pub fn is_atom(&self) -> bool { matches!(self.kind, Kind::Id | Kind::Num | Kind::Str | Kind::Char | Kind::Op | Kind::Dir) }
}

impl fmt::Display for Node {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let name = match self.kind {
            Kind::Parens => "parens", Kind::Brackets => "brackets", Kind::Braces => "braces",
            Kind::Angles => "angles", Kind::Block => "block", Kind::Group => "group", Kind::Top => "top",
            _ => return f.write_str(&self.text),
        };
        write!(f, "({name}")?;
        for k in &self.kids { write!(f, " {k}")?; }
        f.write_str(")")
    }
}

pub const OPS: &[&str] = &[
    "<<=", ">>=", "..=", "->", "==", "!=", "<=", ">=", "<<", ">>", "..", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "+", "-", "*", "/", "%", "=", "<", ">", "!", "&", "|", "^", "~", ".", "?", "$", ":",
];

fn id_start(c: char) -> bool { c.is_ascii_alphabetic() || c == '_' }
fn id_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
fn bad_char(c: char) -> bool { matches!(c, '\0' | '\r' | '\u{feff}') }

/// What the reader saw, in the order of the text, for the formatter. `Colon` opens a block.
#[derive(Clone, PartialEq, Debug)]
pub enum Event { Atom(Kind, String), Open(Kind), Close(Kind), Comma, Colon, Comment(String), GroupStart, GroupEnd, BlockStart(u32), BlockEnd }

struct Reader { s: Vec<char>, i: usize, file: u32, line: u32, start: usize, indent: u32, log: Option<Vec<(Pos, Event)>> }

/// How a line group ended.
#[derive(PartialEq)]
enum End { Line, Closer }

pub fn read(src: &str, file: u32) -> Res<Node> { read_log(src, file, None).map(|r| r.0) }
/// The tree, and everything that the reader saw.
pub fn read_events(src: &str, file: u32) -> Res<(Node, Vec<(Pos, Event)>)> { read_log(src, file, Some(vec![])).map(|(n, l)| (n, l.unwrap())) }
#[allow(clippy::type_complexity)]
fn read_log(src: &str, file: u32, log: Option<Vec<(Pos, Event)>>) -> Res<(Node, Option<Vec<(Pos, Event)>>)> {
    let mut r = Reader { s: src.chars().collect(), i: 0, file, line: 1, start: 0, indent: 0, log };
    let top = Pos { file, line: 1, col: 1 };
    if !r.next_line()? { return Ok((Node::tree(Kind::Top, top, vec![]), r.log)); }
    if r.indent != 1 { return err("R006", r.pos(), "the first line must not be indented"); }
    let kids = r.lines(1, &[], false)?;
    Ok((Node::tree(Kind::Top, top, kids), r.log))
}

impl Reader {
    fn pos(&self) -> Pos { Pos { file: self.file, line: self.line, col: (self.i - self.start) as u32 + 1 } }
    fn saw(&mut self, pos: Pos, e: impl FnOnce() -> Event) { if let Some(l) = &mut self.log { l.push((pos, e())); } }
    /// Character at offset k. '\u{1}' stands for end of input; it is never valid source.
    fn at(&self, k: usize) -> char { self.s.get(self.i + k).copied().unwrap_or('\u{1}') }
    fn eof(&self) -> bool { self.i >= self.s.len() }
    fn eol(&self) -> bool { self.eof() || self.at(0) == '\n' || (self.at(0) == '\r' && self.at(1) == '\n') }
    fn starts(&self, t: &str) -> bool { t.chars().enumerate().all(|(k, c)| self.i + k < self.s.len() && self.at(k) == c) }

    fn skip_space(&mut self) -> Res<()> {
        while matches!(self.at(0), ' ' | '\t') { self.i += 1; }
        if self.at(0) == '#' && !id_start(self.at(1)) {
            let (pos, b) = (self.pos(), self.i);
            while !self.eol() {
                if bad_char(self.at(0)) { return err("R001", self.pos(), "character not allowed in a comment"); }
                self.i += 1;
            }
            let t = if self.log.is_some() { self.s[b..self.i].iter().collect() } else { String::new() };
            self.saw(pos, || Event::Comment(t));
        }
        Ok(())
    }

    /// Moves to the next line that holds a token. False at the end of the file.
    fn next_line(&mut self) -> Res<bool> {
        loop {
            self.skip_space()?;
            if !self.eol() {
                let lead = &self.s[self.start..self.i];
                if lead.iter().all(|c| matches!(c, ' ' | '\t')) {
                    if let Some(k) = lead.iter().position(|c| *c == '\t') {
                        return err("R002", Pos { file: self.file, line: self.line, col: k as u32 + 1 }, "indent with spaces, not tabs");
                    }
                }
                self.indent = (self.i - self.start) as u32 + 1;
                return Ok(true);
            }
            if self.eof() { return Ok(false); }
            self.i += if self.at(0) == '\r' { 2 } else { 1 };
            self.line += 1;
            self.start = self.i;
        }
    }

    fn lines(&mut self, col: u32, outer: &[u32], inside: bool) -> Res<Vec<Node>> {
        let start = self.pos();
        self.saw(start, || Event::BlockStart(col));
        let out = self.line_groups(col, outer, inside)?;
        self.saw(start, || Event::BlockEnd);
        Ok(out)
    }
    fn line_groups(&mut self, col: u32, outer: &[u32], inside: bool) -> Res<Vec<Node>> {
        let mut out = vec![];
        let mut open = outer.to_vec();
        open.push(col);
        loop {
            let (g, end) = self.line_group(col, &open, inside)?;
            out.push(g);
            if end == End::Closer || self.eof() { return Ok(out); }
            if inside && matches!(self.at(0), ')' | ']' | '}') { return Ok(out); }
            if self.indent < col {
                if !inside && !outer.contains(&self.indent) {
                    return err("R007", self.pos(), "this indentation matches no open block");
                }
                return Ok(out);
            }
            if self.indent > col { return err("R006", self.pos(), "unexpected indent"); }
        }
    }

    fn line_group(&mut self, col: u32, open: &[u32], inside: bool) -> Res<(Node, End)> {
        let (pos, base) = (self.pos(), self.indent);
        self.saw(pos, || Event::GroupStart);
        let mut nodes = vec![];
        let end = loop {
            self.skip_space()?;
            if self.eol() {
                if !self.next_line()? || self.indent <= col { break End::Line; }
                if inside && matches!(self.at(0), ')' | ']' | '}') { break End::Closer; }
                if !OPS.iter().any(|o| self.starts(o)) {
                    return err("R006", self.pos(), "unexpected indent; a continuation line starts with an operator");
                }
            }
            if inside && matches!(self.at(0), ')' | ']' | '}') { break End::Closer; }
            if self.at(0) == ',' { return err("R011", self.pos(), "a comma is only allowed inside brackets"); }
            if self.term(&mut nodes, base, open, inside)? {
                break if inside && matches!(self.at(0), ')' | ']' | '}') { End::Closer } else { End::Line };
            }
        };
        self.saw(pos, || Event::GroupEnd);
        Ok((Node::tree(Kind::Group, pos, nodes), end))
    }

    /// Reads one node into `nodes`. True when it was a block, which ends the group.
    fn term(&mut self, nodes: &mut Vec<Node>, base: u32, open: &[u32], inside: bool) -> Res<bool> {
        let (c, pos) = (self.at(0), self.pos());
        let node = match c {
            _ if bad_char(c) => return err("R001", pos, "character not allowed here"),
            '(' => self.bracket(Kind::Parens, ')')?,
            '[' => self.bracket(Kind::Brackets, ']')?,
            '{' => self.bracket(Kind::Braces, '}')?,
            ')' | ']' | '}' => return err("R010", pos, format!("`{c}` closes nothing")),
            '@' | ';' | '`' | '\\' => return err("R015", pos, format!("`{c}` is reserved")),
            '"' | '\'' => self.quoted(c)?,
            '0'..='9' => self.number()?,
            '#' => { self.i += 1; let w = self.word(); Node::atom(Kind::Dir, pos, &format!("#{w}")) }
            _ if id_start(c) => { let w = self.word(); Node::atom(Kind::Id, pos, &w) }
            '<' if self.i > 0 && nodes.last().is_some_and(|n: &Node| n.kind == Kind::Id) && id_char(self.s[self.i - 1])
                && (id_start(self.at(1)) || matches!(self.at(1), '(' | '[' | '$')) => self.bracket(Kind::Angles, '>')?,
            _ => {
                let Some(op) = OPS.iter().find(|o| self.starts(o)) else {
                    return err("R001", pos, format!("character {c:?} is not allowed here"));
                };
                self.i += op.len();
                if *op == ":" {
                    let k = self.log.as_ref().map_or(0, |l| l.len());
                    self.skip_space()?;
                    if self.eol() {
                        // Before a comment on the same line
                        if let Some(l) = &mut self.log { l.insert(k, (pos, Event::Colon)); }
                        if !self.next_line()? || self.indent <= base || inside && matches!(self.at(0), ')' | ']' | '}') {
                            return err("R008", pos, "`:` at the end of a line needs an indented block below it");
                        }
                        let kids = self.lines(self.indent, open, inside)?;
                        nodes.push(Node::tree(Kind::Block, pos, kids));
                        return Ok(true);
                    }
                }
                Node::atom(Kind::Op, pos, op)
            }
        };
        if node.is_atom() { self.saw(pos, || Event::Atom(node.kind, node.text.clone())); }
        nodes.push(node);
        Ok(false)
    }

    fn bracket(&mut self, kind: Kind, closer: char) -> Res<Node> {
        let pos = self.pos();
        let angle = kind == Kind::Angles;
        let unclosed = || err("R009", pos, if angle {
            "`<` after a name opens type arguments, which must close on this line; for a comparison, put spaces around `<`"
        } else { "this bracket is never closed" });
        self.i += 1;
        self.saw(pos, || Event::Open(kind));
        let (mut groups, mut nodes, mut gpos, mut base, mut ended) = (vec![], vec![], pos, 0, false);
        loop {
            self.skip_space()?;
            if self.eol() && (angle || !self.next_line()?) { return unclosed(); }
            let c = self.at(0);
            if c == closer {
                let at = self.pos();
                if !nodes.is_empty() { self.saw(at, || Event::GroupEnd); }
                self.saw(at, || Event::Close(kind));
                self.i += 1;
                if !nodes.is_empty() { groups.push(Node::tree(Kind::Group, gpos, nodes)); }
                return Ok(Node::tree(kind, pos, groups));
            }
            if c == ',' {
                if nodes.is_empty() { return err("R012", self.pos(), "nothing before this comma"); }
                groups.push(Node::tree(Kind::Group, gpos, std::mem::take(&mut nodes)));
                let at = self.pos();
                self.saw(at, || Event::GroupEnd);
                self.saw(at, || Event::Comma);
                ended = false;
                self.i += 1;
                continue;
            }
            if matches!(c, ')' | ']' | '}') {
                return if angle { unclosed() } else { err("R010", self.pos(), format!("expected `{closer}`, found `{c}`")) };
            }
            if ended { return err("R013", self.pos(), "after a block inside brackets, only `,` or the closing bracket may follow"); }
            if nodes.is_empty() { gpos = self.pos(); base = self.indent; self.saw(gpos, || Event::GroupStart); }
            if angle && c == ':' {
                let (i, col) = (self.i, self.start);
                self.i += 1;
                self.skip_space()?;
                if self.eol() { return unclosed(); }
                (self.i, self.start) = (i, col);
            }
            ended = self.term(&mut nodes, base, &[], true)?;
        }
    }

    fn word(&mut self) -> String {
        let b = self.i;
        while id_char(self.at(0)) { self.i += 1; }
        self.s[b..self.i].iter().collect()
    }

    /// Digits with single separators between them. False if there are none.
    fn digits(&mut self, ok: fn(char) -> bool) -> bool {
        if !ok(self.at(0)) { return false; }
        loop {
            while ok(self.at(0)) { self.i += 1; }
            if self.at(0) == '_' && ok(self.at(1)) { self.i += 1 } else { return true }
        }
    }

    fn number(&mut self) -> Res<Node> {
        let (pos, b) = (self.pos(), self.i);
        let dec = |c: char| c.is_ascii_digit();
        let bad = || err("R005", pos, "malformed number");
        if self.at(0) == '0' && matches!(self.at(1), 'x' | 'o' | 'b') {
            let ok: fn(char) -> bool = match self.at(1) {
                'x' => |c| c.is_ascii_hexdigit(), 'o' => |c| ('0'..='7').contains(&c), _ => |c| c == '0' || c == '1',
            };
            self.i += 2;
            if !self.digits(ok) { return bad(); }
        } else {
            if self.at(0) == '0' { self.i += 1 } else { self.digits(dec); }
            if self.at(0) == '.' && dec(self.at(1)) { self.i += 1; self.digits(dec); }
            if matches!(self.at(0), 'e' | 'E') {
                self.i += if matches!(self.at(1), '+' | '-') { 2 } else { 1 };
                if !self.digits(dec) { return bad(); }
            }
        }
        if id_char(self.at(0)) { return bad(); }
        let t: String = self.s[b..self.i].iter().collect();
        Ok(Node::atom(Kind::Num, pos, &t))
    }

    fn quoted(&mut self, q: char) -> Res<Node> {
        let (pos, b, mut n) = (self.pos(), self.i, 0);
        if self.starts("\"\"\"") { return err("R015", pos, "`\"\"\"` is reserved"); }
        self.i += 1;
        while self.at(0) != q {
            if self.eol() { return err("R003", pos, "this literal does not end on its line"); }
            if bad_char(self.at(0)) { return err("R001", self.pos(), "character not allowed here"); }
            if self.at(0) == '\\' {
                let epos = self.pos();
                match self.escape() { Some(k) => self.i += k, None => return err("R004", epos, "invalid escape") }
            } else { self.i += 1; }
            n += 1;
        }
        self.i += 1;
        if q == '\'' && n != 1 { return err("R014", pos, "a character literal holds exactly one character"); }
        let t: String = self.s[b..self.i].iter().collect();
        Ok(Node::atom(if q == '"' { Kind::Str } else { Kind::Char }, pos, &t))
    }

    /// Length of the escape at the cursor, if it is valid.
    fn escape(&self) -> Option<usize> {
        match self.at(1) {
            'n' | 'r' | 't' | '0' | '\\' | '"' | '\'' => Some(2),
            'x' if ('0'..='7').contains(&self.at(2)) && self.at(3).is_ascii_hexdigit() => Some(4),
            'u' if self.at(2) == '{' => {
                let mut k = 3;
                while self.at(k).is_ascii_hexdigit() { k += 1; }
                if k == 3 || k > 9 || self.at(k) != '}' { return None; }
                let hex: String = self.s[self.i + 3..self.i + k].iter().collect();
                char::from_u32(u32::from_str_radix(&hex, 16).ok()?).map(|_| k + 1)
            }
            _ => None,
        }
    }
}

/// The value of a string or character literal, as UTF-8.
pub fn unescape(lit: &str) -> String {
    let mut out = String::new();
    let mut it = lit[1..lit.len() - 1].chars();
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue; }
        out.push(match it.next().unwrap() {
            'n' => '\n', 'r' => '\r', 't' => '\t', '0' => '\0',
            'x' => { let h: String = it.by_ref().take(2).collect(); u8::from_str_radix(&h, 16).unwrap() as char }
            'u' => { let h: String = it.by_ref().skip(1).take_while(|c| *c != '}').collect(); char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap() }
            c => c,
        });
    }
    out
}
