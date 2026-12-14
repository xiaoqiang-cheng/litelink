"""Linux desktop autostart test. Run in a fresh network namespace."""
from contextlib import contextmanager
import http.client
import json
import os
from pathlib import Path
import secrets
import ssl
import subprocess
import sys
import tempfile

exe = Path(sys.argv[1]).resolve()
host = "127.0.0.1:8443"
password = secrets.token_urlsafe()
headers = {"Origin": "https://" + host, "Content-Type": "application/json"}


def request(route, data=None, expected=200):
    ctx = ssl.create_default_context(cafile=str(config / "LiteLink/cert.pem"))
    conn = http.client.HTTPSConnection(host, context=ctx, timeout=8)
    try:
        conn.request("POST" if data else "GET", route, json.dumps(data) if data else None, headers)
        response = conn.getresponse()
        assert response.status == expected, (route, response.status, expected)
        if response.getheader("Set-Cookie"):
            headers["Cookie"] = response.getheader("Set-Cookie").split(";")[0]
        body = response.read()
        if body and response.status == 200:
            return json.loads(body)
    finally:
        conn.close()


@contextmanager
def running(mode):
    child = subprocess.Popen([exe, mode], env=env, stdout=subprocess.PIPE, text=True)
    try:
        assert child.stdout.readline() and child.stdout.readline()
        assert host in child.stdout.readline()
        yield child
    finally:
        child.terminate()
        child.wait(timeout=10)


with tempfile.TemporaryDirectory() as tmp:
    config = Path(tmp)
    env = dict(os.environ, XDG_CONFIG_HOME=tmp, HOME=tmp, DISPLAY=":fake")
    entry = config / "autostart/litelink.desktop"
    assert subprocess.run([exe, "background"], env=env, timeout=5, stderr=subprocess.PIPE).returncode != 0
    with running("serve") as child:
        code = child.stdout.readline().split("#setup=")[1].strip()
        request("/hosting", expected=401)
        request("/initialize", dict(code=code, name="Test", password=password), 204)
        info = request("/hosting")
        assert info["startup"]["enabled"] is False and not entry.exists()
        req = dict(instance=info["instance"], revision=info["revision"], password=password,
                   change=dict(action="startup", enabled=True))
        request("/hosting", dict(req, password="incorrect"), 403)
        assert not entry.exists()
        result = request("/hosting", req)
        assert result["startup"]["enabled"] is True
        assert 'Exec="' + str(exe) + '" background' in entry.read_text()
        request("/hosting", req, 409)
    with running("background"):
        # Reopen through the pinned loopback listener. No display or browser is used.
        headless = {k: v for k, v in env.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
        reopen = subprocess.run([exe], env=headless, timeout=8, capture_output=True, text=True, check=True)
        assert "已在运行" in reopen.stdout
        headers.pop("Cookie")
        request("/login", dict(password=password), 204)
        info = request("/hosting")
        assert info["startup"]["enabled"] is True
        req = dict(instance=info["instance"], revision=info["revision"], password=password,
                   change=dict(action="startup", enabled=False))
        result = request("/hosting", req)
        assert result["startup"]["enabled"] is False and not entry.exists()
        entry.write_text("another installation")
        assert request("/hosting")["startup"]["enabled"] is None
        request("/hosting", dict(req, revision=result["revision"]), 503)
        assert entry.read_text() == "another installation"
        assert (config / "LiteLink/device.json").exists()
print("PASS: opt-in, password, stale request, background restart, disable, conflict")
