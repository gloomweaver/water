# stop.py PROGRAM MODE SIGNALS: starts the program, sends it the signals once it is ready, and prints its code and its output.
import signal, subprocess, sys, time

p = subprocess.Popen(sys.argv[1:3], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
p.stderr.readline()
time.sleep(0.1)
for name in sys.argv[3].split():
    p.send_signal(getattr(signal, "SIG" + name))
    time.sleep(0.2)
rest = p.stdout.read()
print("code", p.wait())
print(rest.decode(), end="")
