"""Opt-in playback study. CLI arguments are never included in the measurements."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

import windows_memory


def summarize(lines):
    ops = {}
    for line in lines:
        if line.startswith("playback_trace="):
            event = json.loads(line.split("=", 1)[1])
            ops.setdefault(event["op"], []).append(event)
    result = []
    for op, events in ops.items():
        start = events[0]["us"]
        row = dict(op=op, origin=events[0]["stage"], start=start,
                   resolver_requests=0, ranges=0, verified_bytes=0)
        for e in events:
            key = e["stage"]
            row.setdefault(key, round((e["us"] - start) / 1000, 3))
            if key in ("pcm_epoch", "prepared_epoch", "pcm_end_us", "underruns"):
                row[key] = e["value"]
            if key == "landed_ms":
                row["position"] = e["value"]
            if key == "range_headers" and e["value"] != 206:
                row["http_failure"] = e["value"]
            if key == "ahead_ready":
                row["ahead_ready_count"] = row.get("ahead_ready_count", 0)+1
            if key == "sink_starved":
                row["starvations"] = row.get("starvations", 0)+1
            if "submitted" not in row and "seek_submitted" not in row:
                if key == "resolver_request":
                    row["resolver_requests"] += 1
                if key == "range_start":
                    row["ranges"] += 1
                if key == "range_ready":
                    row["verified_bytes"] += e["value"]
        result.append(row)
    return result


def run(binary, args, timeout=90, interval=.05):
    # Playback and Tokio can write concurrently. Give the JSON protocol and
    # diagnostic stderr independent handles so records cannot interleave.
    with tempfile.TemporaryFile(mode="w+b") as out, tempfile.TemporaryFile(mode="w+b") as err:
        start = time.monotonic()
        proc = subprocess.Popen([binary, *args], env=dict(os.environ, SONDLE_PLAYBACK_TRACE="1"),
                                stdin=subprocess.DEVNULL, stdout=out, stderr=err)
        samples = []
        expired = False
        try:
            while proc.poll() is None:
                elapsed = time.monotonic() - start
                if elapsed > timeout:
                    expired = True
                    break
                try:
                    memory, partial = windows_memory.sample(proc.pid)
                    cpu = windows_memory.cpu_seconds(proc.pid)
                    if memory[0] and not partial:
                        samples.append([round(elapsed, 3), cpu, *memory])
                except OSError:
                    if proc.poll() is None:
                        raise
                time.sleep(interval)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait()
        out.seek(0)
        lines = out.read().decode(errors="replace").splitlines()
        err.seek(0)
        diagnostics = err.read().decode(errors="replace").splitlines()
    rows = summarize(diagnostics)
    lines.extend(diagnostics)
    return dict(fallback=[s for s in lines if s.startswith("fallback_fixture")],code=proc.returncode, timeout=expired, operations=rows,
                completed=[json.loads(s) for s in lines if s.startswith("{") and '"track_complete"' in s],
                samples=samples, peak_ws=max((s[2] for s in samples), default=None),
                peak_private=max((s[3] for s in samples), default=None),
                cpu_ms=round(samples[-1][1]*1000, 2) if samples else None,
                error=next((s.partition("sondle: ")[2] for s in lines if s.startswith("sondle: ")
                            and s.partition("sondle: ")[2].isalpha()), None))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--count", type=int, default=1)
    p.add_argument("--script", default="ready,1500,next,ready,prev,ready,100")
    p.add_argument("--timeout", type=int, default=90)
    p.add_argument("--interval", type=float, default=.05)
    p.add_argument("--engine", action="store_true")
    p.add_argument("--device", action="store_true")
    p.add_argument("--rotate", action="store_true")
    p.add_argument("--sources", nargs="+", required=True)
    args = p.parse_args()
    with args.output.open("x") as dest:
        for i in range(args.count):
            entries = args.sources
            if args.rotate:
                k = i % len(entries)
                entries = (entries[k:]+entries[:k])[:2]
            mode = ["engine-headless"] if args.engine else ["queue-device-probe" if args.device else "queue-probe", args.script]
            result = run(args.binary.resolve(), mode+entries, args.timeout, args.interval)
            print(json.dumps(result), file=dest, flush=True)
            print(i, result["code"], [op.get("submitted") for op in result["operations"] if "worker" in op], flush=True)
            if result["code"]:
                raise SystemExit("Playback failed. See measurements before continuing.")
