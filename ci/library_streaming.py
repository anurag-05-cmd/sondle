"""Opt-in Windows comparison. Test driver only. Never saves media or raw stderr."""
import argparse
from collections import Counter, defaultdict
from contextlib import ExitStack
import ctypes as c
import hashlib
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from bench_ranges import Handler
from playback_stress import pcm
import windows_memory as wm
import endpoint_meter as meter

ROOT = Path(__file__).resolve().parents[1]
FEED = ROOT / "tools/library-speech.xml"


def run(exe, backend, name, script, sources, seconds, device=False):
    env = dict(os.environ, SONDLE_STREAM_BACKEND=backend, SONDLE_PLAYBACK_TRACE="1")
    out = dict(case=name, backend=backend, sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
               requested=len(sources), endpoint="UNVERIFIED", status="INCOMPLETE")
    codes, stages = Counter(), Counter()
    tracks, seeks, samples = [], [], []
    event = defaultdict(dict)
    faults = {"seek_failed", "rollback_ms", "media_read_refused", "queue_failure_skip",
              "provider_failure", "open_failure", "premature_eof", "media_failure",
              "decoder_packet_failure", "transfer_denied", "transfer_rate_limit"}

    def consume(pipe):
        for line in pipe:
            if not line.startswith(b"playback_trace="):
                continue
            row = json.loads(line.split(b"=", 1)[1])
            k, v, t = row["stage"], row["value"], row["us"]
            info = event[row["op"]]
            stages[k] += 1
            if k == "range_headers":
                codes[v] += 1
            if k == "range_ready":
                info.setdefault("prefix_us", t)
                info["verified"] = info.get("verified", 0) + v
            if k in ("source_rss", "source_direct", "seek_requested_ms", "range_start"):
                info.setdefault(k, t)
            if k in ("backend_reqwest", "backend_hyper"):
                info["client"] = k
            if k in ("rss_resolve_us", "body_bytes_at_first_pcm", "media_bytes_total",
                     "landed_ms", "target_ms", "last_consumed_ms", "pcm_end_us"):
                info[k] = v
            if k in ("first_mixer_pull", "first_pull_us"):
                start = info.get("source_rss", info.get("source_direct"))
                if start is not None:
                    info["pcm_us"] = (t if k == "first_mixer_pull" else v) - start
                    info["first_bytes_us"] = info.get("prefix_us", start) - start
                    tracks.append(info)
            if k == "seek_mixer_pull":
                if "seek_requested_ms" in info:
                    info["elapsed_us"] = t - info["seek_requested_ms"]
                seeks.append(info)

    with tempfile.TemporaryDirectory() as tmp, ExitStack() as stack:
        env.update(LOCALAPPDATA=tmp, APPDATA=tmp, TEMP=tmp, TMP=tmp)
        sessions = peak = None
        if device:
            try:
                sessions = stack.enter_context(meter.manager())
            except OSError:
                pass
        start = time.monotonic()
        with subprocess.Popen([exe, "queue-device-probe" if device else "queue-probe",
                               script, *sources], env=env, cwd=tmp, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE) as app:
            reader = threading.Thread(target=consume, args=(app.stderr,))
            reader.start()
            try:
                while app.poll() is None and time.monotonic()-start < seconds:
                    if sessions and out["endpoint"] == "UNVERIFIED":
                        try:
                            peak = peak or meter.find_meter(sessions, app.pid, stack)
                            if peak:
                                level = c.c_float()
                                meter.call(peak, 3, c.pointer(level))
                                if level.value > .0001:
                                    out.update(endpoint="SIGNAL", first_signal_ms=round((time.monotonic()-start)*1000, 2))
                        except OSError:
                            sessions = None
                    try:
                        cpu = wm.cpu_seconds(app.pid)
                        values, partial = wm.sample(app.pid)
                        if values[0] and not partial:
                            samples.append([round(time.monotonic()-start, 3), len(tracks),
                                            cpu, *values, wm.private_ws(app.pid)])
                    except OSError:
                        if app.poll() is None:
                            raise
                    time.sleep(.075)
            finally:
                if app.poll() is None:
                    app.kill()
                    out["timeout"] = True
                out["exit"] = app.wait()
                reader.join()
    out.update(operations=tracks, seeks=seeks, codes=dict(codes), natural=stages["queue_natural"],
               retries=stages["transfer_retry"], starvation=stages["sink_starved"],
               errors={k: stages[k] for k in faults if stages[k]}, samples=samples,
               resolved=stages["rss_resolve_us"], attempts=stages["source_rss"]+stages["source_direct"])
    client = "backend_hyper" if backend == "library" else "backend_reqwest"
    ok = (not out["exit"] and not out["errors"] and codes[206] and len(tracks)
          and all(t.get("client") == client and t.get("body_bytes_at_first_pcm") for t in tracks))
    if name in ("public", "device", "long"):
        ok = ok and len(tracks) == out["natural"] == out["resolved"] == len(sources)
        ok = ok and all(t.get("last_consumed_ms", 0) > 0 for t in tracks)
        ok = ok and tracks[0]["body_bytes_at_first_pcm"] < tracks[0]["media_bytes_total"]
        if name == "long":
            ok = ok and tracks[0]["last_consumed_ms"] > 120000
        if device:
            ok = ok and out["endpoint"] == "SIGNAL"
    elif name == "switch":
        ok = ok and len(tracks) == 501
    elif name == "seek":
        ok = ok and len(seeks) >= 3 and len(tracks) >= 2 and all(
            abs(s.get("landed_ms", -1000) - s.get("target_ms", -2000)) <= 30
            and s.get("pcm_end_us", 0) > 0 for s in seeks)
    if ok:
        out["status"] = "PASS"
    print(json.dumps(out, separators=(",", ":")), flush=True)
    return bool(ok)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("case", choices=("switch", "public", "long", "seek", "device"))
    parser.add_argument("backend", choices=("native", "library"))
    args = parser.parse_args()
    def exercise(script, sources, seconds):
        return run(args.exe.resolve(), args.backend, args.case, script, sources, seconds, args.case == "device")
    def item(index):
        return f"rss:{index}:{FEED}"
    if args.case == "public":
        return exercise("end", [item(i) for i in range(1, 32)], 180)
    if args.case == "long":
        return exercise("end", [item(32)], 300)
    if args.case == "device":
        return exercise("end", [item(1)], 55)
    if args.case == "seek":
        return exercise("ready,seek=118000,ready,1500,past=119000,pause,paused,400,resume,ready,"
                        "seek=2000,ready,750,past=2400,seek=118000,ready,800,past=118400,"
                        "seek=15000,seek=16000,seek=18000,ready,900,past=18300,next,ready,200",
                        [item(32),item(1)], 110)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.case = (pcm(16000, 5), .01, 0)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            return exercise("repeat-all,ready,40," + "next,ready,40,"*500+"400",
                            [f"http://127.0.0.1:{server.server_port}/{i}" for i in range(2)], 150)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    raise SystemExit(0 if main() else 1)
