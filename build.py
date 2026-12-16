"""Native cargo release or package the five existing cross builds."""
from pathlib import Path
import argparse
import hashlib
import json
import platform
import plistlib
import tomllib
import shutil
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "dist" / "rust"
TARGETS = ("windows-amd64.exe", "linux-amd64", "linux-arm64", "darwin-amd64", "darwin-arm64")
NOTICES = ("README.md", "WORKLOG.md", "THIRD_PARTY.txt", "third_party/WINTUN-LICENSE.txt",
           "third_party/EasyTier/LICENSE", "third_party/GPL-3.txt", "third_party/README.md")


def native():
    system = platform.system().lower()
    arch = {"amd64": "amd64", "x86_64": "amd64", "arm64": "arm64", "aarch64": "arm64"}[platform.machine().lower()]
    ext = ".exe" if system == "windows" else ""
    target = system + "-" + arch + ext
    if target not in TARGETS:
        raise ValueError("Unsupported native platform")
    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=ROOT, check=True)
    metadata = subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT)
    binary = Path(json.loads(metadata)["target_directory"]) / "release" / ("litelink" + ext)
    shutil.copy2(binary, OUT / ("litelink-" + target))
    return [target]


def package(target):
    exe = OUT / ("litelink-" + target)
    archive = exe.with_suffix(".zip")
    name = "litelink.exe" if target.endswith(".exe") else "litelink"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        info = zipfile.ZipInfo.from_file(exe, name)
        info.external_attr = 0o100755 << 16
        info.create_system = 3
        z.writestr(info, exe.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
        if target.startswith("darwin-"):
            installer = zipfile.ZipInfo("Install.command")
            installer.create_system = 3
            installer.external_attr = 0o100755 << 16
            z.writestr(installer, (ROOT / "package/Install.command").read_bytes())
            version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf8"))["package"]["version"]
            z.writestr("Info.plist", plistlib.dumps({
                "CFBundleName": "LiteLink", "CFBundleExecutable": "litelink",
                "CFBundleIdentifier": "io.github.xiaoqiang-cheng.litelink",
                "CFBundleShortVersionString": version, "CFBundleVersion": version,
                "CFBundlePackageType": "APPL", "LSUIElement": True,
            }))
        for doc in NOTICES:
            z.write(ROOT / doc, doc)
    with zipfile.ZipFile(archive) as z:
        if z.testzip() or z.read(name) != exe.read_bytes():
            raise RuntimeError("invalid package")
    print(archive.name, archive.stat().st_size)
    return archive


def source():
    archive = OUT / "litelink-source.zip"
    if (ROOT / ".git").exists():
        tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
        paths = [ROOT / name for name in tracked.decode("utf-8").split("\0") if name]
        if ROOT / "Cargo.toml" not in paths:
            raise RuntimeError("Source packaging requires a populated Git index")
    else:
        # A source ZIP can be built again without Git.
        paths = [ROOT / name for name in (".gitignore", ".gitattributes", "Cargo.toml", "Cargo.lock",
                                          "README.md", "THIRD_PARTY.txt", "WORKLOG.md", "build.py")]
        for name in (".github/workflows", "src", "web", "tests", "package", "third_party"):
            paths.extend(sorted((ROOT / name).rglob("*")))
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for p in paths:
            rel = p.relative_to(ROOT)
            if (p.is_symlink() or not p.is_file() or "__pycache__" in rel.parts
                    or p.name in {".env", ".DS_Store", "device.json", "network.json", "web-access.json", "setup.code", "startup.json"}):
                continue
            if p.suffix in {".pem", ".key", ".pyc", ".log", ".code"}:
                continue
            if "third_party" in rel.parts and p.suffix in {".dll", ".sys", ".lib"}:
                if rel.as_posix() != "third_party/EasyTier/easytier/third_party/x86_64/wintun.dll":
                    continue
            if rel.parts[:3] in {("third_party", "deps", "windivert-rust"), ("third_party", "deps", "thunk")}:
                continue
            z.write(p, "litelink/" + rel.as_posix())
    with zipfile.ZipFile(archive) as z:
        if z.testzip():
            raise RuntimeError("invalid source package")
    print(archive.name, archive.stat().st_size)
    return archive


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--pack-existing", action="store_true", help="Use all five prebuilt Rust binaries")
    parser.add_argument("--installers", action="store_true", help="Also build Windows setup and Debian packages")
    args = parser.parse_args()
    if args.installers:
        from package.installers import build
    OUT.mkdir(exist_ok=True, parents=True)
    outputs = [source()]
    for target in TARGETS if args.pack_existing else native():
        outputs.append(package(target))
        if args.installers:
            outputs.extend(build(target))
    with (OUT / "SHA256SUMS.txt").open("w", encoding="ascii") as checks:
        for p in outputs:
            checks.write(hashlib.sha256(p.read_bytes()).hexdigest() + "  " + p.name + "\n")
