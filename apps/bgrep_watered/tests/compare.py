#!/usr/bin/env python3
"""Runs the same random searches with `wgrep` and with its translation to Blood, and compares output, messages and exit code byte for byte.

  compare.py WGREP TRANSLATION [--seconds 60] [--seed 1] [--jobs 4] [--folder DIR]

These are the searches of `../ripgrep_watered/tests/compare.py`, without the flags that this translation leaves out.
"""

import os

LEFT_OUT = ["--json", "--hyperlink-format", "-z", "--pre", "-P", "--engine", "--help", "-h", "--generate", "--pcre2-version"]

path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../ripgrep_watered/tests/compare.py")
searches, start = open(path).read().split('if __name__ == "__main__":\n')
exec(compile(searches, path, "exec"))
for all in [FLAGS, WALK, ODD, FIXED]:
    all[:] = [x for x in all if not x or x[0] not in LEFT_OUT]
run_any = run


def run(program, *more):  # Blood ends a program with 101 after a mistake, and Rust with SIGABRT.
    code, out, err = run_any(program, *more)
    return (-6 if code == 101 and "water" not in os.path.basename(program) and "wgrep" != os.path.basename(program) else code, out, err)


exec(compile("if True:\n" + start, path, "exec"))
