# Servers for client.water, each on a port of its own: python3 tests/tls/server.py FOLDER
# It makes certificates in the folder, with `ca.pem` as the root, prints a line `name port` for each server, and runs until it is stopped.
import os
import socket
import ssl
import subprocess
import sys
import threading
import time

folder = sys.argv[1]


def openssl(*args):
    subprocess.run(["openssl", *args], cwd=folder, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def write(name, text):
    with open(os.path.join(folder, name), "w") as f:
        f.write(text)


# An own file of settings, so that those of the system do not matter
write("ca.cnf", "[req]\ndistinguished_name=n\nx509_extensions=v\n[n]\n[v]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\nsubjectKeyIdentifier=hash\n")


def key(name):
    openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", name + ".key")


def root(name):
    key(name)
    openssl("req", "-x509", "-config", "ca.cnf", "-new", "-sha256", "-key", name + ".key", "-out", name + ".pem", "-days", "30", "-subj", "/CN=Water test " + name)


def leaf(name, by, names):
    key(name)
    write(name + ".cnf", "subjectAltName=" + names + "\nextendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n")
    openssl("req", "-new", "-config", "ca.cnf", "-key", name + ".key", "-out", name + ".csr", "-subj", "/CN=" + name)
    openssl("x509", "-req", "-sha256", "-in", name + ".csr", "-CA", by + ".pem", "-CAkey", by + ".key", "-CAcreateserial", "-days", "30", "-extfile", name + ".cnf", "-out", name + ".crt")


root("ca")
root("stranger")
leaf("good", "ca", "DNS:localhost,IP:127.0.0.1")
leaf("elsewhere", "ca", "DNS:example.org")
leaf("unknown", "stranger", "DNS:localhost,IP:127.0.0.1")


def head(c):
    text = b""
    while b"\r\n\r\n" not in text:
        part = c.recv(4096)
        if not part:
            return
        text += part


def page(c):
    head(c)
    c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 300000\r\n\r\n" + b"x" * 300000)


def whole(c):
    head(c)
    c.sendall(b"HTTP/1.1 200 OK\r\n\r\nto the end")
    c.unwrap()


# Goes away without saying that this was all, as if somebody had cut the line.
def cut(c):
    head(c)
    c.sendall(b"HTTP/1.1 200 OK\r\n\r\nto the")
    c.shutdown(socket.SHUT_RDWR)


def echo(c):
    while True:
        part = c.recv(65536)
        if not part:
            break
        c.sendall(part)
    c.unwrap()


def silent(c):
    time.sleep(60)


def serve(name, cert, talk, newest=None):
    how = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    how.load_cert_chain(os.path.join(folder, cert + ".crt"), os.path.join(folder, cert + ".key"))
    if newest:
        how.maximum_version = newest
    listener = socket.create_server(("127.0.0.1", 0))

    def one(c):
        try:
            c.settimeout(60)
            if talk is not silent:
                c = how.wrap_socket(c, server_side=True)
            talk(c)
        except (OSError, ValueError):
            pass  # the client does not like this server, as it should
        c.close()

    def run():
        while True:
            c, _ = listener.accept()
            threading.Thread(target=one, args=(c,), daemon=True).start()

    threading.Thread(target=run, daemon=True).start()
    print(name, listener.getsockname()[1])


serve("page", "good", page)
serve("page12", "good", page, ssl.TLSVersion.TLSv1_2)
serve("whole", "good", whole)
serve("cut", "good", cut)
serve("elsewhere", "elsewhere", page)
serve("unknown", "unknown", page)
serve("silent", "good", silent)
serve("echo", "good", echo)
print("ready", 0, flush=True)
sys.stdin.read()
