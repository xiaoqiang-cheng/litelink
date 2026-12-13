"""Exercise real Windows console prompts without changing the caller's console."""
import ctypes as ct
from ctypes import wintypes as w
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def exercise(binary, codepage, folder):
    k = ct.WinDLL("kernel32", use_last_error=True)
    k.GetStdHandle.restype = w.HANDLE
    output = w.HANDLE(k.GetStdHandle(-11))
    keyboard = w.HANDLE(k.GetStdHandle(-10))
    if not k.SetConsoleOutputCP(codepage):
        raise ct.WinError(ct.get_last_error())

    class Key(ct.Structure):
        _fields_ = [("event", w.WORD), ("down", w.BOOL), ("repeat", w.WORD),
                    ("vk", w.WORD), ("scan", w.WORD), ("char", w.WCHAR), ("state", w.DWORD)]

    def enter(line):
        events = [Key(1, True, 1, 13 if c == "\r" else 0, 0, c, 0) for c in line + "\r"]
        count = w.DWORD()
        records = (Key * len(events))(*events)
        if not k.WriteConsoleInputW(keyboard, records, len(events), ct.byref(count)):
            raise ct.WinError(ct.get_last_error())
        assert count.value == len(events)

    def screen():
        chars = ct.create_unicode_buffer(4096)
        count = w.DWORD()
        if not k.ReadConsoleOutputCharacterW(output, chars, len(chars), 0, ct.byref(count)):
            raise ct.WinError(ct.get_last_error())
        return chars[:count.value].rstrip()

    def run(action, dialogue):
        proc = subprocess.Popen([binary, "--dir", folder, action])
        try:
            for prompt, reply in dialogue:
                deadline = time.monotonic() + 10
                while prompt not in screen():
                    if proc.poll() is not None or time.monotonic() >= deadline:
                        raise AssertionError(f"Missing {prompt!r} on CP{codepage}: {screen()!r}")
                    time.sleep(0.05)
                enter(reply)
            proc.wait(timeout=10)
            assert proc.returncode != 0  # Deliberately mismatched password / invalid invite.
            assert all(reply not in screen() for _, reply in dialogue)
            assert k.GetConsoleOutputCP() == codepage
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()

    run("init", [("设置本机 Web 密码（至少 12 个字符） >", "test-not-a-real-secret"),
                 ("确认密码 >", "test-mismatch")])
    run("join", [("粘贴组网令牌 >", "test-invalid-invite")])


if __name__ == "__main__":
    binary = Path(sys.argv[1]).resolve()
    if len(sys.argv) == 2:
        with tempfile.TemporaryDirectory() as folder:
            for cp in (936, 65001):
                startup = subprocess.STARTUPINFO()
                startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
                startup.wShowWindow = subprocess.SW_HIDE
                result = subprocess.run([sys.executable, __file__, binary, str(cp), folder],
                                        startupinfo=startup, creationflags=subprocess.CREATE_NEW_CONSOLE,
                                        timeout=60)
                if result.returncode:
                    raise AssertionError((Path(folder) / "failure.txt").read_text(encoding="utf-8"))
                print(f"PASS: CP{cp} Windows prompts, hidden input, unchanged code page")
    else:
        try:
            exercise(binary, int(sys.argv[2]), sys.argv[3])
        except Exception:
            import traceback
            Path(sys.argv[3], "failure.txt").write_text(traceback.format_exc(), encoding="utf-8")
            raise
