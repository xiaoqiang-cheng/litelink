"""Build opt-in, per-user Windows and Debian installations from release binaries."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "dist/rust"
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]["version"]
ASSETS = ROOT / "package"


def windows(test_id=None):
    native = os.name == "nt"
    compiler = shutil.which("makensis")
    if not compiler and native:
        compiler = Path(os.environ["ProgramFiles(x86)"]) / "NSIS/makensis.exe"
    if not compiler:
        raise RuntimeError("Install NSIS 3 to build the Windows installer")
    flag = "/" if native else "-"
    args = [compiler, flag + "INPUTCHARSET", "UTF8", flag + "DVERSION=" + VERSION]
    result = OUT / f"LiteLink-{VERSION}-windows-amd64-setup.exe"
    if test_id:
        if not re.fullmatch("LiteLinkTest[0-9a-f]{16}", test_id):
            raise ValueError("Expected test ID")
        result = ROOT / ".tools" / (test_id + ".exe")
        result.parent.mkdir(exist_ok=True)
        args.append(flag + "DTESTID=" + test_id)
    subprocess.run([*args, "windows.nsi"], cwd=ASSETS, check=True)
    if not result.is_file():
        raise RuntimeError("Installer missing")
    return result


def deb(arch):
    exe = OUT / ("litelink-linux-" + arch)
    e_machine = {"amd64": 62, "arm64": 183}[arch]
    with exe.open("rb") as handle:
        header = handle.read(20)
    if header[:6] != b"\x7fELF\x02\x01" or int.from_bytes(header[18:], "little") != e_machine:
        raise ValueError("Unexpected ELF architecture")
    versions = subprocess.check_output(["readelf", "--version-info", exe], text=True)
    version = max(tuple(map(int, v.split("."))) for v in re.findall(r"GLIBC_([0-9.]+)", versions))
    glibc = ".".join(map(str, version))
    result = OUT / f"litelink_{VERSION}_{arch}.deb"
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        root.chmod(0o755)

        def install(src, dest, mode=0o644):
            target = root / dest
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, target)
            target.chmod(mode)

        install(exe, "usr/bin/litelink", 0o755)
        for unit in ("litelink@.service", "litelink-mesh@.socket", "litelink-mesh@.service"):
            install(ASSETS / unit, "usr/lib/systemd/system/" + unit)
        install(ASSETS / "litelink.desktop", "usr/share/applications/litelink.desktop")
        install(ASSETS / "litelink.svg", "usr/share/icons/hicolor/scalable/apps/litelink.svg")
        for name in ("README.md", "THIRD_PARTY.txt", "third_party/EasyTier/LICENSE", "third_party/GPL-3.txt"):
            install(ROOT / name, "usr/share/doc/litelink/" + Path(name).name)
        for name in ("postinst", "prerm", "postrm"):
            install(ASSETS / name, "DEBIAN/" + name, 0o755)
        for entry in root.rglob("*"):
            if entry.is_dir():
                entry.chmod(0o755)
        control = f"""Package: litelink
Version: {VERSION}
Section: net
Priority: optional
Architecture: {arch}
Maintainer: LiteLink contributors <xiaoqiang-cheng@users.noreply.github.com>
Homepage: https://github.com/xiaoqiang-cheng/litelink
Depends: libc6 (>= {glibc}), libgcc-s1
Recommends: iproute2, xdg-utils, pkexec | policykit-1
Suggests: systemd
Description: Private networking and browser terminal
 LiteLink embeds EasyTier and a local HTTPS console.
 Run litelink as a regular user to configure the device.
"""
        (root / "DEBIAN/control").write_text(control, "utf8")
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "-z4", "--build", root, result], check=True)
        with tempfile.TemporaryDirectory() as check:
            subprocess.run(["dpkg-deb", "--extract", result, check], check=True)
            if (Path(check) / "usr/bin/litelink").read_bytes() != exe.read_bytes():
                raise RuntimeError("Bad DEB payload")
    return result


def build(target):
    if target == "windows-amd64.exe":
        return [windows()]
    if target.startswith("linux-"):
        return [deb(target.split("-")[1])]
    return []
