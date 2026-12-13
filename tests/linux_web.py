"""Linux/macOS terminal smoke test. Python stdlib only, no default profile."""
from pathlib import Path
import base64
import hashlib
import http.client
import json
import os
import secrets
import socket
import ssl
import struct
import subprocess
import sys
import tempfile

BIN = Path(sys.argv[1]).resolve()
PROCESSES = []


def start(folder, name, peers):
    path = folder / name
    path.mkdir(mode=0o700)
    password = secrets.token_urlsafe()
    salt = secrets.token_urlsafe()
    digest = hashlib.pbkdf2_hmac("sha256", password.encode(), salt.encode(), 600000, 32)
    (path / "device.json").write_text(json.dumps(dict(name=name, salt=salt,
        hash=base64.urlsafe_b64encode(digest).decode().rstrip("="), peers=peers)))
    subprocess.run([BIN, "--dir", path, "new-cert"], check=True, stdout=subprocess.DEVNULL)
    prefix = []
    address = "127.0.0.1:0"
    if len(sys.argv) == 3:
        if name == "office":
            prefix = ["nsenter", "-n", "-t", str(int(sys.argv[2]))]
            address = "10.83.0.2:0"
        prefix += ["unshare", "--user", "--map-user=1000", "--map-group=1000", "--"]
    proc = subprocess.Popen([*prefix, BIN, "--dir", path, "--listen", address, "serve"],
                            stdout=subprocess.PIPE, env={**os.environ, "SHELL": "/bin/sh"})
    PROCESSES.append(proc)
    proc.stdout.readline()
    pin = proc.stdout.readline().split()[-1].decode()
    address = proc.stdout.readline().decode().split("https://")[1].split("/")[0]
    return dict(name=name, pin=pin, address=address), password, path


def send(sock, opcode, body):
    data = body.encode()
    mask = os.urandom(4)
    assert len(data) < 126
    sock.sendall(bytes([128 | opcode, 128 | len(data)]) + mask +
                 bytes(b ^ mask[i % 4] for i, b in enumerate(data)))


def read(stream):
    op, n = stream.read(2)
    if n == 126:
        n = struct.unpack(">H", stream.read(2))[0]
    assert n <= 32768
    return op & 15, stream.read(n)


def run(folder):
    target, remote, _ = start(folder, "office", [])
    entry, password, path = start(folder, "entry", [target])
    addr = entry["address"]
    ctx = ssl.create_default_context(cafile=str(path / "cert.pem"))
    conn = http.client.HTTPSConnection(addr, context=ctx, timeout=10)
    headers = {"Content-Type": "application/json", "Origin": "https://" + addr}
    conn.request("POST", "/login", json.dumps({"password": password}), headers)
    res = conn.getresponse()
    assert res.status == 204
    res.read()
    headers["Cookie"] = res.getheader("Set-Cookie").split(";")[0]
    # Verify an additional endpoint binds before the UI reports success.
    def listen(address, expected):
        conn.request("GET", "/hosting", headers=headers)
        live = json.loads(conn.getresponse().read())
        body = dict(instance=live["instance"], revision=live["revision"], password=password,
                    change=dict(action="listen", address=address))
        conn.request("POST", "/hosting", json.dumps(body), headers)
        res = conn.getresponse()
        assert res.status == expected, res.status
        res.read()
    listen(addr, 409)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        extra = "127.0.0.1:" + str(probe.getsockname()[1])
    listen(extra, 200)
    check = http.client.HTTPSConnection(extra, context=ctx, timeout=5)
    check.request("GET", "/settings")
    assert check.getresponse().status == 401
    check.close()
    listen(None, 200)
    conn.request("GET", "/settings", headers=headers)
    data = json.loads(conn.getresponse().read())
    assert data["name"] == "entry" and data["peers"] == [target]
    assert set(data) == {"instance", "name", "listen", "pin", "peers", "revision"}
    instance = data["instance"]
    def change(revision, name, server=instance):
        body = json.dumps({"instance": server, "revision": revision, "change": {"action": "rename", "name": name}})
        conn.request("POST", "/settings", body, headers)
        res = conn.getresponse()
        res.read()
        return res.status
    assert change(data["revision"], "wrong-instance", "another") == 409
    assert change(data["revision"], "new-entry") == 200
    assert change(data["revision"], "stale") == 409
    assert json.loads((path / "device.json").read_text())["name"] == "new-entry"
    revision = data["revision"] + 1
    with socket.create_connection(("127.0.0.1", int(addr.split(":")[1])), timeout=10) as tcp:
        with ctx.wrap_socket(tcp, server_hostname="127.0.0.1") as ws:
            key = base64.b64encode(os.urandom(16)).decode()
            ws.sendall((f"GET /terminal?device=1&revision={revision}&instance={instance} HTTP/1.1\r\nHost: {addr}\r\n"
                        f"Origin: https://{addr}\r\nCookie: {headers['Cookie']}\r\n"
                        "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n"
                        f"Sec-WebSocket-Key: {key}\r\n\r\n").encode())
            stream = ws.makefile("rb")
            assert b" 101 " in stream.readline()
            while stream.readline() not in (b"\r\n", b""):
                pass
            send(ws, 1, remote)
            assert read(stream) == (1, b"ready")
            send(ws, 1, json.dumps({"rows": 26, "cols": 118}))
            send(ws, 2, "stty size; printf 'terminal-%s\\n' works\r")
            data = b""
            while b"terminal-works" not in data:
                data += read(stream)[1]
                assert len(data) < 32768
            assert b"26 118" in data
            conn.request("POST", "/logout", headers=headers)
            assert conn.getresponse().status == 204
            ws.settimeout(4)
            assert stream.read(2048) == b"" or not stream.read(1)
            stream.close()
    print("PASS: HTTPS, settings, stale write rejection, pinned relay, real shell, resize, logout")


with tempfile.TemporaryDirectory() as folder:
    try:
        run(Path(folder))
    finally:
        for p in PROCESSES:
            p.terminate()
            p.wait(timeout=8)
