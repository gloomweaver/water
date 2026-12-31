#!/usr/bin/env python3
"""Checks tests/syntax against a direct transcription of docs/syntax.md.

This is a test oracle, not the compiler front end. Run: python3 check.py
"""
import pathlib, random, re, sys
sys.setrecursionlimit(10000)

HERE = pathlib.Path(__file__).parent

class Err(Exception):
    def __init__(self, code, pos): self.code, self.pos = code, pos

class N:
    """kind: id num str char op dir | parens brackets braces angles text | block | group"""
    def __init__(self, kind, pos, text=None, kids=None):
        self.kind, self.pos, self.text, self.kids, self.raw = kind, pos, text, kids, None
    def dump(self):
        if self.kids is None: return self.text
        return "(" + " ".join([self.kind] + [k.dump() for k in self.kids]) + ")"

# ---------------------------------------------------------------- reader

OPS = ("<<= >>= ..= ?? -> => == != <= >= << >> .. += -= *= /= %= &= |= ^= "
       "+ - * / % = < > ! & | ^ ~ . ? $ : @").split()
OPEN = {"(": "parens", "[": "brackets", "{": "braces"}
CLOSE = {"parens": ")", "brackets": "]", "braces": "}", "angles": ">"}
NUM = re.compile(r"0x[0-9A-Fa-f]+(_[0-9A-Fa-f]+)*|0o[0-7]+(_[0-7]+)*|0b[01]+(_[01]+)*"
                 r"|(0|[1-9][0-9]*(_[0-9]+)*)(\.[0-9]+(_[0-9]+)*)?([eE][+-]?[0-9]+(_[0-9]+)*)?")
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")

# How much of the 500 levels each bracket and block takes
MAX, BRACKET, BLOCK = 500, 3, 5

def depth(groups):
    most = chain = 0
    for g in groups:
        chain = chain + 1 if g.kids and g.kids[0].text == "else" else 0
        ops, best, own, inner = chain, 0, 0, 0
        for k in g.kids:
            if k.kind == "op" and k.text not in ".?": ops, best, own, inner = ops + 1, max(best, own + inner), 0, 0
            elif k.kind == "op": own += 1
            elif k.kids is None: ops += k.text in ("if", "not")
            else: own += BLOCK if k.kind == "block" else BRACKET; inner = max(inner, depth(k.kids))
        here = ops + max(best, own + inner)
        if here > MAX: raise Err("R017", g.pos)
        most = max(most, here)
    return most

class Reader:
    def __init__(self, src):
        self.s, self.i, self.line, self.start = src, 0, 1, 0
        self.level = 0
        self.indent, self.flat = 0, False   # flat: in a hole of a string, which ends on its line

    def deeper(self, by, pos, read):
        self.level += by
        if self.level > MAX: raise Err("R017", pos)
        got = read(); self.level -= by
        return got

    def pos(self, i=None): return (self.line, (self.i if i is None else i) - self.start + 1)
    def ch(self, k=0): return self.s[self.i + k] if self.i + k < len(self.s) else ""

    def newline(self):
        self.i += 2 if self.ch() == "\r" else 1
        self.line += 1; self.start = self.i

    def at_eol(self): return self.ch() in ("", "\n") or (self.ch() == "\r" and self.ch(1) == "\n")

    def inline_space(self):
        """Skips blanks and a comment on this line."""
        while self.ch() and self.ch() in " \t": self.i += 1
        if self.ch() == "#" and not re.match(r"[A-Za-z_]", self.ch(1)):
            while not self.at_eol():
                if self.ch() in "\0\r\ufeff": raise Err("R001", self.pos())
                self.i += 1

    def next_line(self):
        """At end of a line: moves to the next line that has a token. False at end of file."""
        while True:
            self.inline_space()
            if not self.at_eol():
                lead = self.s[self.start:self.i]
                if "\t" in lead and not lead.strip(" \t"):
                    raise Err("R002", (self.line, lead.index("\t") + 1))
                self.indent = self.i - self.start + 1
                return True
            if not self.ch(): return False
            self.newline()

    def top(self):
        if not self.next_line(): return N("top", (1, 1), kids=[])
        if self.indent != 1: raise Err("R006", self.pos())
        kids = self.lines(1, [], False); depth(kids)
        return N("top", (1, 1), kids=kids)

    def lines(self, *how): return self.deeper(BLOCK, self.pos(), lambda: self.lines_in(*how))
    def lines_in(self, col, outer, inside):
        """Groups that start in column col. Ends at a dedent, end of file or, inside brackets, a closer."""
        out = []
        while True:
            g, end = self.line_group(col, outer, inside)
            out.append(g)
            if end == "closer" or not self.ch(): return out
            if inside and self.ch() in ")]}": return out
            if self.indent < col:
                if not inside and self.indent not in outer: raise Err("R007", self.pos())
                return out
            if self.indent > col: raise Err("R006", self.pos())

    def line_group(self, col, outer, inside):
        nodes, pos, base = [], self.pos(), self.indent
        while True:
            self.inline_space()
            if self.at_eol():
                if not self.next_line(): return N("group", pos, kids=nodes), "eof"
                if self.indent <= col: return N("group", pos, kids=nodes), "line"
                if inside and self.ch() in ")]}": return N("group", pos, kids=nodes), "closer"
                if not self.op_here(): raise Err("R006", self.pos())
            if inside and self.ch() in ")]}": return N("group", pos, kids=nodes), "closer"
            if self.ch() == ",": raise Err("R011", self.pos())
            if self.term(nodes, base, outer + [col], inside):
                # a block ended the group; the reader is at the next token
                if inside and self.ch() and self.ch() in ")]}": return N("group", pos, kids=nodes), "closer"
                return N("group", pos, kids=nodes), "line"

    def op_here(self): return self.ch() != "@" and any(self.s.startswith(o, self.i) for o in OPS)

    def term(self, nodes, base, outer, inside):
        """Reads one node. True when it was a block."""
        c, pos = self.ch(), self.pos()
        if c in "\0\r\ufeff": raise Err("R001", pos)
        if c in OPEN: nodes.append(self.bracket(OPEN[c])); return False
        if c in ")]}": raise Err("R010", pos)
        if c in ";`\\": raise Err("R015", pos)
        if c in "\"'":
            tag = c == '"' and nodes and nodes[-1].kind == "id" and re.match(r"\w", self.s[self.i - 1])
            nodes.append(self.text(tag) if c == '"' else self.quoted(c)); return False
        if c in "0123456789": nodes.append(self.number()); return False
        if c == "#":
            m = IDENT.match(self.s, self.i + 1); self.i = m.end()
            nodes.append(N("dir", pos, "#" + m[0])); return False
        if m := IDENT.match(self.s, self.i):
            self.i = m.end(); nodes.append(N("id", pos, m[0])); return False
        if c == "<" and self.i > 0 and nodes and nodes[-1].kind == "id" \
                and re.match(r"\w", self.s[self.i - 1]) and re.match(r"[A-Za-z_(\[$]", self.ch(1)):
            nodes.append(self.bracket("angles")); return False
        if re.match(r"!:[ \t]*(#[^A-Za-z_\n][^\n]*|#)?\r?(\n|$)", self.s[self.i:]):
            self.i += 2; self.inline_space()
            nodes.append(self.raw(pos, base)); return True
        for o in OPS:
            if self.s.startswith(o, self.i): break
        else: raise Err("R001", pos)
        self.i += len(o)
        if o == ":":
            self.inline_space()
            if self.at_eol():
                if not self.next_line() or self.indent <= base or inside and self.s[self.i] in ")]}": raise Err("R008", pos)
                nodes.append(N("block", pos, kids=self.lines(self.indent, outer, inside)))
                return True
        nodes.append(N("op", pos, o))
        return False

    def bracket(self, *how): return self.deeper(BRACKET, self.pos(), lambda: self.bracket_in(*how))
    def bracket_in(self, kind, hole=False):
        pos, closer, groups = self.pos(), CLOSE[kind], []
        self.i += 1
        nodes, gpos, base, ended, commas = [], None, 0, False, False
        angle = kind == "angles"
        while True:
            self.inline_space()
            if self.at_eol():
                if angle or self.flat or not self.next_line(): raise Err("R009", pos)
            c = self.ch()
            if c == closer:
                self.i += 1
                if nodes: groups.append(N("group", gpos, kids=nodes))
                if hole and (not groups or commas and len(groups) > 1): raise Err("R016", pos)
                return N(kind, pos, kids=groups)
            if c == ",":
                if not nodes: raise Err("R012", self.pos())
                groups.append(N("group", gpos, kids=nodes)); nodes, ended, commas = [], False, True
                self.i += 1; continue
            if c in ")]}": raise Err("R009", pos) if angle else Err("R010", self.pos())
            if ended:
                if not hole or not re.match(r"else(?![A-Za-z0-9_])", self.s[self.i:]): raise Err("R013", self.pos())
                groups.append(N("group", gpos, kids=nodes)); nodes = []
            if not nodes: gpos, base = self.pos(), self.indent
            if (angle or self.flat) and c in ":!" and re.match(r"!?:[ \t]*(#[^A-Za-z_]|#?\r?\n|#?$)", self.s[self.i:]):
                raise Err("R009", pos)
            ended = self.term(nodes, base, [], True)

    def number(self):
        pos, m = self.pos(), NUM.match(self.s, self.i)
        self.i = m.end()
        if re.match(r"[A-Za-z0-9_]", self.ch()): raise Err("R005", pos)
        return N("num", pos, m[0])

    def text(self, tag):
        """A string. Its holes, or a name directly in front, make it a `text` node."""
        pos, start, kids, end = self.pos(), self.i, [], None
        if self.s.startswith('""', self.i + 1): raise Err("R015", pos)
        self.i += 1; at, b = self.pos(), self.i
        def piece():
            if self.i > b: kids.append(self.piece(at, self.s[b:self.i], tag))
        while self.ch() != '"':
            if self.at_eol(): raise Err("R003", pos)
            if self.ch() == "\\" and not tag: self.i += self.escape()
            elif self.hole_here(tag):
                piece(); was, self.flat = self.flat, True
                kids.append(self.hole()); self.flat = was; at, b = self.pos(), self.i
        piece(); self.i += 1
        if not tag and all(k.kids[0].kind == "str" for k in kids): return N("str", pos, self.s[start:self.i])
        t = N("text", pos, kids=kids); t.raw = "tag" if tag else None; return t
    def piece(self, pos, t, raw):
        if raw: t = t.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")
        return N("group", pos, kids=[N("str", pos, '"' + t + '"')])
    def hole_here(self, raw):
        """Moves past one character, or stays at the `{` of a hole and returns True."""
        c = self.ch()
        if c in "\0\r\ufeff": raise Err("R001", self.pos())
        if c not in "{}": self.i += 1; return False
        if self.ch(1) == c: self.i += 2; return False
        m = re.compile(r"\{[0-9]+,[0-9]*\}").match(self.s, self.i) if raw else None
        if m: self.i = m.end(); return False
        if c == "}": raise Err("R016", self.pos())
        return True
    def hole(self):
        return N("group", self.pos(), kids=[self.bracket("braces", True)])

    def raw(self, pos, base):
        """The lines below `!:`, up to one that is not deeper than column `base`."""
        was, self.flat = self.flat, False
        lines, blank = [], 0   # a line is [column 1, spaces, kids]
        while self.ch():
            self.newline()
            rest = re.compile(r"[^\n]*").match(self.s, self.i)[0].rstrip("\r")
            if not rest.strip(" \t"): self.i += len(rest); blank += 1; continue
            n = len(rest) - len(rest.lstrip(" "))
            if n < base: break
            for k in range(blank): lines.append((None, [self.piece((self.line - blank + k, 1), "\n", True)]))
            blank, kids, at, b, head = 0, [], (self.line, n + 1), self.i + n, None
            self.i = b
            while True:
                eol = self.at_eol()
                if not eol and not self.hole_here(True): continue
                t = self.s[b:self.i] + ("\n" if eol else "")
                if head is None: head = (at, t)
                elif t: kids.append(self.piece(at, t, True))
                if eol: break
                own = self.indent; kids.append(self.hole()); self.indent = own; at, b = self.pos(), self.i
            lines.append((head[0], n, head[1], kids))
        if not lines: raise Err("R008", pos)
        least, out = min(l[1] for l in lines if l[0]), []
        for l in lines:
            if l[0] is None: out += l[1]; continue
            t = " " * (l[1] - least) + l[2]
            out += ([self.piece((l[0][0], least + 1), t, True)] if t else []) + l[3]
        self.flat = was
        if self.ch(): self.next_line()
        t = N("text", pos, kids=out); t.raw = "block"; return t

    def escape(self):
        m = re.compile(r"\\(?:[nrt0\\\"']|x[0-7][0-9A-Fa-f]|u\{([0-9A-Fa-f]{1,6})\})").match(self.s, self.i)
        if not m or (m[1] and (int(m[1], 16) > 0x10FFFF or 0xD800 <= int(m[1], 16) < 0xE000)): raise Err("R004", self.pos())
        return m.end() - self.i
    def quoted(self, q):
        pos, b = self.pos(), self.i
        self.i += 1; n = 0
        while self.ch() != q:
            if self.at_eol(): raise Err("R003", pos)
            if self.ch() in "\0\r\ufeff": raise Err("R001", self.pos())
            self.i += self.escape() if self.ch() == "\\" else 1
            n += 1
        self.i += 1
        if n != 1: raise Err("R014", pos)
        return N("char", pos, self.s[b:self.i])

def read(src): return Reader(src).top()

# ---------------------------------------------------------------- printer

def show(groups, ind):
    return "".join(" " * ind + line(g, ind) + "\n" for g in groups)

def line(g, ind):
    out = ""
    for k in g.kids:
        if k.kind == "block":
            out += (" " if out.endswith("!") else "") + ":\n" + show(k.kids, ind + 2).rstrip("\n")
        elif k.kind == "text": out += (" " if out and not k.raw else "") + text_line(k, ind)
        elif k.kind == "angles":
            body = ", ".join(line(x, ind) for x in k.kids)
            out += "<" + body + (" >" if body.endswith(("-", "=")) else ">")   # `->` and `=>` would be one atom
        elif k.kids is not None:
            o = {v: a for a, v in OPEN.items()}[k.kind]
            parts, body = [line(x, ind) for x in k.kids], ""
            for p, x in zip(parts, k.kids):
                # What follows a block starts a line, from which the next block is measured. A `:` must not end a line.
                body += p + ("\n" + " " * ind if x.kids[-1].kind == "block" and not p.endswith(":") or ends_raw(x) else "")
                if x is not k.kids[-1]: body += ","
            out += (" " if out else "") + o + body + CLOSE[k.kind]
        else: out += (" " if out else "") + k.text
    return out

def ends_raw(g):
    """A raw block goes on until a line that is not indented."""
    k = g.kids[-1]
    return k.raw == "block" or k.kind == "block" and ends_raw(k.kids[-1])
def text_line(t, ind):
    parts = [k.kids[0] for k in t.kids]
    if t.raw != "block": return '"' + "".join(body(p, ind, t.raw) for p in parts) + '"'
    out, start = "!:\n", True
    for p in parts:
        b = body(p, ind + 2, True)
        out += (" " * (ind + 2) if start and b != "\n" else "") + b
        start = p.kind == "str" and b.endswith("\n")
    return out.rstrip("\n") + "\n"
def body(p, ind, raw):
    if p.kind == "braces":
        code = ("\n" + " " * ind).join(line(g, ind) for g in p.kids)   # each `else` is a group
        return "{" + " " * code.startswith("{") + code + ("\n" + " " * ind if ends_raw(p.kids[-1]) else "") + "}"
    return re.sub(r"\\(.)", lambda m: "\n" if m[1] == "n" else m[1], p.text[1:-1]) if raw else p.text[1:-1]

# ---------------------------------------------------------------- core grammar

RESERVED = set("""and arena as break cap catch comptime const continue else false fn for if import in inout is let
macro match not or quote return sink struct then true type var while with""".split())
MODES = {"let", "inout", "sink"}
ASSIGN = {"=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="}
BIN = [["or"], ["and"], None, ["==", "!=", "<", "<=", ">", ">=", "is"], ["..", "..="], ["??"], ["|"], ["^"],
       ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]

UNITS = {"kb": 1 << 10, "mb": 1 << 20, "gb": 1 << 30, "us": 10 ** 3, "ms": 10 ** 6, "s": 10 ** 9}
def S(*xs): return "(" + " ".join(x for x in xs if x is not None) + ")"

class P:
    """Parses the nodes of one group. sibs/idx give access to a following `else` group."""
    def __init__(self, nodes, pos, sibs=None, idx=0):
        self.n, self.p, self.gpos, self.sibs, self.idx, self.head = nodes, 0, pos, sibs, idx, False

    def peek(self, k=0): return self.n[self.p + k] if self.p + k < len(self.n) else None
    def here(self):
        """Position of the next node, or of the last one at the end of the group."""
        return self.peek().pos if self.peek() else self.n[-1].pos if self.n else self.gpos
    def is_(self, text, k=0):
        t = self.peek(k); return bool(t and t.kind in ("id", "op", "dir") and t.text == text)
    def kind(self, kind, k=0): t = self.peek(k); return bool(t and t.kind == kind)
    def eat(self, text):
        if self.is_(text): self.p += 1; return True
        return False
    def take(self): self.p += 1; return self.n[self.p - 1]
    def fail(self, code, pos=None): raise Err(code, pos or self.here())
    def done(self):
        if self.peek(): self.fail("G005")

    def name(self):
        if not self.kind("id"): self.fail("G012")
        if self.peek().text in RESERVED: self.fail("G011")
        return self.take().text
    def path(self):
        s = self.name()
        while self.is_(".") and self.kind("id", 1): self.p += 1; s += "." + self.take().text
        return s
    def body(self, f=None):
        if self.kind("block"): return S("do", *stmts(self.take().kids)) if f is None else f(self.take().kids)
        self.fail("G006", self.peek().pos if self.is_(":") else None if self.peek() else self.sibs[self.idx].pos if self.sibs else self.gpos)

    # items
    def generics(self):
        if not self.kind("angles"): return None
        out = []
        for g in self.take().kids:
            q = P(g.kids, g.pos); out.append(q.name()); q.done()
        return S("generics", *out)
    def params(self):
        if not self.kind("parens"): self.fail("G007")
        out = []
        for g in self.take().kids:
            q = P(g.kids, g.pos)
            if q.is_("self") and len(g.kids) == 1: out.append("(self)"); continue
            if q.kind("id") and q.peek().text in RESERVED: q.fail("G011")
            if not (q.kind("id") and q.is_(":", 1)): q.fail("G007", g.pos)
            nm = q.name(); q.p += 1
            out.append(S(nm, q.moded())); q.done()
        return S("params", *out)
    def moded(self):
        if self.peek() and self.kind("id") and self.peek().text in MODES:
            return S(self.take().text, self.type())
        return self.type()
    def result(self): return self.type() if self.eat("->") else "()"
    def fn(self):
        nm = self.name(); g = self.generics(); ps = self.params(); r = self.result()
        b = self.body(); self.done()
        return S("fn", nm, g, ps, r, b)

    def attribute(self):
        if self.idx + 1 == len(self.sibs): self.fail("G001", self.gpos)
        self.p += 1; nm = self.name(); a = self.take().dump() if self.kind("parens") or self.kind("text") else None
        self.done(); return S("attribute", nm, a)
    def item(self):
        t = self.peek()
        if self.is_("@"): return self.attribute()
        if t.kind == "dir" and t.text == "#import":
            self.p += 1
            if not self.kind("str"): self.fail("G007")
            f = self.take().text; r = S("cimport", f, *self.as_()); self.done(); return r
        if t.kind != "id": self.fail("G001")
        w = t.text
        if w == "import": self.p += 1; r = S("import", self.path(), *self.as_()); self.done(); return r
        if w == "fn": self.p += 1; return self.fn()
        if w == "error" and self.kind("id", 1) and len(self.n) > 1: w = "error item"
        if w in ("struct", "error item"):
            self.p += 1; nm = self.name(); g = self.generics()
            r = S(w.split()[0], nm, g, None if w != "struct" and not self.peek() else self.body(lambda gs: " ".join(P(x.kids, x.pos, gs, i).member(w != "struct") for i, x in enumerate(gs))))
            self.done(); return r
        if w == "impl" and self.kind("id", 1) and len(self.n) > 1:
            self.p += 1; c = self.inst()
            if not self.eat("for"): self.fail("G005")
            r = S("impl", c, self.name(), self.body(lambda gs: " ".join(P(x.kids, x.pos).handler_fn() for x in gs))); self.done(); return r
        if w == "cap":
            self.p += 1; nm = self.name(); g = self.generics()
            if not g and self.eat("="):
                ms = [self.limits(self.path())]
                while self.eat("+"): ms.append(self.limits(self.path()))
                self.done(); return S("capbundle", nm, *ms)
            r = S("capdecl", nm, g, self.body(lambda gs: S("sigs", *[P(x.kids, x.pos).sig() for x in gs])))
            self.done(); return r
        if w == "type":
            self.p += 1; nm = self.name(); g = self.generics()
            if not self.eat("="): self.fail("G005")
            r = S("type", nm, g, self.type()); self.done(); return r
        if w == "const": self.p += 1; r = S("const", *self.decl()); self.done(); return r
        if w == "macro":
            self.p += 1; nm = self.name(); ps = []
            if not self.kind("parens"): self.fail("G007")
            rest, caps = None, False
            for g in self.take().kids:
                q = P(g.kids, g.pos)
                if q.kind("id") and q.is_(":", 1) and q.is_("cap", 2):
                    n = q.name(); q.p += 1; ps.append(S(n, q.type())); q.done(); caps = True; continue
                if caps: raise Err("G007", g.pos)
                if rest: raise Err("G007", rest)
                rest = g.pos if q.eat("..") else None
                if len(g.kids) != 1 + bool(rest): raise Err("G007", g.pos)
                ps.append(".." * bool(rest) + q.name())
            r = S("macro", nm, S(*ps), self.body()); self.done(); return r
        if w == "test":
            self.p += 1
            if not self.kind("str"): self.fail("G012")
            nm = self.take().text; ps = self.params() if self.kind("parens") else "(params)"
            r = S("test", nm, ps, self.body()); self.done(); return r
        if self.macro_shaped(): return self.macrocall()
        self.fail("G001")
    def sig(self):
        if not self.eat("fn"): self.fail("G007")
        nm = self.name(); ps = self.params(); r = self.result(); self.done()
        return S("fn", nm, ps, r)
    def as_(self): return ["as", self.name()] if self.eat("as") else []
    def handler_fn(self):
        if not self.eat("fn"): self.fail("G007")
        return self.fn()
    def member(self, fails=False):
        if self.is_("@"): return self.attribute()
        if self.eat("fn"): return self.fn()
        if fails and self.kind("id") and (len(self.n) == 1 or self.kind("block", 1)):
            nm = self.name(); fs = []
            if self.peek(): fs = [self.body(lambda gs: " ".join(P(x.kids, x.pos, gs, i).field() for i, x in enumerate(gs)))]
            self.done(); return S("case", nm, *fs)
        return self.field()
    def field(self):
        private = self.is_("private") and self.kind("id", 1); self.p += private
        if self.kind("id") and self.peek().text in RESERVED: self.fail("G011")
        if not (self.kind("id") and self.is_(":", 1)): self.fail("G007")
        nm = self.name(); self.p += 1; t = self.type()
        r = S("private" if private else "field", nm, t, self.expr() if self.eat("=") else None); self.done(); return r
    def decl(self):
        nm = self.name(); t = S(":", self.type()) if self.eat(":") else None
        if not self.eat("="): self.fail("G002")
        return nm, t, self.expr()

    # types
    def type(self):
        ts = self.type0()
        while self.eat("|"): ts += self.type0()
        return ts[0] if len(ts) == 1 else S("union", *ts)
    def type0(self):
        t = self.type1(); return [t, "None"] if self.eat("?") else [t]
    def type1(self):
        t = self.peek()
        if not t: self.fail("G003")
        if t.kind == "parens":
            self.p += 1
            if not t.kids: return "()"
            if len(t.kids) > 1: raise Err("G003", t.pos)
            return self.sub(t.kids[0], P.type)
        if t.kind == "brackets" and len(t.kids) == 1:
            self.p += 1; return S("slice", self.sub(t.kids[0], P.type))
        if self.eat("cap"):
            p = self.path()
            return S("cap", S("inst", p, *self.typeargs()) if self.kind("angles") else self.limits(p))
        if self.eat("fn"):
            if not self.kind("parens"): self.fail("G003")
            ps = [self.sub(g, P.moded) for g in self.take().kids]
            return S("fntype", S(*ps), self.result())
        if t.kind != "id" or t.text in RESERVED: self.fail("G003")
        if self.kind("parens", 1):
            nm = self.name(); return S("typecall", nm, self.take().dump())
        return self.inst()
    def limits(self, p):
        nm, _, last = p.rpartition(".")
        if not self.kind("parens") or not nm or last not in ("limit", "stdin", "stdout", "stderr"): return p
        gs = self.peek().kids
        if last != "limit" and gs: self.fail("G015")
        self.p += 1
        return S("limited", nm, *([S(last, "true")] if last != "limit" else [self.sub(g, P.one_limit) for g in gs]))
    def one_limit(self):
        nm = self.name()
        if not self.eat(":"): self.fail("G015")
        if self.eat("true"): return S(nm, "true")
        if self.kind("str"): return S(nm, self.take().text)
        if not self.kind("brackets"): self.fail("G015")
        rs = []
        for g in self.take().kids:
            if len(g.kids) != 1 or g.kids[0].kind != "str": raise Err("G015", g.pos)
            rs.append(g.kids[0].text)
        return S(nm, *rs)
    def inst(self):
        p = self.path()
        return S("inst", p, *self.typeargs()) if self.kind("angles") else p
    def typeargs(self):
        return [g.kids[0].text if len(g.kids) == 1 and g.kids[0].kind == "num" else self.sub(g, P.type)
                for g in self.take().kids]
    def sub(self, g, f):
        q = P(g.kids, g.pos); r = f(q); q.done(); return r

    # statements
    def macro_shaped(self):
        n = self.n
        if n[0].kind != "id" or n[0].text in RESERVED | {"test"}: return False
        if n[-1].kind == "text" and n[0].text != "text": return len(n) == 2 or len(n) == 3 and n[1].kind == "parens"
        if n[-1].kind != "block": return False
        if any(x.kind == "id" and x.text == "else" for x in (n[-2:-1] if n[-2].kind != "parens" else n[-3:-2])) and len(n) > 2: return False
        # A call of a method or of an element, with a block as its last argument
        if len(n) > 2 and n[-2].kind == "parens" and (n[1].kind in ("brackets", "angles") or n[1].text == "."): return False
        k = 1                      # skip a place; an assignment is not a macro call
        while self.kind("brackets", k) or (self.is_(".", k) and self.kind("id", k + 1)):
            k += 1 if self.kind("brackets", k) else 2
        return not (self.kind("op", k) and self.peek(k).text in ASSIGN)
    def macrocall(self):
        head = N("group", self.gpos, kids=self.n[1:-1])
        return S("macrocall", self.n[0].text, head.dump(), self.n[-1].dump())

    def stmt(self):
        if self.macro_shaped(): return self.macrocall()
        t = self.peek(); w = t.text if t.kind == "id" else None
        if w in ("let", "var"):
            self.p += 1; d = self.decl(); r = S(w, *d, self.otherwise())
        elif w in ("return", "break", "continue"):
            self.p += 1; n = self.n
            value = w == "return" and self.peek() and not (self.is_("if") and n[-1].kind != "block" and not any(x.kind == "id" and x.text == "then" for x in n))
            r = S(w, self.expr() if value else None) if w == "return" else S(w)
            if self.eat("if"):
                c = self.expr()
                if self.is_("else"): self.fail("G008")
                r = S("if", c, S("do", r), None)
        elif w == "while": self.p += 1; r = S(w, self.header(), self.body())
        elif w == "for":
            self.p += 1; nm = self.name()
            if not self.eat("in"): self.fail("G005")
            r = S(w, nm, self.header(), self.body())
        elif w == "arena":
            self.p += 1
            if not self.kind("id"): self.fail("G012", t.pos)
            r = S(w, self.name(), self.body())
        elif w == "with":
            self.p += 1; nm = self.name()
            def cap():
                c = self.inst()
                return c if c.startswith("(") else self.limits(c)
            if self.eat("="):
                # `Name.Name<...>:` or `Name.limit(...):` with a block is a stand-in, all else a value
                k = "".join({"id": "i", "angles": "a", "parens": "p", "block": "b"}.get(x.kind, "." if x.text == "." else "?") for x in self.n[self.p:])
                if re.fullmatch(r"i(\.i)*a?b|i(\.i)+pb", k) and self.peek().text not in RESERVED: r = S(w, nm, cap(), self.body(lambda gs: " ".join(P(x.kids, x.pos).handler_fn() for x in gs)))
                else: r = S(w, nm, self.expr())
            else:
                if not self.eat(":"): self.fail("G005")
                at = self.p
                if not self.kind("id"): self.fail("G005")
                c = cap()
                if not self.eat("="): self.p = at; self.fail("G005")
                r = S(w, nm, c, self.expr())
        elif w == "else": self.fail("G008")
        else:
            b = self.p
            if self.bare_assert(): self.p += 1; r = S("call", "assert", self.expr()); self.done(); return r
            r = self.expr()
            if self.kind("op") and self.peek().text in ASSIGN:
                if not self.place(self.n[b:self.p]): self.fail("G013", t.pos)
                r = S(self.take().text, r, self.expr())
            elif self.is_("else"): r = S("let", "_", None, r, self.otherwise())
        self.done(); return r
    def bare_assert(self):
        # `assert x == 1` and `assert(x) and y`, but not `assert(x)`
        n = self.n
        if len(n) < 2 or n[0].kind != "id" or n[0].text != "assert": return False
        if n[1].kind == "parens":
            return len(n) > 2 and (n[2].kind == "id" and n[2].text in ("is", "and", "or") or n[2].kind == "op" and n[2].text not in ASSIGN and n[2].text != ":")
        if n[1].kind == "id": return n[1].text not in ("is", "and", "or", "if", "else", "in")
        return n[1].kind in ("num", "str", "char", "text")
    def otherwise(self):
        if not self.eat("else"): return None
        nm = None
        if self.kind("parens"):
            if len(self.peek().kids) != 1: self.fail("G007")
            nm = self.sub(self.take().kids[0], P.name)
        return S("else", nm, self.body())
    def place(self, ns):
        if ns[0].kind != "id" or ns[0].text in RESERVED: return False
        k = 1
        while k < len(ns):
            if ns[k].kind == "brackets": k += 1
            elif ns[k].text == "." and k + 1 < len(ns) and ns[k + 1].kind == "id": k += 2
            else: return False
        return True

    # expressions
    def header(self):
        """An expression in front of a block that is not its own"""
        was, self.head = self.head, True; e = self.expr(); self.head = was; return e
    def expr(self, lv=0):
        if lv == 0 and self.is_("=>", 1) and (self.kind("id") or self.kind("parens")):
            ps = [self.name()] if self.kind("id") else [self.sub(g, P.name) for g in self.take().kids]
            self.p += 1; return S("=>", S(*ps), S("do", self.expr()))
        if lv == len(BIN): return self.prefix()
        if BIN[lv] is None:
            return S("not", self.expr(lv)) if self.eat("not") else self.expr(lv + 1)
        a, n = self.expr(lv + 1), 0
        while self.peek() and self.peek().kind in ("op", "id") and self.peek().text in BIN[lv]:
            if n and lv in (3, 4): self.fail("G010")
            o = self.take().text; a = S(o, a, self.type() if o == "is" else self.expr(lv if o == "??" else lv + 1)); n += 1
        return a
    def prefix(self):
        for o, d in (("-", "neg"), ("~", "~"), ("&", "&")):
            if self.eat(o):
                b = self.p; e = self.prefix()
                if o == "&" and self.method_call(self.n[b:self.p]): self.fail("G014", self.n[b].pos)
                return S(d, e)
        if self.eat("catch"):
            if self.head or not self.kind("block"): return S("catch", self.prefix())
            b, e = self.body(), []
            if self.sibs and not self.peek() and self.idx + 1 < len(self.sibs):
                g = self.sibs[self.idx + 1]; q = P(g.kids, g.pos, self.sibs, self.idx + 1)
                if q.is_("else"): e = [q.otherwise()]; q.done(); self.idx = q.idx
            return S("catch", b, *e)
        return self.postfix()
    def method_call(self, ns):
        if ns[0].kind == "op" or ns[0].text in RESERVED: return False
        while ns[-1].text == "?": ns = ns[:-1]
        while len(ns) > 1 and ns[-1].kind == "block": ns = ns[:-1]
        if len(ns) < 4 or ns[-1].kind != "parens": return False
        ns = ns[:-2] if ns[-2].text == "!" else ns[:-1]
        return ns[-1].kind == "id" and ns[-2].text == "."
    def macro_use(self):
        """`name: block`, `name!: text`, `name(args)!: text` as a value"""
        if not self.kind("id") or self.peek().text in RESERVED: return None
        k = 2 if self.kind("parens", 1) else 1
        if not (self.kind("text", k) or k == 1 and not self.head and self.kind("block", 1)): return None
        ns = self.n[self.p:self.p + k + 1]; self.p += k + 1
        return S("macrocall", ns[0].text, N("group", ns[0].pos, kids=ns[1:-1]).dump(), ns[-1].dump())
    def postfix(self):
        at = self.here(); a = self.macro_use() or self.primary()
        while t := self.peek():
            if t.kind == "parens":
                bang = self.p > 0 and self.n[self.p - 1].text == "!"
                self.p += 1; args = [self.arg(g) for g in t.kids]
                if not self.head and self.kind("block"): args.append(S("block", self.body()))
                a = S("call", S("!", a) if bang else a, *args)
            elif t.kind == "brackets":
                if len(t.kids) != 1: self.fail("G007")
                self.p += 1; ks = t.kids[0].kids
                # `a..` goes to the end, and only stands in an index.
                if len(ks) > 1 and ks[-1].text == ".." and ks[-1].kind == "op":
                    q = P(ks[:-1], ks[-1].pos); from_ = q.expr(BIN.index(["..", "..="]) + 1); q.done(); a = S("index", a, S("..", from_))
                else: a = S("index", a, self.sub(t.kids[0], P.expr))
            elif t.kind == "angles": a = S("inst", a, *self.typeargs())
            elif self.eat("?"): a = S("?", a)
            elif self.eat("."):
                if not self.kind("id"): self.fail("G012")
                unit = UNITS.get(self.peek().text)
                if unit and re.match(r"[0-9]", a) and not self.kind("parens", 1):
                    if not re.fullmatch(r"[0-9_]+", a) or int(a) * unit >= 2 ** 63: self.fail("G007", at)
                    self.p += 1; a = str(int(a) * unit); continue
                a = S(".", a, self.take().text)
                if self.eat("!") and not self.kind("parens"): self.fail("G007")
            else: break
        return a
    def arg(self, g):
        q = P(g.kids, g.pos)
        if q.kind("id") and q.is_(":", 1):
            nm = q.take().text; q.p += 1
            if nm == "env" and q.kind("braces"):
                vs = [(v, self.arg(v)) for v in q.take().kids]
                for v, x in vs:
                    if not x.startswith("(: "): raise Err("G005", v.kids[0].pos)
                r = S(":", nm, S("env", *[x for _, x in vs]))
            else: r = S(":", nm, q.expr())
        else: r = q.expr()
        q.done(); return r
    def primary(self):
        t = self.peek()
        if not t: self.fail("G002")
        if t.kind in ("num", "str", "char"): return self.take().text
        if t.kind == "parens":
            self.p += 1
            if not t.kids: return "()"
            if len(t.kids) > 1: raise Err("G002", t.pos)
            return self.sub(t.kids[0], P.expr)
        if t.kind == "brackets": self.p += 1; return S("list", *[self.sub(g, P.expr) for g in t.kids])
        if t.kind == "text": self.p += 1; return self.text(t)
        if self.is_("$"): self.fail("G009")
        if t.kind != "id": self.fail("G002")
        if t.text in ("true", "false") or t.text not in RESERVED: return self.take().text
        if self.eat("if"): return self.if_()
        if self.eat("match"): return S("match", self.header(), self.body(lambda gs: self.arms(gs)))
        if self.eat("fn"): ps = self.params(); r = self.result(); return S("lambda", ps, r, self.body())
        if self.eat("comptime"):
            if self.kind("parens") and len(self.peek().kids) == 1:
                return S("comptime", self.sub(self.take().kids[0], P.expr))
            if self.kind("parens"): self.fail("G002")
            return S("comptime", self.body())
        if self.eat("quote"):
            return S("quote", self.body(lambda gs: N("block", t.pos, kids=gs).dump()))
        self.fail("G002")
    def text(self, t):
        out, joins = [], False
        for g in t.kids:
            k = g.kids[0]
            # The lines of a block are one text.
            if k.kids: out.append(self.hole(k.kids))
            elif joins: out[-1] = out[-1][:-1] + k.text[1:]
            else: out.append(k.text)
            joins = not k.kids
        return S("text", *out)
    def hole(self, gs):
        """One expression, whose `else` groups come after it."""
        q = P(gs[0].kids, gs[0].pos, gs); r = q.expr(); q.done()
        if q.idx + 1 < len(gs): raise Err("G008", gs[q.idx + 1].pos)
        return r
    def if_(self):
        c = self.header()
        if self.eat("then"):
            a = self.expr()
            if not self.eat("else"): self.fail("G005")
            return S("if", c, S("do", a), S("do", self.expr()))
        b, e = self.body(), None
        if self.sibs and not self.peek() and self.idx + 1 < len(self.sibs):
            g = self.sibs[self.idx + 1]; q = P(g.kids, g.pos, self.sibs, self.idx + 1)
            if q.eat("else"):
                e = q.if_() if q.eat("if") else q.body()
                q.done(); self.idx = q.idx
        return S("if", c, b, e)

    # match
    def arms(self, gs):
        out = []; i = 0
        while i < len(gs): q = P(gs[i].kids, gs[i].pos, gs, i); out.append(q.arm()); i = q.idx + 1
        return " ".join(out)
    def arm(self):
        arrow = next((k for k, x in enumerate(self.n) if x.kind == "op" and x.text == "->"), None)
        if arrow is None and self.n[-1].kind != "block": self.fail("G004", self.gpos)
        head = P(self.n[:arrow if arrow is not None else -1], self.gpos)
        pat = head.pattern(); g = S("when", head.expr()) if head.eat("if") else None
        head.done()
        self.p = arrow + 1 if arrow is not None else len(self.n) - 1
        b = self.expr() if arrow is not None else self.body()
        self.done(); return S("arm", pat, g, b)
    def lit(self):
        t = self.peek()
        if self.is_("-") and self.kind("num", 1): self.p += 1; return "-" + self.take().text
        if t and (t.kind in ("num", "str", "char") or self.is_("true") or self.is_("false")): return self.take().text
    def alts(self):
        out, literal = [], False
        while True:
            a = self.lit()
            if a: literal = True
            elif self.kind("id") and self.peek().text not in RESERVED: a = self.path()
            elif literal: self.fail("G004")
            else: return out, False
            out.append(a)
            if not self.eat("|"): return out, literal
    def pattern(self):
        if self.eat("_"): return "_"
        b = self.p   # literals and names with at least one literal; the names are constants
        try: literal = self.alts()[1]
        except Err: literal = True
        self.p = b
        if literal:
            alts = self.alts()[0]
            return alts[0] if len(alts) == 1 else S("alt", *alts)
        if self.kind("id") and self.is_(":", 1):
            nm = self.name(); self.p += 1
            if self.eat("_"): return S("bind", nm, "_")
            return self.apart(nm) or S("bind", nm, self.type())
        if a := self.apart(None): return a
        t = self.peek()
        if not t or t.kind in ("op", "dir", "braces", "text") or (t.kind == "id" and t.text in RESERVED - {"cap", "fn"}):
            self.fail("G004")
        return S("is", self.type())

    def apart(self, nm):
        k = self.p
        if not self.kind("id") or self.peek().text in RESERVED: return None
        t = self.inst()
        if not self.kind("parens"): self.p = k; return None
        fs = []
        for g in self.take().kids:
            q = P(g.kids, g.pos); f = q.name(); fs.append(S(":", f, q.pattern()) if q.eat(":") else f); q.done()
        return S("apart", nm and "[" + nm + "]", t, *fs)

def stmts(gs):
    out = []; i = 0
    while i < len(gs): q = P(gs[i].kids, gs[i].pos, gs, i); out.append(q.stmt()); i = q.idx + 1
    return out

def parse(src):
    gs = read(src).kids
    return S("file", *[P(g.kids, g.pos, gs, i).item() for i, g in enumerate(gs)])

# ---------------------------------------------------------------- runner

def norm(s): return re.findall(r'\(|\)|"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|[^\s()]+', s)

def cases():
    for layer in ("reader", "grammar"):
        for f in sorted((HERE / layer).glob("*.txt")):
            for part in re.split(r"^=== ", f.read_text(encoding="utf-8"), flags=re.M)[1:]:
                name, rest = part.split("\n", 1)
                src, want = re.split(r"^--- ", rest, maxsplit=1, flags=re.M)
                src = src[:-1] if src.endswith("\n") else src
                for a, b in (("␉", "\t"), ("␍", "\r"), ("␀", "\0"), ("␄", "\ufeff")): src = src.replace(a, b)
                yield layer, f"{layer}/{f.name}: {name}", src, want.strip()

def outcome(f, src):
    try: return "tree " + f(src)
    except Err as e: return f"error {e.code} {e.pos[0]}:{e.pos[1]}"

def main():
    bad = total = trips = 0; codes, sources = set(), []
    for layer, name, src, want in cases():
        total += 1; sources.append(src)
        got = outcome((lambda s: read(s).dump()) if layer == "reader" else parse, src)
        if want.startswith("error"): codes.add(want.split()[1])
        if norm(got) != norm(want):
            bad += 1; print(f"FAIL {name}\n  want {' '.join(norm(want))}\n  got  {' '.join(norm(got))}")
        first = outcome(lambda s: read(s).dump(), src)
        if first.startswith("tree"):
            trips += 1; printed = show(read(src).kids, 0)
            if outcome(lambda s: read(s).dump(), printed) != first:
                bad += 1; print(f"ROUND TRIP {name}\n{printed}")
    spec = set(re.findall(r"^\| `([RG]\d{3})` ", (HERE / "../../docs/syntax.md").read_text(encoding="utf-8"), flags=re.M))
    for c in sorted(spec ^ codes): bad += 1; print(f"error code {c} is not in both the spec and the tests")
    # Damaged input must give a tree or a listed error, never a crash.
    rng = random.Random(1); fuzz = 20000
    for _ in range(fuzz):
        s = list(rng.choice(sources))
        for _ in range(rng.randint(1, 4)):
            k = rng.randint(0, len(s)); s[k:k + rng.randint(0, 2)] = rng.choice(["", " ", "\n", "\n  ", ":", ":\n", "(", ")", ",", "<", ">", "$", '"', "x", "1", "->", "if", "else", "?", "??", "is", "error", "=>", "!", "!:\n  ", "@", "{", "}", "then"])
        s = "".join(s)
        try:
            first = outcome(lambda x: read(x).dump(), s); outcome(parse, s)
            if first.startswith("tree") and outcome(lambda x: read(x).dump(), show(read(s).kids, 0)) != first:
                raise AssertionError("round trip")
        except Exception as e: bad += 1; print(f"CRASH {type(e).__name__} {e} on {s!r}"); break
    print(f"{total} cases, {trips} round trips, {fuzz} damaged inputs, {bad} problems")
    return bad > 0

if __name__ == "__main__": sys.exit(main())
