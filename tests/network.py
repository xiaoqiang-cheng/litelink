"""Web-managed EasyTier lifecycle. Run only from mesh.sh's disposable namespaces."""
from pathlib import Path
import http.client
import json
import os
import secrets
import ssl
import subprocess
import sys
import tempfile
import time

BIN = Path(sys.argv[1]).resolve()
PEER = int(sys.argv[2])


class Entry:
    def __init__(self, root, name, namespace):
        self.ns = namespace
        self.folder = root / name
        self.name = name
        self.password = secrets.token_urlsafe()
        self.proc = None
        self.headers = {}
        self.state = {}

    def attach(self):
        os.setns(self.ns, 0)

    def start(self, fresh=True):
        self.attach()
        self.proc = subprocess.Popen([BIN, "--dir", self.folder, "--listen", "127.0.0.1:0", "serve"],
                                     stdout=subprocess.PIPE, text=True)
        for _ in range(2):
            assert self.proc.stdout.readline()
        self.addr = self.proc.stdout.readline().split("https://")[1].split("/")[0]
        self.headers = {"Origin": "https://" + self.addr, "Content-Type": "application/json"}
        self.ctx = ssl.create_default_context(cafile=str(self.folder / "cert.pem"))
        self.request("/network", expect=401)
        if fresh:
            code = self.proc.stdout.readline().split("#setup=")[1].strip()
            data = dict(code=code, name=self.name, password=self.password)
            self.request("/initialize", {**data, "code": "bad"}, 403)
            self.request("/initialize", data)
            self.request("/initialize", data, 409)
        else:
            self.request("/login", dict(password=self.password))
        self.state = self.request("/network")

    def close(self):
        if self.proc:
            self.proc.terminate()
            self.proc.wait(timeout=10)
            self.proc = None

    def request(self, path, data=None, expect=None):
        self.attach()
        conn = http.client.HTTPSConnection(self.addr, context=self.ctx, timeout=8)
        try:
            conn.request("POST" if data else "GET", path, json.dumps(data) if data else None, self.headers)
            r = conn.getresponse()
            body = r.read()
            if expect:
                assert r.status == expect, (path, r.status, expect)
            else:
                assert r.status in (200, 204), (path, r.status)
            if r.getheader("Set-Cookie"):
                self.headers["Cookie"] = r.getheader("Set-Cookie").split(";")[0]
            return json.loads(body) if body and r.status == 200 else None
        finally:
            conn.close()

    def change(self, action, expect=200, password=None, **fields):
        req = dict(instance=self.state["instance"], generation=self.state["generation"],
                   password=password or self.password, change=dict(action=action, **fields))
        result = self.request("/network", req, expect)
        if result:
            self.state = result
        return result

    def wait(self, phase, peer=False):
        for _ in range(100):
            s = self.state = self.request("/network")
            assert not s["invite"] and "secret" not in s
            assert s["phase"] != "failed", s["error"]
            if s["phase"] == phase and (not peer or s["report"]["devices"]):
                return s["report"]
            time.sleep(.25)
        raise AssertionError((self.name, s["phase"], s["error"], s["report"]))


with tempfile.TemporaryDirectory() as tmp:
    a = Entry(Path(tmp), "desk", os.open("/proc/self/ns/net", os.O_RDONLY))
    b = Entry(Path(tmp), "office", os.open(f"/proc/{PEER}/ns/net", os.O_RDONLY))
    try:
        a.start()
        b.start()
        seed = "udp://192.0.2.1:11020"
        listen = dict(port=11020,transport="udp")
        a.change("create", 400, seed=seed,listen=dict(port=80,transport="udp"))
        a.change("create", 403, password="wrong", seed=seed)
        a.change("create", 400, seed="file:///invalid")
        a.change("join", 400, token="invalid")
        assert not (a.folder / "network.json").exists()
        revision = a.state["generation"]
        token = a.change("create", seed=seed, listen=listen)["invite"]
        assert token.startswith("litelink1.")
        a.change("create", 409, seed=seed)
        a.request("/network",dict(password=a.password, instance=a.state["instance"],
                                  generation=revision, change=dict(action="stop")),409)
        assert a.change("invite")["invite"] == token
        a.wait("running")
        assert a.state["listen"]==listen
        b.change("join", token=token,listen=dict(port=11021,transport="both"))
        left, right = a.wait("running", True), b.wait("running", True)
        assert left["ip"] != right["ip"]
        for node, remote, expected in ((a, right, "office"), (b, left, "desk")):
            node.attach()
            assert {"name": expected, "ip": remote["ip"]} in node.state["report"]["devices"]
            subprocess.run(["ping", "-q", "-c", "1", "-W", "3", remote["ip"]], check=True)
        b.close()
        b.start(False)
        b.wait("running", True)
        assert b.state["listen"]["port"]==11021 and b.state["seed"]==seed
        for node in (a, b):
            node.change("stop")
            node.wait("stopped")
            assert not node.state["resume"]
            node.close()
            node.start(False)
            assert node.state["phase"] == "stopped" and not node.state["resume"]
            if node is a:
                node.change("configure", ip="10.83.0.17", seed="tcp://192.0.2.1:11022", listen=dict(port=11022,transport="tcp"),resume=False)
                assert node.wait("running")["ip"] == "10.83.0.17"
                assert not node.state["resume"] and node.state["listen"]["port"]==11022
                node.close()
                node.start(False)
                assert node.state["phase"]=="stopped"
            node.change("forget")
            assert not (node.folder / "network.json").exists()
        print("PASS: web init, create, invite, join, DHCP, route discovery, ping, resume, stop, forget")
    finally:
        a.close()
        b.close()
