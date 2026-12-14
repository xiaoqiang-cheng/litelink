"""Exercise a sandbox build, never the installed app's keys or shortcuts."""
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import winreg

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from package.installers import VERSION, windows

if len(sys.argv) == 2:
    test_id = sys.argv[1]
    assert test_id.startswith("LiteLinkTest") and len(test_id) == 28 and test_id.isalnum()
    setup = ROOT / ".tools" / (test_id + ".exe")
else:
    test_id = "LiteLinkTest" + secrets.token_hex(8)
    setup = windows(test_id)
hkcu = winreg.HKEY_CURRENT_USER
key = "Software\\" + test_id


def run(*args):
    # NSIS requires the final directory override without quotes, even for spaces.
    command = subprocess.list2cmdline(args[:-1]) + " " + args[-1]
    subprocess.run(command, check=True, timeout=50, creationflags=subprocess.CREATE_NO_WINDOW)


def missing(path):
    try:
        with winreg.OpenKey(hkcu, path):
            return False
    except FileNotFoundError:
        return True


assert missing(key)
with tempfile.TemporaryDirectory() as tmp:
    folder = Path(tmp) / "LiteLink 安装"
    exe = folder / "litelink.exe"
    for keep_other in [False, True]:
        run(setup, "/S", "/D=" + str(folder))
        assert subprocess.check_output([exe, "--version"], text=True).strip() == "litelink " + VERSION
        assert (folder / "Menu.lnk").is_file() and (folder / "Desktop.lnk").is_file()
        with winreg.OpenKey(hkcu, key + r"\Uninstall") as reg:
            assert winreg.QueryValueEx(reg, "InstallLocation")[0] == str(folder)
        with winreg.CreateKey(hkcu, key + r"\Run") as reg:
            assert winreg.QueryInfoKey(reg)[1] == 0
            cmd = "other" if keep_other else f'"{exe}" background'
            winreg.SetValueEx(reg, "LiteLink", 0, winreg.REG_SZ, cmd)
        (folder / "unrelated.txt").write_text("keep")
        run(folder / "Uninstall.exe", "/S", "_?=" + str(folder))
        assert not exe.exists() and missing(key + r"\Uninstall")
        assert not (folder / "Menu.lnk").exists() and not (folder / "Desktop.lnk").exists()
        assert (folder / "unrelated.txt").read_text() == "keep"
        with winreg.OpenKey(hkcu, key + r"\Run") as reg:
            assert winreg.QueryInfoKey(reg)[1] == int(keep_other)
            if keep_other:
                assert winreg.QueryValueEx(reg, "LiteLink")[0] == "other"
        winreg.DeleteKey(hkcu, key + r"\Run")
    winreg.DeleteKey(hkcu, key)
setup.unlink()
print("PASS: Windows install, shortcuts, version, uninstall, startup ownership and data retention")
