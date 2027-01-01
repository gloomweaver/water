# Runs a command with a terminal for what it says: told.py WATER ARGS. Numbers become `#`, and each line that somebody sees is printed.
import os, pty, re, select, subprocess, sys

ours, its = pty.openpty()
code = subprocess.run(sys.argv[1:], stdin=subprocess.DEVNULL, stdout=its, stderr=its).returncode
seen = b""
while select.select([ours], [], [], 0)[0]: seen += os.read(ours, 65536)
print(re.sub(r"[0-9]+(\.[0-9]+)?", "#", seen.decode().replace("\r", "")), end="")
sys.exit(code)
