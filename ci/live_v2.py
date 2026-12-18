"""Opt-in production playback proof. Output contains only allowlisted results."""
import argparse
import ctypes as c
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
import time


def window(pid):
    user = c.windll.user32
    found = []
    @c.WINFUNCTYPE(c.c_int, c.c_void_p, c.c_void_p)
    def visit(hwnd, _):
        owner = c.c_ulong()
        user.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd) and user.GetWindowTextLengthW(hwnd):
            found.append(hwnd)
        return 1
    user.EnumWindows(visit, 0)
    return found[0] if found else 0


def key(hwnd, vk):
    # Address this application's window only. Never inject global keystrokes.
    user = c.windll.user32
    if user.GetForegroundWindow() != hwnd:
        user.SetForegroundWindow(hwnd)
        time.sleep(.15)
    flags = 1 | (user.MapVirtualKeyW(vk, 0) << 16) | (0 if vk == 32 else 1 << 24)
    user.PostMessageW(hwnd, 256, vk, flags)
    time.sleep(.07)
    user.PostMessageW(hwnd, 257, vk, flags | 0xc0000000)


def scrub(hwnd, fraction):
    # Production bottom transport, default zoom, unpinned deck.
    from ctypes.wintypes import RECT
    user = c.windll.user32
    bounds = RECT()
    assert user.GetClientRect(hwnd, c.byref(bounds))
    scale = user.GetDpiForWindow(hwnd) / 96
    x = round(bounds.right / 2 + (fraction - .5) * 160 * scale)
    y = bounds.bottom - round(33 * scale)
    for msg, buttons in [(512,0), (513,1), (514,0)]:
        user.PostMessageW(hwnd, msg, buttons, x | y << 16)
        time.sleep(.07)


def run(args, root):
    if args.gui:
        c.windll.user32.SetProcessDpiAwarenessContext(-4)
    local = args.fixture
    gui = args.gui
    device = gui or args.device
    mode = "gui" if gui else "queue-device-probe" if device else "queue-probe"
    src = "yt:" + os.environ.get("AUTHORIZED_ID", "")
    if local:
        from reliability import dash
        src = root / "reference.m4a"
        src.write_bytes(dash("absolute")[0])
    tone = Path("tests/fixtures/tone.m4a").resolve()
    other = root / "next.m4a"
    other.write_bytes(tone.read_bytes())
    profile = root / "SondleAudioV2"
    profile.mkdir(exist_ok=True)
    library = profile / "library.json"
    if not library.exists():
        library.write_text(json.dumps(dict(version=2, volume=.02, likes=[], skip_failed=False)))
    env = dict(os.environ, LOCALAPPDATA=str(root), APPDATA=str(root), SONDLE_PLAYBACK_TRACE="1")
    script = "ready,64000,past=61000,seek=92000,ready,1900,past=93000,pause,paused,700,resume,ready,seek=15000,ready,1800,past=16000,seek=92000,ready,2000,past=93000,end"
    if local:
        script = script.replace("64000,past=61000", "4200,past=3000").replace(",end", ",next,ready,end")
    argv = [args.binary.resolve(), mode] + ([src, tone, other] if gui else [script,src]+([tone,other] if local else []))
    out = dict(sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(), mode=mode,
               source="synthetic" if local else "provider", endpoint="UNVERIFIED", resolution="UNVERIFIED",
               bytes=0, responses=0, pcm_ms=0, seeks=[], natural=0, failures=[], pulls=0)
    events = {}
    def values(k):
        return events.get(k, [])
    def observe(proc):
        for line in proc.stderr:
            panic = re.search(rb"panicked at .*?([a-z_]+\.rs:\d+:\d+)", line)
            if panic:
                out["panic"] = panic[1].decode()
            if line.startswith(b"resolver_result="):
                result = json.loads(line.split(b"=", 1)[1])
                error = result["error"]
                out["resolution"] = "resolved" if not error else (
                    error if error in ("BotVerificationRequired","RateLimited","LoginRequired","HttpForbidden",
                    "HttpUnauthorized","Network","TransientNetwork","Unplayable","InvalidResponse","NoDirectAudio",
                    "AgeVerificationRequired","CipheredAudio","ProtectedAudio","BootstrapMissing","PlayerError")
                    else "unavailable")
                out["requests"] = result["requests"]
            if not line.startswith(b"playback_trace="):
                continue
            e = json.loads(line.split(b"=",1)[1])
            k, v = e["stage"], e["value"]
            if k in ("policy_fresh","policy_no_store","policy_no_cache","policy_expired","format_aac_lc","format_opus","transfer_invalid","prediction_failed","transport_failure","sidx_ready","seek_superseded","audio_starvation"):
                out[k] = out.get(k, 0)+1
            if k in ("range_start","range_end","range_headers","returned_start","returned_end","range_ready","transfer_cancelled","transfer_invalid","transfer_denied","transfer_rate_limit","transfer_transient","transfer_failed","request_timeout","request_interrupted","transport_failure","seek_start","sidx_jump","seek","target_ms","seek_failed","prediction_failed","obsolete_ahead_timeout","seek_superseded","ahead_ready","ahead_wait","transfer_retry","schedule_foreground","schedule_ahead","schedule_background","cache_miss","rollback_ms","ticket_renew"):
                trail = out.setdefault("trail", [])
                trail.append([k,v])
                del trail[:-35]
            if k == "range_headers" and v in (401,403,404,410,429):
                out["refusal"] = v
            if k == "seek_start" and "before_seek_ms" not in out:
                out["before_seek_ms"] = out["pcm_ms"]
            if k == "range_ready":
                out["bytes"] += v
            if k == "range_headers" and v == 206:
                out["responses"] += 1
            if k == "consumed_ms":
                out["pcm_ms"] = max(v, out["pcm_ms"])
            if k in ("output_pull","first_mixer_pull","seek_mixer_pull"):
                out["pulls"] += 1
            if k == "queue_natural":
                out["natural"] += 1
            if k in ("queue_failure_skip","premature_eof","open_failure","media_failure","provider_failure",
                     "seek_terminal","seek_failed","decoder_failure","rollback_ms","transfer_denied","transfer_rate_limit"):
                out["failures"].append(k)
            if k in ("landed_ms","prepared_epoch","consumed_epoch","consumed_us","pcm_epoch","pcm_end_us",
                     "target_ms","consumed_ms","decoded_ms","duration_ms","epoch","submitted","output_pull"):
                events.setdefault(k, []).append(v)

    proc = subprocess.Popen(argv, cwd=root, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    reader = threading.Thread(target=observe, args=(proc,), daemon=True)
    reader.start()
    stack = ExitStack()
    meter = sessions = hwnd = None
    step = "startup"
    def until(predicate, seconds):
        nonlocal meter, sessions
        start = time.monotonic()
        while time.monotonic()-start < seconds:
            if out["failures"] or out["resolution"] not in ("UNVERIFIED","resolved"):
                raise InterruptedError
            if predicate():
                return
            if proc.poll() is not None:
                raise InterruptedError
            if sessions and out["endpoint"] != "signal":
                try:
                    meter = meter or em.find_meter(sessions, proc.pid, stack)
                    if meter:
                        peak = c.c_float()
                        em.call(meter, 3, c.pointer(peak))
                        if peak.value > 1e-4:
                            out["endpoint"] = "signal"
                except OSError:
                    sessions = None
            time.sleep(.05)
        raise TimeoutError

    try:
        if device:
            import endpoint_meter as em
            try:
                sessions = stack.enter_context(em.manager())
            except OSError:
                pass
        if gui:
            until(lambda: window(proc.pid), 15)
            hwnd = window(proc.pid)
            time.sleep(.65)
            key(hwnd, 32)
            until(lambda: out["pulls"], 35)
            step = "continuous"
            until(lambda: out["pcm_ms"] >= (6000 if local else 61000), 90)
            step = "pause"
            c.windll.user32.PostMessageW(hwnd, 0x319, hwnd, 14 << 16)
            time.sleep(.6)
            before = len(values("consumed_ms"))
            time.sleep(1.3)
            assert before == len(values("consumed_ms"))
            c.windll.user32.PostMessageW(hwnd, 0x319, hwnd, 14 << 16)
            until(lambda: len(values("consumed_ms")) > before, 5)
            out["pause_resume"] = True
            for i, fraction in enumerate([.65,.15,.65], 1):
                step = "seek"
                previous = values("consumed_ms")[-1]
                scrub(hwnd, fraction)
                time.sleep(.4)
                relative = len(values("target_ms")) < i and not out.get("refusal") and not out["failures"]
                if relative:
                    key(hwnd, 37 if i == 2 else 39)
                until(lambda: len(values("landed_ms")) >= i and out["pulls"] >= i+1, 12)
                target = values("landed_ms")[-1]
                if relative:
                    assert abs(target - previous - (-5000 if i == 2 else 5000)) < 2200
                else:
                    assert abs(target / values('duration_ms')[0] - fraction) < .03
                until(lambda: target+700 <= values("consumed_ms")[-1] < target+3200, 5)
            step = "skip"
            assert not out["natural"]
            c.windll.user32.PostMessageW(hwnd, 0x319, hwnd, 11 << 16)
            until(lambda: out["natural"] >= 2, 25)
            out["skip_to_local"] = True
        else:
            if device:
                until(lambda: proc.poll() is not None, 900)
            proc.wait(timeout=900)
            reader.join()
            assert proc.returncode == 0 and out["natural"] == (2 if local else 1)
        step = "consumer"
        assert not out["failures"] and out["pulls"] >= 4
        if not local:
            assert out["resolution"] == "resolved" and out["bytes"] and out["responses"]
            assert out.get("before_seek_ms",0) >= 61000
            assert out.get("format_aac_lc") or out.get("format_opus")
        prepared = values("prepared_epoch")
        epochs = values("consumed_epoch" if device else "pcm_epoch")
        times = values("consumed_us" if device else "pcm_end_us")
        assert len(prepared) == len(set(prepared)) == len(values("landed_ms")) == 3
        for i, (epoch, landed) in enumerate(zip(prepared, values("landed_ms"))):
            assert abs(landed-values("target_ms")[i]) <= 40
            if not gui:
                assert landed == (92000,15000,92000)[i]
            actual = times[epochs.index(epoch)]//1000
            assert abs(actual-landed) < 200
            out["seeks"].append([epoch,landed,actual])
        step = "complete"
    except (AssertionError, InterruptedError, TimeoutError, ValueError, IndexError, subprocess.TimeoutExpired) as e:
        out["stop"] = type(e).__name__
    finally:
        if out["failures"]:
            time.sleep(.5)
        out["early_exit"] = proc.poll()
        if hwnd and proc.poll() is None:
            c.windll.user32.PostMessageW(hwnd, 16, 0, 0)
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                pass
        if proc.poll() is None:
            proc.kill()
        proc.wait()
        reader.join(3)
        stack.close()
    out["step"] = step
    out["observed_epochs"] = values("consumed_epoch")
    out["landings"] = values("landed_ms")
    out["result"] = "FAIL"
    if out.get("refusal") and not out["bytes"]:
        out["result"] = "UNVERIFIED"
    elif step == "complete":
        out["result"] = "PASS" if not device or out["endpoint"] == "signal" else "UNVERIFIED"
    elif (not local and out["resolution"] != "resolved") or (
            not out["bytes"] and "transfer_denied" in out["failures"]) or (
            device and not out["pulls"] and out["endpoint"] == "UNVERIFIED"):
        out["result"] = "UNVERIFIED"
    out["live"] = "SKIPPED" if local else ("UNVERIFIED" if out.get("refusal") else out["result"])
    print(json.dumps(out), flush=True)
    return {"PASS":0,"FAIL":1,"UNVERIFIED":2}[out["result"]]


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--gui", action="store_true")
    modes.add_argument("--device", action="store_true")
    parser.add_argument("--fixture", action="store_true", help="synthetic control only")
    args = parser.parse_args()
    if not args.fixture and not re.fullmatch("[A-Za-z0-9_-]{11}", os.environ.get("AUTHORIZED_ID","")):
        print("UNVERIFIED - authorized recording missing or invalid")
        raise SystemExit(2)
    with tempfile.TemporaryDirectory() as tmp:
        raise SystemExit(run(args, Path(tmp)))
