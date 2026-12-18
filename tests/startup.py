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
def running(mode, *options):
    # The outer network namespace maps its owner to root. The Web installer
    # deliberately accepts only an ordinary user's credentials.
    prefix = ["unshare", "--user", "--map-user=1000", "--map-group=1000", "--"] if os.geteuid()==0 else []
    child = subprocess.Popen([*prefix, exe, *options, mode], env=env, stdout=subprocess.PIPE, text=True, umask=0o002)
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
    env.update(BROWSER="/bin/true", DBUS_SESSION_BUS_ADDRESS="disabled:", WAYLAND_DISPLAY="nonexistent")
    headless = {k: v for k, v in env.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    profile = config / "LiteLink"
    code_file = profile / "setup-8443.code"
    def cli(*args):
        return subprocess.run([exe, *args], env=headless, timeout=8, capture_output=True,
                              text=True, check=True).stdout

    with running("background") as child:
        assert profile.stat().st_mode & 0o777 == 0o700
        assert code_file.stat().st_mode & 0o077 == 0
        assert "#setup=" + code_file.read_text() in cli("open")
        child.terminate()
        assert "#setup=" not in child.stdout.read()
    assert not code_file.exists()

    # Older versions left a group-writable profile behind after failing.
    profile.chmod(0o775)
    cert = (profile / "cert.pem").read_bytes()
    with running("install"):
        assert profile.stat().st_mode & 0o777 == 0o700
        assert (profile / "cert.pem").read_bytes() == cert
        assert entry.is_file() and 'Exec="' + str(exe) + '" background' in entry.read_text()
        code = code_file.read_text()
        assert "#setup=" + code in cli("open")
        request("/hosting", expected=401)
        request("/initialize", dict(code="wrong", name="Test", password=password), 403)
        request("/initialize", dict(code=code, name="Test", password=password), 204)
        assert not code_file.exists()
        info = request("/hosting")
        assert info["startup"]["enabled"] is True
        req = dict(instance=info["instance"], revision=info["revision"], password=password,
                   change=dict(action="startup", enabled=False))
        request("/hosting", dict(req, password="incorrect"), 403)
        assert entry.exists()
        result = request("/hosting", req)
        assert result["startup"]["enabled"] is False and not entry.exists()
        request("/hosting", req, 409)
        assert "#setup=" not in cli("open")
    assert cli("background") == ""
    with running("install"):
        assert not entry.exists()
        assert "已在运行" in cli()
    host = "127.0.0.1:18443"
    headers = {"Origin": "https://" + host, "Content-Type": "application/json"}
    other = config / "cli profile"
    other.mkdir(mode=0o700)
    (other / "device.json").write_bytes((profile / "device.json").read_bytes())
    opts = ["--dir", other, "--listen", host, "--cert", profile / "cert.pem", "--key", profile / "key.pem"]
    with running("serve", *opts):
        request("/login", dict(password=password), 204)
        info = request("/hosting")
        assert info["startup"]["enabled"] is False
        req = dict(instance=info["instance"], revision=info["revision"], password=password,
                   change=dict(action="startup", enabled=True))
        assert request("/hosting", req)["startup"]["enabled"] is True
        assert "cli profile" not in entry.read_text()
    cli("--mesh-port", "12345", "configure")
    saved = json.loads((profile / "startup.json").read_text())
    assert saved["mesh"]["port"] == 12345 and saved["dir"] == str(other)
    assert password not in str(saved)
    with running("background"):
        assert "已在运行" in cli("open")
        headers.pop("Cookie")
        request("/login", dict(password=password), 204)
        info = request("/hosting")
        assert info["startup"]["enabled"] is True
        req = dict(instance=info["instance"], revision=info["revision"], password=password,
                   change=dict(action="startup", enabled=False))
        entry.write_text("another installation")
        assert request("/hosting")["startup"]["enabled"] is None
        request("/hosting", req, 503)
        assert entry.read_text() == "another installation"
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    profile = root / "LiteLink"
    env = dict(os.environ, HOME=tmp, XDG_CONFIG_HOME=tmp)

    def configure(directory, success):
        result = subprocess.run([exe, "--dir", directory, "configure"], env=env,
                                umask=0o000, timeout=8, text=True, capture_output=True)
        assert (result.returncode == 0) == success, result.stderr

    custom = root / "devices" / "new"
    configure(custom, True)
    for folder in (custom, custom.parent, profile):
        assert folder.stat().st_mode & 0o777 == 0o700
    plan = (profile / "startup.json").read_bytes()
    profile.chmod(0o775)
    configure(custom, True)
    assert profile.stat().st_mode & 0o777 == 0o700
    shared = root / "shared"
    shared.mkdir()
    shared.chmod(0o777)
    configure(shared, False)
    assert (profile / "startup.json").read_bytes() == plan
    profile.rename(root / "original")
    profile.symlink_to(shared, target_is_directory=True)
    configure(custom, False)
    assert shared.stat().st_mode & 0o777 == 0o777 and not list(shared.iterdir())
print("PASS: private directories, upgrade repair, shared directories and symlinks")
print("PASS: onboarding, default startup, opt-out survives install, CLI overrides, restart and conflicts")
