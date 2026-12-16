"""Run a visible Slint keyboard probe and confirm that the mixer clock advances."""
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import wave

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "ci"))
from check_budget import validate
from profile_desktop import measure
from desktop_release import digest
import windows_memory as wm


class ExtendedCounters(wm.MemoryCounters):
    _fields_ = [("private_resident", ct.c_size_t), ("shared_commit", ct.c_ulonglong)]


def private_resident(pid):
    """One private working-set sample and the process peak since launch."""
    handle = wm._open(wm.PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        raise ct.WinError(ct.get_last_error())
    try:
        counters = ExtendedCounters()
        counters.size = ct.sizeof(counters)
        if not wm._read(handle, ct.byref(counters), counters.size):
            raise ct.WinError(ct.get_last_error())
        return {
            "end_private_resident": counters.private_resident or None,
            "process_peak_ws": counters.peak_ws,
        }
    finally:
        wm._close(handle)


user = ct.windll.user32
callback = ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
user.EnumWindows.argtypes = [callback, wt.LPARAM]
user.GetWindowThreadProcessId.argtypes = [wt.HWND, ct.POINTER(wt.DWORD)]
user.GetClientRect.argtypes = [wt.HWND, ct.POINTER(wt.RECT)]
user.IsWindowVisible.argtypes = [wt.HWND]
user.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]


def play(pid):
    """Address only the transient benchmark window. Avoid global input events."""
    matches = []

    @callback
    def visitor(hwnd, _):
        owner = wt.DWORD()
        user.GetWindowThreadProcessId(hwnd, ct.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            rect = wt.RECT()
            if user.GetClientRect(hwnd, ct.byref(rect)) and rect.right > 500 and rect.bottom > 320:
                matches.append(hwnd)
        return True

    user.EnumWindows(visitor, 0)
    if len(matches) != 1:
        raise RuntimeError("Expected a single probe window, found %d" % len(matches))
    for msg, key_info in [(0x100, 0x00390001), (0x101, 0xc0390001)]:
        if not user.PostMessageW(matches[0], msg, 32, key_info):
            raise ct.WinError()
        time.sleep(.12)


def sample(exe):
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        report = base / "state.json"
        track = base / "silent.wav"
        with wave.open(str(track), "wb") as w:
            w.setparams((1, 2, 44100, 0, "NONE", "not compressed"))
            w.writeframes(bytes(44100 * 30 * 2))
        env = dict(os.environ, LOCALAPPDATA=tmp, TEMP=tmp, TMP=tmp,
                   SLINT_BACKEND="winit-software", SLINT_STYLE="fluent-dark",
                   SLINT_SCALE_FACTOR="1")
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 4
        command = [exe, "studio-keyboard-probe", track, report]
        with subprocess.Popen(command, cwd=tmp, env=env, startupinfo=startup) as proc:
            try:
                deadline = time.monotonic() + 15
                while not report.is_file() and time.monotonic() < deadline:
                    time.sleep(.1)
                if not report.is_file():
                    raise RuntimeError("Probe did not open")
                time.sleep(.8)
                play(proc.pid)
                measurements = measure(proc, 3, 19)
                measurements.update(private_resident(proc.pid))
                state = json.loads(report.read_text("utf-8"))
                if not state["playing"] or not 19000 <= state["position"] <= 27000:
                    raise RuntimeError("Mixer did not progress through the sample")
                validate(measurements)
                return dict(mode="window", sha256=digest(exe), position=state["position"], **measurements)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(timeout=5)


if __name__ == "__main__":
    for file in sys.argv[1:]:
        print(json.dumps(sample(Path(file).resolve(strict=True))), flush=True)
