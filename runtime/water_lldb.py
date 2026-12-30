# SPDX-License-Identifier: MIT-0

# Shows Water values in LLDB the way that Water prints them. Load it with: command script import water_lldb.py
# It fits the types that compiler/debug.water describes. The compiler has this file inside; `water lldb` writes it to its cache.
import json
import os
import re
import select
import struct
import subprocess
import time

import lldb

LONGEST = 200  # how much of a value stands in one line
MOST = 1 << 32  # a length above this comes from memory that holds no value yet
UNREADABLE = "<not readable>"


def raw(v):
    return v.GetNonSyntheticValue()


def number(v, name):
    return raw(v).GetChildMemberWithName(name).GetValueAsSigned(-1)


def name_of(t):
    # Without its qualifiers, a type that is an address would lose its name.
    return t.GetName() or ""


# ---- which type is which. A name ends the question: no type of C has such a name or such fields.


def fields(t):
    t = t.GetUnqualifiedType()
    return [t.GetFieldAtIndex(i).GetName() for i in range(t.GetNumberOfFields())] if t.IsAggregateType() else []


def is_str(t, _=None):
    return name_of(t) == "Str" and fields(t) == ["data", "len"]


def is_list(t, _=None):
    return name_of(t).startswith("[") and fields(t) == ["data", "len", "cap"]


def is_soa(t, _=None):
    return name_of(t).startswith("SoA<") and fields(t) == ["data", "len", "cap"]


def is_map(t, _=None):
    return name_of(t).startswith("Map<") and fields(t)[:1] == ["entries"]


def is_union(t, _=None):
    return " | " in name_of(t) and fields(t) == ["tag", "value"]


def is_function(t, _=None):
    return name_of(t).startswith("(fn(") and fields(t) == ["code", "env"]


# `fs.limit(read: "a/**")` is a struct until something takes it as an `Fs`.
def is_limited(t, _=None):
    return name_of(t).startswith("limited ") and fields(t)[:1] == ["inner"]


def is_capability(t, _=None):
    return name_of(t).startswith("cap ") and not fields(t) or is_limited(t)


# Capabilities and channels have nothing inside that a program could see.
def is_closed(t, _=None):
    return name_of(t).startswith(("cap ", "Chan<")) and not fields(t)


def is_array(t, _=None):
    return t.GetUnqualifiedType().IsArrayType()


def is_struct(t, _=None):
    t = t.GetUnqualifiedType()
    if t.GetTypeClass() != lldb.eTypeClassStruct or not name_of(t):
        return False
    return not any(f(t) for f in (is_str, is_list, is_soa, is_map, is_union, is_function, is_limited))


# ---- values as text


def quoted(s, quote):
    out = ""
    for c in s:
        if c == "\n":
            out += "\\n"
        elif c == "\t":
            out += "\\t"
        elif c == "\r":
            out += "\\r"
        elif c in "\\" + quote:
            out += "\\" + c
        elif ord(c) < 32 or ord(c) == 127:
            out += "\\x%02x" % ord(c)
        else:
            out += c
    return quote + out + quote


def text(v, limit):
    n = number(v, "len")
    if n == 0:
        return '""'
    if n < 0 or n > MOST:
        return UNREADABLE
    error = lldb.SBError()
    at = raw(v).GetChildMemberWithName("data").GetValueAsUnsigned(0)
    data = v.GetProcess().ReadMemory(at, min(n, limit), error)
    if not error.Success() or data is None:
        return UNREADABLE
    s = quoted(data.decode("utf-8", "ignore" if n > limit else "replace"), '"')
    return s + "..." if n > limit else s


def join(start, parts, end, room):
    out = start
    for i, part in enumerate(parts):
        if i > 0:
            out += ", "
        if len(out) >= room:
            return out + "..." + end
        out += part(room - len(out))
    return out + end


def show(v, room=LONGEST):
    if room <= 0:
        return "..."
    if is_closed(v.GetType()):
        return name_of(v.GetType())
    t = v.GetType().GetUnqualifiedType()
    if is_str(t):
        return text(v, max(room, 8))
    if is_union(t):
        m = member(v)
        return show(m, room) if m else UNREADABLE
    if is_list(t) or is_soa(t) or is_map(t):
        c = children(v)
        n = c.num_children()
        if n < 0:
            return UNREADABLE
        if is_map(t):
            return join("{", (lambda r, i=i: entry(c.element(i), r) for i in range(n)), "}", room)
        return join("[", (lambda r, i=i: show(c.element(i), r) for i in range(n)), "]", room)
    if is_array(t):
        r = raw(v)
        return join("[", (lambda k, i=i: show(r.GetChildAtIndex(i), k) for i in range(r.GetNumChildren())), "]", room)
    if is_function(t):
        a = v.GetTarget().ResolveLoadAddress(raw(v).GetChildMemberWithName("code").GetValueAsUnsigned(0))
        line = a.GetLineEntry()
        return "fn at %s:%d" % (line.GetFileSpec().GetFilename(), line.GetLine()) if line.IsValid() else "fn"
    if t.GetTypeClass() == lldb.eTypeClassStruct:
        r = raw(v)
        n = r.GetNumChildren()
        if n == 0:
            return name_of(t)
        return join(name_of(t) + "(", (lambda k, i=i: field(r.GetChildAtIndex(i), k) for i in range(n)), ")", room)
    return simple(v, t)


def field(v, room):
    return "%s: %s" % (v.GetName(), show(v, room))


def entry(v, room):
    r = raw(v)
    return "%s: %s" % (show(r.GetChildMemberWithName("key"), room), show(r.GetChildMemberWithName("value"), room))


def simple(v, t):
    name = name_of(t)
    if name == "Char":
        n = v.GetValueAsUnsigned(0)
        return quoted(chr(n), "'") if n < 0x110000 else UNREADABLE
    if name in ("F32", "F64"):
        data = v.GetData()
        error = lldb.SBError()
        n = data.GetFloat(error, 0) if name == "F32" else data.GetDouble(error, 0)
        return decimal(n, name == "F32") if error.Success() else UNREADABLE
    # LLDB takes a number of one byte for a letter.
    if name in ("I8", "U8"):
        n = v.GetValueAsUnsigned(0) & 255
        return str(n - 256 if name == "I8" and n > 127 else n)
    return v.GetValue() or ""


# The shortest text that gives the same number back, as the runtime writes it
def decimal(n, single):
    if n != n or n in (float("inf"), float("-inf")) or n == 0:
        return str(n)
    for places in range(17):
        s = "%.*e" % (places, abs(n))
        if (struct.unpack("f", struct.pack("f", float(s)))[0] if single else float(s)) == abs(n):
            break
    digits, e = s.split("e")
    digits, e = digits.replace(".", ""), int(e)
    if e < -5 or e > 16:
        s = "%s.%se%d" % (digits[0], digits[1:] or "0", e)
    elif e < 0:
        s = "0." + "0" * (-1 - e) + digits
    else:
        digits = digits.ljust(e + 1, "0")
        s = digits[: e + 1] + "." + (digits[e + 1 :] or "0")
    return "-" + s if n < 0 else s


def summary(v, _):
    try:
        if is_capability(v.GetType()):
            return ", ".join(what if name == v.GetName() else "%s: %s" % (name[len(v.GetName()) + 1 :], what) for name, what in capabilities_in(v)) or UNREADABLE
        return show(v)
    except Exception:
        return UNREADABLE


# ---- capabilities
# One is the address of a list: what its functions need, and then their addresses. The names of the functions tell where it comes from.

# What each can limit, in the order of the fields of `FsLimit` and the others in the prelude
LIMITS = {
    "Fs": ("read", "write"),
    "Net": ("connect", "listen"),
    "Stdio": ("stdin", "stdout", "stderr"),
    "Env": ("read", "args"),
    "Proc": ("exec", "exit"),
    "Clock": ("monotonic_only",),
}


# The name and the text for a capability, or for each one in a bundle. Before its declaration has run, there is none.
def capabilities_in(v):
    if is_limited(v.GetType()):
        name = name_of(v.GetType())[8:]
        what = limits(v.GetTarget(), raw(v).GetLoadAddress(), name)
        return [(v.GetName(), ", ".join([name] + what))] if what is not None else []
    at = v.GetValueAsUnsigned(0)
    parts = v.GetType().GetCanonicalType().GetPointeeType()
    if parts.GetNumberOfFields():
        out = []
        for i in range(parts.GetNumberOfFields()):
            f = parts.GetFieldAtIndex(i)
            for name, what in capabilities_in(v.CreateValueFromAddress(f.GetName(), at + f.GetOffsetInBytes(), f.GetType())):
                out.append(("%s.%s" % (v.GetName(), name), what))
        return out
    what = capability(v.GetTarget(), at)
    # `Fs` of `cap Fs.limit(read: "a/**")`
    name = re.split(r"\.(?=[a-z_]+\()", name_of(v.GetType())[4:])[0]
    return [(v.GetName(), ", ".join([name] + what))] if what is not None else []


def word(target, at):
    error = lldb.SBError()
    n = target.GetProcess().ReadPointerFromMemory(at, error)
    return n if error.Success() else 0


# What one of the prelude's structs for limits allows. The rules of a list have a zero between them.
def limits(target, at, name):
    out = []
    for i, key in enumerate(LIMITS[name]):
        error = lldb.SBError()
        n = word(target, at + 16 + 24 * i)
        rules = target.GetProcess().ReadMemory(word(target, at + 8 + 24 * i), min(n, 10000), error) if n else b""
        if not error.Success():
            return None
        rules = (rules or b"").decode("utf-8", "replace").split("\0")
        if rules == ["true"]:
            out.append(key)
        elif rules != [""]:
            out.append(key + " " + " or ".join(quoted(r, '"') for r in rules))
    inner = capability(target, word(target, at))
    if inner is None:
        return None
    # A limit of a limit: both hold. Often they are the same.
    if inner == out:
        return out
    return (out or ["nothing allowed"]) + (["within " + inner[0]] + inner[1:] if inner else [])


def capability(target, at):
    symbol = target.ResolveLoadAddress(word(target, at + 8)).GetSymbol()
    name = (symbol.GetName() or "").lstrip("$")
    limit = re.match(r"limit_(\w+?)_", name)
    if limit and limit.group(1) in LIMITS:
        return limits(target, word(target, at), limit.group(1))
    if name.startswith("w_native_"):
        return []
    of = re.match(r"impl\d+_(.*)", name)
    if of:
        found = target.FindSymbols(of.group(1), lldb.eSymbolTypeCode)
        if found:
            at = found[0].GetSymbol().GetStartAddress()
            name = (at.GetFunction().GetName() or "").rpartition(".")[0] or "struct"
            return ["%s at %s" % (name, line_of(at))]
        return ["struct"]
    if name.startswith("handler"):
        return ["handler at " + line_of(symbol.GetStartAddress())]
    return None


def line_of(address):
    line = address.GetLineEntry()
    return "%s:%d" % (line.GetFileSpec().GetFilename(), line.GetLine())


# Those that a function has: from its parameters, from `with`, and from the code around it
def capabilities(frame):
    out = {}
    for v in frame.GetVariables(True, True, False, True):
        if is_capability(v.GetType()):
            for name, what in capabilities_in(v):
                out.setdefault(name, what)
    return out


# ---- values that open


# The value that a union holds
def member(v):
    r = raw(v)
    tag = r.GetChildMemberWithName("tag")
    name = tag.GetValue()
    m = r.GetChildMemberWithName("value").GetChildMemberWithName(name) if name else None
    return m if m and m.IsValid() else None


class List:
    def __init__(self, v, _=None):
        self.v = v
        self.update()

    def update(self):
        self.data = raw(self.v).GetChildMemberWithName("data")
        self.of = self.data.GetType().GetPointeeType()
        self.at = self.data.GetValueAsUnsigned(0)
        self.size = self.of.GetByteSize()
        self.n = number(self.v, "len")
        # Before its declaration has run, a variable holds anything.
        if self.n < 0 or self.n > MOST or self.n > number(self.v, "cap") >= 0 and number(self.v, "cap") > 0:
            self.n = -1
        return False

    def num_children(self, _=None):
        return self.n

    def has_children(self):
        return self.n > 0

    def get_child_index(self, name):
        try:
            return int(name.strip("[]"))
        except ValueError:
            return -1

    def element(self, i):
        return self.v.CreateValueFromAddress("[%d]" % i, self.at + i * self.size, self.of)

    def get_child_at_index(self, i):
        return self.element(i) if 0 <= i < self.n else None


# Each field has a part of the memory for itself.
class Soa(List):
    def element(self, i):
        cap = number(self.v, "cap")
        out = bytearray(self.size)
        column = 0
        for k in range(self.of.GetNumberOfFields()):
            f = self.of.GetFieldAtIndex(k)
            n = f.GetType().GetByteSize()
            error = lldb.SBError()
            part = self.v.GetProcess().ReadMemory(self.at + column * cap + i * n, n, error) if n else b""
            if error.Success() and part:
                out[f.GetOffsetInBytes() : f.GetOffsetInBytes() + n] = part
            column += n
        p = self.v.GetProcess()
        data = lldb.SBData()
        data.SetData(lldb.SBError(), bytes(out), p.GetByteOrder(), p.GetAddressByteSize())
        return self.v.CreateValueFromData("[%d]" % i, data, self.of)


class Entries(List):
    def update(self):
        self.map = self.v
        self.v = raw(self.map).GetChildMemberWithName("entries")
        List.update(self)
        self.v = self.map
        self.entries = raw(self.map).GetChildMemberWithName("entries")
        return False

    def element(self, i):
        return self.entries.CreateValueFromAddress("[%d]" % i, self.at + i * self.size, self.of)

    def get_child_at_index(self, i):
        if not 0 <= i < self.n:
            return None
        e = raw(self.element(i))
        value = e.GetChildMemberWithName("value")
        name = "[%s]" % show(e.GetChildMemberWithName("key"), 60)
        return self.entries.CreateValueFromAddress(name, value.GetLoadAddress(), value.GetType())


# A union opens as the value in it.
class Union:
    def __init__(self, v, _=None):
        self.v = v
        self.update()

    def update(self):
        self.m = member(self.v)
        if self.m:
            t = self.m.GetType().GetUnqualifiedType()
            c = children(self.m)
            self.inner = c if c else None if is_str(t) or is_function(t) else raw(self.m)
        else:
            self.inner = None
        return False

    def num_children(self, _=None):
        if self.inner is None:
            return 0
        return max(self.inner.num_children(), 0) if hasattr(self.inner, "num_children") and not isinstance(self.inner, lldb.SBValue) else self.inner.GetNumChildren()

    def has_children(self):
        return self.num_children() > 0

    def get_child_index(self, name):
        if self.inner is None:
            return -1
        return self.inner.GetIndexOfChildWithName(name) if isinstance(self.inner, lldb.SBValue) else self.inner.get_child_index(name)

    def get_child_at_index(self, i):
        if self.inner is None:
            return None
        return self.inner.GetChildAtIndex(i) if isinstance(self.inner, lldb.SBValue) else self.inner.get_child_at_index(i)


# A text or a function is one value.
class Closed:
    def __init__(self, v, _=None):
        pass

    def num_children(self, _=None):
        return 0

    def has_children(self):
        return False

    def get_child_index(self, name):
        return -1

    def get_child_at_index(self, i):
        return None


def children(v):
    t = v.GetType().GetUnqualifiedType()
    for fits, how in ((is_list, List), (is_soa, Soa), (is_map, Entries), (is_union, Union)):
        if fits(t):
            return how(v)
    return None


# ---- expressions
# The compiler that built the program makes a small program of an expression, which gets copies of the memory that it asks for. So the
# one that is being debugged only stands still. `runtime/probe.c` is the other side.

PATIENCE = 5  # seconds for one answer
KEPT = 24  # programs that wait for the same question again
ANSWER = 0


class Cannot(Exception):
    pass


# The place is not in a program of Water, or in one that was built without this.
class Foreign(Cannot):
    pass


class Helper:
    def __init__(self, exe):
        self.exe = exe
        self.child = None

    def close(self):
        if self.child:
            self.child.kill()
            self.child.communicate()
            self.child = None

    def read(self, n, end):
        out = b""
        fd = self.child.stdout.fileno()
        while len(out) < n:
            left = end - time.time()
            if left <= 0 or not select.select([fd], [], [], left)[0]:
                self.close()
                raise Cannot("no answer within %d seconds" % PATIENCE)
            part = os.read(fd, n - len(out))
            if not part:
                raise EOFError
            out += part
        return out

    def ask(self, process, places):
        if not self.child:
            pipe = subprocess.PIPE
            self.child = subprocess.Popen([self.exe], stdin=pipe, stdout=pipe, stderr=pipe, env={}, bufsize=0, start_new_session=True)
        end = time.time() + PATIENCE
        try:
            self.child.stdin.write(struct.pack("=q%dQ" % len(places), len(places), *places))
            while True:
                kind, a, n = struct.unpack("=qqq", self.read(24, end))
                if kind == ANSWER:
                    return self.read(n, end).decode("utf-8", "replace") + ("..." if a else "")
                error = lldb.SBError()
                data = process.ReadMemory(a & 0xFFFFFFFFFFFFFFFF, n, error)
                fine = error.Success() and data is not None and len(data) == n
                self.child.stdin.write(struct.pack("=q", int(fine)) + (data if fine else b""))
        except (EOFError, BrokenPipeError):
            child, self.child = self.child, None
            said = child.communicate()[1].decode("utf-8", "replace").strip()
            if child.returncode == 102:
                raise Cannot("a variable has no value here yet")
            if child.returncode == 103:
                raise Cannot("this uses something that only works inside of the program, such as a function value or a channel")
            if child.returncode == 104:
                raise Cannot("this needs too much memory of the program")
            raise Cannot(said.split(": ", 1)[-1] if "panic: " in said else said or "the expression crashed, perhaps because it recurses too deeply")


made = {}  # what the compiler said, by question
helpers = {}  # by path, the last used one at the end


# How the compiler was called for the program: its path, the folder, a sum of the source, and the arguments
def built(target, module):
    symbols = module.FindSymbols("water_built") if module.IsValid() else None
    if not symbols:
        raise Foreign("this place is not in a Water program")
    error = lldb.SBError()
    out = b""
    at = symbols[0].GetSymbol().GetStartAddress()
    size = symbols[0].GetSymbol().GetEndAddress().GetFileAddress() - at.GetFileAddress()
    out = target.ReadMemory(at, max(size, 1), error)
    if not error.Success() or not out:
        raise Foreign("the program does not say how it was built")
    return out.split(b"\0")[0].decode("utf-8", "replace").split("\n")


def compiled(target, address, line, kind, text):
    symbol = address.GetSymbol()
    module = address.GetModule()
    folder = line.GetFileSpec().GetDirectory()
    where = (folder + "/" if folder else "") + (line.GetFileSpec().GetFilename() or "")
    if not symbol.IsValid() or not where:
        raise Foreign("this place is not in a Water program")
    how = built(target, module)
    key = (tuple(how), symbol.GetName(), line.GetLine(), line.GetColumn(), kind, text)
    if key not in made:
        water, folder, stamp, args = how[0], how[1], how[2], how[3:]
        command = [water, "probe", symbol.GetName().lstrip("$"), where, str(line.GetLine()), str(line.GetColumn()), kind, stamp, text] + args
        try:
            p = subprocess.run(command, cwd=folder, env=dict(os.environ, PWD=folder), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)
        except (OSError, subprocess.TimeoutExpired) as e:
            raise Cannot("cannot run the compiler: %s" % e)
        try:
            made[key] = json.loads(p.stdout.decode("utf-8", "replace"))
        except ValueError:
            raise Cannot((p.stderr or p.stdout).decode("utf-8", "replace").strip() or "the compiler stopped")
    out = made[key]
    if "error" in out:
        raise Cannot(out["error"])
    return out


def place_of(frame, name, kind):
    if kind == "()":
        return 1  # It has no memory.
    v = frame.FindVariable(name)
    if not v.IsValid() or name_of(v.GetType()) != kind:
        # Another one with the same name, of an outer block or of a macro
        v = None
        for x in frame.GetVariables(True, True, False, True):
            if x.GetName() == name and name_of(x.GetType()) == kind:
                v = x
                break
    at = raw(v).GetLoadAddress() if v else lldb.LLDB_INVALID_ADDRESS
    if at == lldb.LLDB_INVALID_ADDRESS:
        raise Cannot("the debugger does not see `%s` here" % name)
    return at


# The value of an expression as Water writes it. `kind` is `value`, `condition` for a `Bool`, or `text`, whose result has no quotes.
def evaluate(frame, text, kind="value"):
    thread = frame.GetThread()
    process = thread.GetProcess()
    what = compiled(process.GetTarget(), frame.GetPCAddress() if frame.GetFrameID() == 0 else caller(frame), frame.GetLineEntry(), kind, text)
    places = [place_of(frame, name, of) for name, of in what["vars"]]
    helper = helpers.pop(what["exe"], None) or Helper(what["exe"])
    helpers[what["exe"]] = helper
    while len(helpers) > KEPT:
        helpers.pop(next(iter(helpers))).close()
    return helper.ask(process, places)


# A call can be the last instruction of its function, and the frame goes on after it.
def caller(frame):
    at = frame.GetPCAddress()
    return lldb.SBAddress(at.GetLoadAddress(frame.GetThread().GetProcess().GetTarget()) - 1, frame.GetThread().GetProcess().GetTarget())


# ---- breakpoints that ask something


# By number: a condition, a text to write instead of stopping, and how many times to go on before
class Rule:
    def __init__(self, condition, message, hits):
        self.condition, self.message, self.hits = condition, message, hits
        self.seen = 0


rules = {}
trouble = ""  # why the last breakpoint could not decide


# `total: {xs.len()}` as a text of Water
def as_text(message):
    out = '"['
    depth = 0
    for c in message:
        depth += (c == "{") - (c == "}")
        out += "\\" + c if depth == 0 and c in '"\\' else c
    return out + ']"'


def decide(frame, location, _extra, _internal=None):
    global trouble
    trouble = ""
    rule = rules.get(location.GetBreakpoint().GetID())
    if not rule:
        return True
    asked = rule.condition
    try:
        if asked and evaluate(frame, asked, "condition") == "false":
            return False
        rule.seen += 1
        if rule.seen < rule.hits:
            return False
        if rule.message:
            asked = rule.message
            print(evaluate(frame, as_text(asked), "text"))
            return False
    except Cannot as e:
        trouble = "`%s`: %s" % (asked, e)
        print("cannot decide whether to stop, " + trouble)
    return True


# Sets a rule for a breakpoint, or takes it away, and says what is wrong with it.
def set_rule(target, number, condition, message="", hits=0):
    b = target.FindBreakpointByID(number)
    if not b.IsValid():
        return "there is no breakpoint %d" % number
    if not (condition or message or hits):
        if rules.pop(number, None):
            b.SetCondition("")
        return ""
    rules[number] = Rule(condition, message, hits)
    b.SetScriptCallbackFunction(__name__ + ".decide")
    b.SetCondition("")
    for i in range(b.GetNumLocations()):
        at = b.GetLocationAtIndex(i).GetAddress()
        for text, kind in ((condition, "condition"), (as_text(message) if message else "", "text")):
            try:
                if text:
                    compiled(target, at, at.GetLineEntry(), kind, text)
            except Cannot as e:
                return str(e)
    return ""


# What an editor asks, as JSON in hexadecimal digits, so that nothing in it needs quotes
def answer(question):
    q = json.loads(bytes.fromhex(question).decode("utf-8"))
    target = lldb.debugger.GetSelectedTarget()
    if "rules" in q:
        return [set_rule(target, *r) for r in q["rules"]]
    if "trouble" in q:
        return trouble
    frame = target.GetProcess().GetSelectedThread().GetSelectedFrame()
    if "capabilities" in q:
        return list(capabilities(frame).items())
    text = q["text"].strip()
    try:
        held = capabilities(frame).get(text)
        if held:
            return {"value": held}
        # LLDB can open the value of a variable.
        parts = text.split(".")
        if all(p.isidentifier() for p in parts) and frame.FindVariable(parts[0]).IsValid() and frame.GetValueForVariablePath(text).IsValid():
            return {"variable": True}
        return {"value": evaluate(frame, text)}
    except Foreign:
        return {"foreign": True}
    except Cannot as e:
        return {"error": str(e)}


def command_water(debugger, text, result, _):
    frame = debugger.GetSelectedTarget().GetProcess().GetSelectedThread().GetSelectedFrame()
    try:
        result.AppendMessage(evaluate(frame, text.strip()))
    except Cannot as e:
        result.SetError(str(e))


def command_when(debugger, text, result, _):
    number, _, condition = text.strip().partition(" ")
    wrong = set_rule(debugger.GetSelectedTarget(), int(number), condition) if number.isdigit() else "write the number of a breakpoint and a condition"
    if wrong:
        result.SetError(wrong)


why = ""  # the message of the last panic


# For a breakpoint at `rt_fail`, which every panic goes through: says why, because the program has not printed it yet.
def panicked(frame, _location, _extra, _internal=None):
    error = lldb.SBError()
    at, message, size = (frame.FindRegister("arg%d" % n).GetValueAsUnsigned(0) for n in (1, 2, 3))
    process = frame.GetThread().GetProcess()
    place = process.ReadCStringFromMemory(at, 1000, error)
    text = process.ReadMemory(message, min(size, 1000), error) if size else b""
    global why
    why = (text or b"").decode("utf-8", "replace")
    print("%s: panic: %s" % (place, why))
    return True


def __lldb_init_module(debugger, _):
    me = __name__
    run = debugger.HandleCommand
    for name in ("str", "list", "soa", "map", "union", "function", "array", "struct"):
        run("type summary add -w water -e -F %s.summary --recognizer-function %s.is_%s" % (me, me, name))
    run("type summary add -w water -v -F %s.summary --recognizer-function %s.is_closed" % (me, me))
    run("type summary add -w water -F %s.summary --recognizer-function %s.is_limited" % (me, me))
    run("type synthetic add -w water -l %s.Closed --recognizer-function %s.is_limited" % (me, me))
    for name, how in (("str", "Closed"), ("function", "Closed"), ("list", "List"), ("soa", "Soa"), ("map", "Entries"), ("union", "Union")):
        run("type synthetic add -w water -l %s.%s --recognizer-function %s.is_%s" % (me, how, me, name))
    for name in ("Char", "F32", "F64", "I8", "U8"):
        run("type summary add -w water -v -F %s.summary %s" % (me, name))
    run("type category enable water")
    run("command script add -o -f %s.command_water -h 'The value of an expression of Water: water users.len() + 1' water" % me)
    run("command script add -o -f %s.command_when -h 'Stops at a breakpoint only if a condition of Water is true: water-when 1 n > 3' water-when" % me)
    # Code without a source is the runtime, or a step between a capability and its `impl`.
    run("settings set target.process.thread.step-out-avoid-nodebug true")
