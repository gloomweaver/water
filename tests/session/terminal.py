# Uses `water i` on a terminal, as a person would: terminal.py WATER
import fcntl, os, pty, select, signal, struct, sys, termios, time

pid, fd = pty.fork()
if pid == 0: os.execvp(sys.argv[1], [sys.argv[1], "i"])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 60, 0, 0))
seen = ""
def wait(what):
    global seen
    end = time.time() + 30
    while what not in seen:
        if time.time() > end or not select.select([fd], [], [], 30)[0]: fail(what)
        try: got = os.read(fd, 65536)
        except OSError: got = b""
        if not got: fail(what)
        seen += got.decode(errors="replace")
    seen = seen[seen.index(what) + len(what):]
def fail(what):
    print(f"waited for {what!r}, and there is {seen!r}")
    os.kill(pid, signal.SIGKILL)
    sys.exit(1)
def send(keys, *wants):
    os.write(fd, keys.encode())
    for want in wants: wait(want)
    wait("> ")

wait("> ")
send("1 + 1\r", "2  # Int")
send("let x = 30\r")
# Up twice, and the first input again
send("\x1b[A\x1b[A\r", "2  # Int")
# A letter of two bytes goes with one key.
send('"é"\x7f\x7fa"\r', '"a"  # Str')
# In front: Ctrl+A. The rest of the line goes with Ctrl+K.
send("0 + 1\x01" + "5\x0b1\r", "51  # Int")
# A dropped line, and a loop that is stopped
send("abc\x03", "^C")
os.write(fd, b"while true:\r  io.eprint(\"runs\")\r\r"); wait("runs\r\n"); time.sleep(0.2)
send("\x03", "stopped")
send("x\r", "30  # Int")
# The program gets what is typed while it runs.
os.write(fd, b"io.read_line()\r"); wait("\n")
time.sleep(0.5)
send("typed\r", '"typed"  # Str | None')
os.write(fd, b"\x04")
# On macOS the session only ends once somebody has read all that it wrote.
end = time.time() + 30
while True:
    if time.time() > end or not select.select([fd], [], [], 30)[0]: fail("the end")
    try:
        if not os.read(fd, 65536): break
    except OSError: break
_, state = os.waitpid(pid, 0)
print("fine" if state == 0 else f"it ended with {state}")
