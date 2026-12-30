#!/usr/bin/env python3
"""Checks tests/syntax against a direct transcription of docs/syntax.md.

This is a test oracle, not the compiler front end. Run: python3 check.py
"""
import pathlib, random, re, sys

HERE = pathlib.Path(__file__).parent

class Err(Exception):
    def __init__(self, code, pos): self.code, self.pos = code, pos

class N:
    """kind: id num str char op dir | parens brackets braces angles | block | group"""
    def __init__(self, kind, pos, text=None, kids=None):
        self.kind, self.pos, self.text, self.kids = kind, pos, text, kids
    def dump(self):
        if self.kids is None: return self.text
        return "(" + " ".join([self.kind] + [k.dump() for k in self.kids]) + ")"

# ---------------------------------------------------------------- reader

OPS = ("<<= >>= ..= -> == != <= >= << >> .. += -= *= /= %= &= |= ^= "
       "+ - * / % = < > ! & | ^ ~ . ? $ :").split()
OPEN = {"(": "parens", "[": "brackets", "{": "braces"}
CLOSE = {"parens": ")", "brackets": "]", "braces": "}", "angles": ">"}
NUM = re.compile(r"0x[0-9A-Fa-f]+(_[0-9A-Fa-f]+)*|0o[0-7]+(_[0-7]+)*|0b[01]+(_[01]+)*"
                 r"|(0|[1-9][0-9]*(_[0-9]+)*)(\.[0-9]+(_[0-9]+)*)?([eE][+-]?[0-9]+)?")
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")

class Reader:
    def __init__(self, src):
        self.s, self.i, self.line, self.start = src, 0, 1, 0
        self.indent = 0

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
        return N("top", (1, 1), kids=self.lines(1, [], False))

    def lines(self, col, outer, inside):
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

    def op_here(self): return any(self.s.startswith(o, self.i) for o in OPS)

    def term(self, nodes, base, outer, inside):
        """Reads one node. True when it was a block."""
        c, pos = self.ch(), self.pos()
        if c in "\0\r\ufeff": raise Err("R001", pos)
        if c in OPEN: nodes.append(self.bracket(OPEN[c])); return False
        if c in ")]}": raise Err("R010", pos)
        if c in "@;`\\": raise Err("R015", pos)
        if c in "\"'": nodes.append(self.quoted(c)); return False
        if c in "0123456789": nodes.append(self.number()); return False
        if c == "#":
            m = IDENT.match(self.s, self.i + 1); self.i = m.end()
            nodes.append(N("dir", pos, "#" + m[0])); return False
        if m := IDENT.match(self.s, self.i):
            self.i = m.end(); nodes.append(N("id", pos, m[0])); return False
        if c == "<" and self.i > 0 and nodes and nodes[-1].kind == "id" \
                and re.match(r"\w", self.s[self.i - 1]) and re.match(r"[A-Za-z_(\[$]", self.ch(1)):
            nodes.append(self.bracket("angles")); return False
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

    def bracket(self, kind):
        pos, closer, groups = self.pos(), CLOSE[kind], []
        self.i += 1
        nodes, gpos, base, ended = [], None, 0, False
        angle = kind == "angles"
        while True:
            self.inline_space()
            if self.at_eol():
                if angle or not self.next_line(): raise Err("R009", pos)
            c = self.ch()
            if c == closer:
                self.i += 1
                if nodes: groups.append(N("group", gpos, kids=nodes))
                return N(kind, pos, kids=groups)
            if c == ",":
                if not nodes: raise Err("R012", self.pos())
                groups.append(N("group", gpos, kids=nodes)); nodes, ended = [], False
                self.i += 1; continue
            if c in ")]}": raise Err("R009", pos) if angle else Err("R010", self.pos())
            if ended: raise Err("R013", self.pos())
            if not nodes: gpos, base = self.pos(), self.indent
            if angle and c == ":" and re.match(r":[ \t]*(#[^A-Za-z_]|#?\r?\n|#?$)", self.s[self.i:]):
                raise Err("R009", pos)
            ended = self.term(nodes, base, [], True)

    def number(self):
        pos, m = self.pos(), NUM.match(self.s, self.i)
        self.i = m.end()
        if re.match(r"[A-Za-z0-9_]", self.ch()): raise Err("R005", pos)
        return N("num", pos, m[0])

    def quoted(self, q):
        pos, b = self.pos(), self.i
        if self.s.startswith('"""', b): raise Err("R015", pos)
        self.i += 1; n = 0
        while self.ch() != q:
            if self.at_eol(): raise Err("R003", pos)
            if self.ch() in "\0\r\ufeff": raise Err("R001", self.pos())
            if self.ch() == "\\":
                m = re.compile(r"\\(?:[nrt0\\\"']|x[0-7][0-9A-Fa-f]|u\{([0-9A-Fa-f]{1,6})\})").match(self.s, self.i)
                if not m or (m[1] and (int(m[1], 16) > 0x10FFFF or 0xD800 <= int(m[1], 16) < 0xE000)):
                    raise Err("R004", self.pos())
                self.i = m.end()
            else: self.i += 1
            n += 1
        self.i += 1
        if q == "'" and n != 1: raise Err("R014", pos)
        return N("str" if q == '"' else "char", pos, self.s[b:self.i])

def read(src): return Reader(src).top()

# ---------------------------------------------------------------- printer

def show(groups, ind):
    return "".join(" " * ind + line(g, ind) + "\n" for g in groups)

def line(g, ind):
    out = ""
    for k in g.kids:
        if k.kind == "block":
            out += ":\n" + show(k.kids, ind + 2).rstrip("\n")
        elif k.kind == "angles":
            body = ", ".join(line(x, ind) for x in k.kids)
            out += "<" + body + (" >" if body.endswith("-") else ">")   # `->` would be one atom
        elif k.kids is not None:
            o = {v: a for a, v in OPEN.items()}[k.kind]
            parts, body = [line(x, ind) for x in k.kids], ""
            for p, x in zip(parts, k.kids):
                body += p
                if x is not k.kids[-1]: body += ("\n" + " " * ind if x.kids[-1].kind == "block" else "") + ","
            out += (" " if out else "") + o + body + CLOSE[k.kind]
        else: out += (" " if out else "") + k.text
    return out

# ---------------------------------------------------------------- core grammar

RESERVED = set("""and arena as break cap comptime const continue else false fn for if import in inout let
macro match not or quote return sink struct test true type var while with""".split())
MODES = {"let", "inout", "sink"}
ASSIGN = {"=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="}
BIN = [["or"], ["and"], None, ["==", "!=", "<", "<=", ">", ">="], ["..", "..="], ["|"], ["^"],
       ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]

def S(*xs): return "(" + " ".join(x for x in xs if x is not None) + ")"

class P:
    """Parses the nodes of one group. sibs/idx give access to a following `else` group."""
    def __init__(self, nodes, pos, sibs=None, idx=0):
        self.n, self.p, self.gpos, self.sibs, self.idx = nodes, 0, pos, sibs, idx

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
        self.fail("G006", self.peek().pos if self.is_(":") else self.gpos if not self.peek() else None)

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

    def item(self):
        t = self.peek()
        if t.kind == "dir" and t.text == "#import":
            self.p += 1
            if not self.kind("str"): self.fail("G007")
            f = self.take().text; r = S("cimport", f, *self.as_()); self.done(); return r
        if t.kind != "id": self.fail("G001")
        w = t.text
        if w == "import": self.p += 1; r = S("import", self.path(), *self.as_()); self.done(); return r
        if w == "fn": self.p += 1; return self.fn()
        if w == "struct":
            self.p += 1; nm = self.name(); g = self.generics()
            r = S("struct", nm, g, self.body(lambda gs: " ".join(P(x.kids, x.pos).member() for x in gs)))
            self.done(); return r
        if w == "cap":
            self.p += 1; nm = self.name(); g = self.generics()
            if not g and self.eat("="):
                ms = [self.path()]
                while self.eat("+"): ms.append(self.path())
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
            for g in self.take().kids:
                if len(g.kids) != 1: raise Err("G007", g.pos)
                ps.append(P(g.kids, g.pos).name())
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
    def member(self):
        if self.eat("fn"): return self.fn()
        if self.kind("id") and self.peek().text in RESERVED: self.fail("G011")
        if not (self.kind("id") and self.is_(":", 1)): self.fail("G007")
        nm = self.name(); self.p += 1; t = self.type()
        r = S("field", nm, t, self.expr() if self.eat("=") else None); self.done(); return r
    def decl(self):
        nm = self.name(); t = S(":", self.type()) if self.eat(":") else None
        if not self.eat("="): self.fail("G002")
        return nm, t, self.expr()

    # types
    def type(self):
        ts = [self.type1()]
        while self.eat("|"): ts.append(self.type1())
        return ts[0] if len(ts) == 1 else S("union", *ts)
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
            return S("cap", S("inst", p, *self.typeargs()) if self.kind("angles") else p)
        if self.eat("fn"):
            if not self.kind("parens"): self.fail("G003")
            ps = [self.sub(g, P.moded) for g in self.take().kids]
            return S("fntype", S(*ps), self.result())
        if t.kind != "id" or t.text in RESERVED: self.fail("G003")
        if self.kind("parens", 1):
            nm = self.name(); return S("typecall", nm, self.take().dump())
        return self.inst()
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
        if not (self.kind("id") and self.peek().text not in RESERVED and self.n[-1].kind == "block"): return False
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
        if w in ("let", "var"): self.p += 1; r = S(w, *self.decl())
        elif w == "return": self.p += 1; r = S(w, self.expr() if self.peek() else None)
        elif w in ("break", "continue"): self.p += 1; r = S(w)
        elif w == "while": self.p += 1; r = S(w, self.expr(), self.body())
        elif w == "for":
            self.p += 1; nm = self.name()
            if not self.eat("in"): self.fail("G005")
            r = S(w, nm, self.expr(), self.body())
        elif w == "arena":
            self.p += 1
            if not self.kind("id"): self.fail("G012", t.pos)
            r = S(w, self.name(), self.body())
        elif w == "with":
            self.p += 1; nm = self.name()
            if not self.eat(":"): self.fail("G005")
            c = self.inst()
            r = S(w, nm, c, self.expr()) if self.eat("=") else S(w, nm, c, self.body(lambda gs: " ".join(P(x.kids, x.pos).handler_fn() for x in gs)))
        elif w == "else": self.fail("G008")
        else:
            b = self.p; r = self.expr()
            if self.kind("op") and self.peek().text in ASSIGN:
                if not self.place(self.n[b:self.p]): self.fail("G013", t.pos)
                r = S(self.take().text, r, self.expr())
        self.done(); return r
    def place(self, ns):
        if ns[0].kind != "id" or ns[0].text in RESERVED: return False
        k = 1
        while k < len(ns):
            if ns[k].kind == "brackets": k += 1
            elif ns[k].text == "." and k + 1 < len(ns) and ns[k + 1].kind == "id": k += 2
            else: return False
        return True

    # expressions
    def expr(self, lv=0):
        if lv == len(BIN): return self.prefix()
        if BIN[lv] is None:
            return S("not", self.expr(lv)) if self.eat("not") else self.expr(lv + 1)
        a, n = self.expr(lv + 1), 0
        while self.peek() and self.peek().kind in ("op", "id") and self.peek().text in BIN[lv]:
            if n and lv in (3, 4): self.fail("G010")
            o = self.take().text; a = S(o, a, self.expr(lv + 1)); n += 1
        return a
    def prefix(self):
        for o, d in (("-", "neg"), ("~", "~"), ("&", "&")):
            if self.eat(o): return S(d, self.prefix())
        return self.postfix()
    def postfix(self):
        a = self.primary()
        while t := self.peek():
            if t.kind == "parens": self.p += 1; a = S("call", a, *[self.arg(g) for g in t.kids])
            elif t.kind == "brackets":
                if len(t.kids) != 1: self.fail("G007")
                self.p += 1; a = S("index", a, self.sub(t.kids[0], P.expr))
            elif t.kind == "angles": a = S("inst", a, *self.typeargs())
            elif self.eat("?"): a = S("?", a)
            elif self.eat("."):
                if not self.kind("id"): self.fail("G012")
                a = S(".", a, self.take().text)
            else: break
        return a
    def arg(self, g):
        q = P(g.kids, g.pos)
        if q.kind("id") and q.is_(":", 1):
            nm = q.take().text; q.p += 1; r = S(":", nm, q.expr())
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
        if self.is_("$"): self.fail("G009")
        if t.kind != "id": self.fail("G002")
        if t.text in ("true", "false") or t.text not in RESERVED: return self.take().text
        if self.eat("if"): return self.if_()
        if self.eat("match"): return S("match", self.expr(), self.body(lambda gs: self.arms(gs)))
        if self.eat("fn"): ps = self.params(); r = self.result(); return S("lambda", ps, r, self.body())
        if self.eat("comptime"):
            if self.kind("parens") and len(self.peek().kids) == 1:
                return S("comptime", self.sub(self.take().kids[0], P.expr))
            if self.kind("parens"): self.fail("G002")
            return S("comptime", self.body())
        if self.eat("quote"):
            return S("quote", self.body(lambda gs: N("block", t.pos, kids=gs).dump()))
        self.fail("G002")
    def if_(self):
        c, b, e = self.expr(), self.body(), None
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
    def pattern(self):
        if self.eat("_"): return "_"
        if a := self.lit():
            alts = [a]
            while self.eat("|"):
                a = self.lit()
                if not a: self.fail("G004")
                alts.append(a)
            return alts[0] if len(alts) == 1 else S("alt", *alts)
        if self.kind("id") and self.is_(":", 1):
            nm = self.name(); self.p += 1
            return S("bind", nm, "_" if self.eat("_") else self.type())
        t = self.peek()
        if not t or t.kind in ("op", "dir", "braces") or (t.kind == "id" and t.text in RESERVED - {"cap", "fn"}):
            self.fail("G004")
        return S("is", self.type())

def stmts(gs):
    out = []; i = 0
    while i < len(gs): q = P(gs[i].kids, gs[i].pos, gs, i); out.append(q.stmt()); i = q.idx + 1
    return out

def parse(src): return S("file", *[P(g.kids, g.pos).item() for g in read(src).kids])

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
            k = rng.randint(0, len(s)); s[k:k + rng.randint(0, 2)] = rng.choice(["", " ", "\n", "\n  ", ":", ":\n", "(", ")", ",", "<", ">", "$", '"', "x", "1", "->", "if", "else"])
        s = "".join(s)
        try:
            first = outcome(lambda x: read(x).dump(), s); outcome(parse, s)
            if first.startswith("tree") and outcome(lambda x: read(x).dump(), show(read(s).kids, 0)) != first:
                raise AssertionError("round trip")
        except Exception as e: bad += 1; print(f"CRASH {type(e).__name__} {e} on {s!r}"); break
    print(f"{total} cases, {trips} round trips, {fuzz} damaged inputs, {bad} problems")
    return bad > 0

if __name__ == "__main__": sys.exit(main())
