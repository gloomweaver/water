# Shows Water values in LLDB the way that Water prints them. Load it with: command script import water_lldb.py
# It fits the types that compiler/debug.water describes. The compiler has this file inside; `water lldb` writes it to its cache.
import struct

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


# Capabilities and channels have nothing inside that a program could see.
def is_closed(t, _=None):
    return name_of(t).startswith(("cap ", "Chan<")) and not fields(t)


def is_array(t, _=None):
    return t.GetUnqualifiedType().IsArrayType()


def is_struct(t, _=None):
    t = t.GetUnqualifiedType()
    if t.GetTypeClass() != lldb.eTypeClassStruct or not name_of(t):
        return False
    return not any(f(t) for f in (is_str, is_list, is_soa, is_map, is_union, is_function))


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
    t = v.GetType().GetUnqualifiedType()
    if room <= 0:
        return "..."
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
    if is_closed(t):
        return name_of(t)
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
        return show(v)
    except Exception:
        return UNREADABLE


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
    for name, how in (("str", "Closed"), ("function", "Closed"), ("list", "List"), ("soa", "Soa"), ("map", "Entries"), ("union", "Union")):
        run("type synthetic add -w water -l %s.%s --recognizer-function %s.is_%s" % (me, how, me, name))
    for name in ("Char", "F32", "F64", "I8", "U8"):
        run("type summary add -w water -v -F %s.summary %s" % (me, name))
    run("type category enable water")
    # Code without a source is the runtime, or a step between a capability and its `impl`.
    run("settings set target.process.thread.step-out-avoid-nodebug true")
