//! `water fmt`: indentation, spaces and blank lines. It never joins or splits lines, because the tree does not say where a
//! macro's author wants them.
use crate::reader::{err, read_events, Event, Kind, Pos, Res, OPS};

/// Reserved words after which an operand follows.
const WORDS: &[&str] = &["and", "arena", "as", "cap", "const", "else", "for", "if", "import", "in", "inout", "let", "macro", "match", "not", "or", "return", "sink", "struct", "test", "type", "var", "while", "with"];

/// The last thing on the output line, as far as spacing depends on it.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    /// Nothing, an opening bracket, `.`, `$` or a prefix operator: no space follows.
    Tight,
    /// `1.`, which a digit would turn into another number.
    NumDot,
    /// A binary operator, `:`, a comma or a reserved word: a space follows.
    Loose,
    /// A name, or a word like `fn` that a bracket follows directly.
    Name,
    /// A closing bracket or `?`.
    Closer,
    Text,
    Number,
}

enum Frame { Block { col: u32, indent: usize }, Group { indent: usize, begun: bool }, Bracket { indent: usize } }

struct Out { text: String, stack: Vec<Frame>, indent: usize, line: u32, last: Last, opener: bool, dot: bool, op: String, comments: Vec<(Pos, String, Vec<(u32, usize)>)> }

pub fn format(src: &str, file: u32) -> Res<String> {
    let (tree, events) = read_events(src, file)?;
    let mut o = Out { text: String::new(), stack: vec![], indent: 0, line: 0, last: Last::Tight, opener: true, dot: false, op: String::new(), comments: vec![] };
    for (pos, e) in &events { o.event(*pos, e); }
    o.flush(None, 0, false);
    if !o.text.is_empty() { o.text.push('\n'); }
    // The formatter must never change what a program means.
    let same = read_events(&o.text, file).is_ok_and(|(t, l)| t.to_string() == tree.to_string() && comments(&l).eq(comments(&events)));
    if !same { return err("F001", Pos { file, line: 1, col: 1 }, "the formatter would change what this file means, so it left the file alone; please report this"); }
    Ok(o.text)
}
fn comments(l: &[(Pos, Event)]) -> impl Iterator<Item = &str> { l.iter().filter_map(|e| if let Event::Comment(c) = &e.1 { Some(c.trim_end()) } else { None }) }

impl Out {
    fn event(&mut self, pos: Pos, e: &Event) {
        match e {
            Event::BlockStart(col) => {
                let indent = match self.stack.last() { Some(Frame::Group { indent, .. }) => indent + 2, _ => 0 };
                self.stack.push(Frame::Block { col: *col, indent });
            }
            Event::GroupStart => self.stack.push(Frame::Group { indent: 0, begun: false }),
            Event::BlockEnd | Event::GroupEnd => { self.stack.pop(); }
            Event::Comment(c) => {
                let c = c.trim_end().to_string();
                if pos.line == self.line { self.text += "  "; self.text += &c; return; }
                let blocks = self.stack.iter().filter_map(|f| if let Frame::Block { col, indent } = f { Some((*col, *indent)) } else { None }).collect();
                self.comments.push((pos, c, blocks));
            }
            Event::Close(_) => {
                let Some(Frame::Bracket { indent }) = self.stack.pop() else { unreachable!() };
                self.token(pos, ")", indent, false);
                // `- >` must not become an arrow.
                if matches!(e, Event::Close(Kind::Angles)) && self.text.ends_with('-') { self.text.push(' '); }
                self.text.push_str(match e { Event::Close(Kind::Parens) => ")", Event::Close(Kind::Brackets) => "]", Event::Close(Kind::Braces) => "}", _ => ">" });
                self.last = Last::Closer;
            }
            Event::Comma => {
                let Some(Frame::Bracket { indent }) = self.stack.last() else { unreachable!() };
                self.token(pos, ",", *indent, false);
                self.text.push(',');
                self.last = Last::Loose;
            }
            Event::Colon => { self.inner(pos, ":", false); self.text.push(':'); (self.last, self.opener) = (Last::Loose, true); }
            Event::Open(k) => {
                let t = match k { Kind::Parens => "(", Kind::Brackets => "[", Kind::Braces => "{", _ => "<" };
                let space = t != "<" && !matches!((self.last, t), (Last::Name | Last::Closer | Last::Tight | Last::NumDot, _) | (Last::Text, "["));
                self.inner(pos, t, space);
                self.text += t;
                self.stack.push(Frame::Bracket { indent: self.indent });
                (self.last, self.opener) = (Last::Tight, true);
            }
            Event::Atom(Kind::Op, t) => {
                let operand = !matches!(self.last, Last::Tight | Last::Loose | Last::NumDot);
                let first = !matches!(self.stack.last(), Some(Frame::Group { begun: true, .. }));
                // `last` is about the line above when an operator continues a group on a new line.
                let operand = operand && !first;
                let prefix = matches!(t.as_str(), "$" | "!") || !operand && matches!(t.as_str(), "-" | "&" | "~");
                let tight = matches!(t.as_str(), "." | "?" | ":") || operand && matches!(t.as_str(), ".." | "..=");
                // `.. =` must not become `..=`.
                let joins = !self.op.is_empty() && OPS.iter().any(|o| o.len() > self.op.len() && format!("{}{t}", self.op).starts_with(o));
                self.inner(pos, t, joins || !matches!(self.last, Last::Tight | Last::NumDot) && !tight);
                self.text += t;
                self.last = if t == "." && operand && self.last == Last::Number { Last::NumDot } else if prefix || matches!(t.as_str(), "." | ".." | "..=") { Last::Tight } else if t == "?" { Last::Closer } else { Last::Loose };
                (self.dot, self.op) = (t == ".", t.clone());
            }
            Event::Atom(k, t) => {
                let member = self.dot;
                self.inner(pos, t, match self.last { Last::Tight => false, Last::NumDot => *k == Kind::Num, _ => true });
                self.text += t;
                self.last = match k {
                    Kind::Id if !member && WORDS.contains(&t.as_str()) => Last::Loose,
                    Kind::Id => Last::Name,
                    Kind::Num => Last::Number,
                    Kind::Dir => Last::Loose,
                    _ => Last::Text,
                };
            }
        }
    }
    /// A token of a group.
    fn inner(&mut self, pos: Pos, t: &str, space: bool) {
        let n = self.stack.len();
        let first = !matches!(self.stack[n - 1], Frame::Group { begun: true, .. });
        let indent = match (&self.stack[n - 1], if n > 1 { Some(&self.stack[n - 2]) } else { None }) {
            (Frame::Group { begun: false, .. }, Some(Frame::Block { indent, .. })) => *indent,
            (Frame::Group { begun: false, .. }, Some(Frame::Bracket { indent })) => indent + 2,
            (Frame::Group { indent, .. }, _) => indent + 4,
            _ => unreachable!(),
        };
        self.token(pos, t, indent, space);
        if first { let now = self.indent; self.stack[n - 1] = Frame::Group { indent: now, begun: true }; }
    }
    fn token(&mut self, pos: Pos, t: &str, indent: usize, space: bool) {
        if pos.line > self.line {
            self.flush(Some(pos), indent, t == ")");
            self.indent = indent;
            self.new_line(pos.line, indent, t == ")");
        } else if space { self.text.push(' '); }
        (self.line, self.opener, self.dot) = (pos.line, false, false);
        self.op.clear();
    }
    fn new_line(&mut self, line: u32, indent: usize, closer: bool) {
        // At most one blank line, and none at the start or the end of a block or bracket.
        if !self.text.is_empty() { self.text += if line > self.line + 1 && !self.opener && !closer { "\n\n" } else { "\n" }; }
        self.text += &" ".repeat(indent);
        (self.line, self.opener) = (line, false);
    }
    /// Writes the comments that have lines of their own. They go with the token after them, unless they stood deeper, in
    /// a block that ends there.
    fn flush(&mut self, next: Option<Pos>, indent: usize, closer: bool) {
        let after = next.map_or(1, |n| n.col);
        let open = self.stack.iter().filter(|f| matches!(f, Frame::Block { .. })).count();
        for (pos, c, blocks) in std::mem::take(&mut self.comments) {
            let to = match blocks.iter().skip(open).rev().find(|b| b.0 <= pos.col && b.0 > after) { Some(b) => b.1, None if closer => indent + 2, None => indent };
            self.new_line(pos.line, to, false);
            self.text += &c;
        }
    }
}
