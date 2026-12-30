# For LLDB: stops in each line of `asks.water` or `holds.water` with a comment, compares what is there with what should be there, and
# says `all N fine` at the end.
import lldb
import water_lldb


def asked(path):
    out = {}
    for line in open(path).read().split("\n"):
        if line.startswith("=== "):
            place = out.setdefault(line[4:], [])
        elif line.startswith("  "):
            place[-1][1] = line[2:]
        elif line:
            place.append([line, ""])
    return out


def answer(frame, text):
    try:
        return water_lldb.evaluate(frame, text)
    except water_lldb.Cannot as e:
        return "! %s" % e


def look(file):
    lldb.debugger.SetAsync(False)
    target = lldb.debugger.GetSelectedTarget()
    source = open("tests/debug/" + file).read().split("\n")
    asks = asked("tests/debug/asks.txt") if file == "asks.water" else None
    marks = {}
    for i, line in enumerate(source):
        code, _, mark = line.partition("  # ")
        if mark in asks if asks else mark.startswith("holds: "):
            marks[i + 1] = mark
            target.BreakpointCreateByLocation(file, i + 1)
    n = 0
    target.LaunchSimple(None, None, ".")
    process = target.GetProcess()
    while process.GetState() == lldb.eStateStopped:
        frame = process.GetSelectedThread().GetFrameAtIndex(0)
        line = frame.GetLineEntry().GetLine()
        if line not in marks:
            print("stops in line %d: %s" % (line, frame.GetFunctionName()))
            break
        mark = marks.pop(line, None)
        target.FindBreakpointByID(process.GetSelectedThread().GetStopReasonDataAtIndex(0)).SetEnabled(False)
        # Twice, because the second answer comes from a program that is already there.
        pairs = [(q, want, answer(frame, q)) for q, want in asks[mark] * 2] if asks else [("line %d" % line, mark[7:], " | ".join("%s = %s" % x for x in water_lldb.capabilities(frame).items()))]
        for what, want, got in pairs:
            n += 1
            if want != got:
                print("%s\n  want %s\n  got  %s" % (what, want, got))
                n = -(1 << 30)
        process.Continue()
    print("all %d fine" % n if n > 0 and not marks else "left: %s" % marks)
