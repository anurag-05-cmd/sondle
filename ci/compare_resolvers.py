"""Windows-only, explicit authorized test inputs. Never log IDs, URLs or raw output."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
from collections import defaultdict

import profile_desktop


def summary(values):
    ordered = sorted(values)
    return {"n": len(values), "p50_ms": statistics.median(values),
            "p95_ms": ordered[math.ceil(len(values) * .95) - 1]}


def run(app, provider, mode, video, timeout):
    with tempfile.TemporaryDirectory() as scratch, tempfile.TemporaryFile() as log:
        env = dict(os.environ, SONDLE_RESOLVER=provider, LOCALAPPDATA=scratch, TEMP=scratch, TMP=scratch)
        for name in ("SONDLE_YT_DLP", "VELOCE_YT_DLP", "SONDLE_QUICKJS", "VELOCE_QUICKJS", "GH_TOKEN"):
            env.pop(name, None)
        arg = video if mode == "resolver-bench" else "yt:" + video
        with subprocess.Popen([app, mode, arg], cwd=scratch, env=env, stdin=subprocess.DEVNULL,
                              stdout=log, stderr=log) as proc:
            try:
                try:
                    data = profile_desktop.measure(proc, 0, timeout)
                except (RuntimeError, OSError):
                    data = {"partial": 1}
                expired = proc.poll() is None
            finally:
                if proc.poll() is None:
                    proc.kill()
                proc.wait(timeout=10)
        log.seek(0)
        lines = log.read(262144).decode("utf8", errors="replace").splitlines()
    data.update(provider=provider, mode=mode, timeout=expired, code=proc.returncode)
    data["ok"] = False
    for line in lines:
        if line.startswith("audio_track_first_pcm_ms=") and line.split("=")[1].isdigit():
            data["first_pcm_ms"] = int(line.split("=")[1])
        if line.startswith("playback_provider="):
            if line != "playback_provider=" + provider:
                raise RuntimeError("Unexpected resolver")
            data["selected"] = True
        try:
            obj = json.loads(line.removeprefix("resolver_result="))
        except ValueError:
            continue
        if not isinstance(obj, dict):
            continue
        if obj.get("provider") == provider:
            if obj.get("error"):
                reason = str(obj["error"])
                data["error"] = reason if re.fullmatch(r"[A-Za-z]{1,64}(?:\(\d{1,10}\))?", reason) else "redacted"
            if obj.get("pass") in ("cold", "warm"):
                if obj["ok"]:
                    data[obj["pass"]] = obj["ms"]
                    data["bitrate"] = obj["bitrate"]
            if "requests" in obj:
                data["resolver_requests"] = data.get("resolver_requests", 0) + obj["requests"]
                data["response_bytes"] = data.get("response_bytes", 0) + obj["bytes"]
        if obj.get("event") == "track_complete":
            data["completed"] = bool(obj.get("duration_verified"))
            data["seconds"] = obj.get("decoded_seconds")
            data["transport"] = obj.get("transport")
    data["ok"] = proc.returncode == 0 and not expired and (
        "warm" in data if mode == "resolver-bench" else bool(data.get("completed") and data.get("selected")))
    return data


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("player", type=Path)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--blender", action="store_true", help="Big Buck Bunny, Blender Foundation CC BY 3.0")
    source.add_argument("--authorized-ids", type=Path, help="one authorized video ID per line, up to 500")
    parser.add_argument("--full", action="store_true", help="also decode successful resolutions headlessly")
    parser.add_argument("--timeout", type=int, default=1800)
    args = parser.parse_args()
    if args.authorized_ids and args.authorized_ids.stat().st_size > 16384:
        parser.error("oversized corpus manifest")
    ids = ["wuRe9VnV1js"] if args.blender else args.authorized_ids.read_text("ascii").splitlines()
    if not 1 <= len(ids) <= 500 or len(set(ids)) != len(ids) or not all(re.fullmatch(r"[\w-]{11}", v, re.ASCII) for v in ids):
        parser.error("expected distinct 11-character IDs")
    if not 1 <= args.timeout <= 86400:
        parser.error("invalid timeout")
    values = defaultdict(list)
    successes = defaultdict(int)
    blocked = set()
    binary = args.player.resolve(strict=True)
    print("binary_bytes", binary.stat().st_size)
    for i, video in enumerate(ids):
        order = ["innertube", "yt-dlp"]
        if i % 2:
            order.reverse()
        for provider in order:
            if provider in blocked:
                continue
            for mode in (["resolver-bench", "engine-headless"] if args.full else ["resolver-bench"]):
                row = run(binary, provider, mode, video, 130 if mode == "resolver-bench" else args.timeout)
                print("probe", i + 1, json.dumps(row, separators=(",", ":")), flush=True)
                if not row["ok"]:
                    if row.get("error") not in {"NoDirectAudio", "CipheredAudio", "Unplayable", "ProtectedAudio"}:
                        blocked.add(provider)
                    break
                successes[(provider, mode)] += 1
                for key in ("cold", "warm", "first_pcm_ms"):
                    if key in row:
                        values[(provider, key)].append(row[key])
    for key, times in values.items():
        print(*key, summary(times))
    for key, n in successes.items():
        print(*key, "verified", n, "of", len(ids))


if __name__ == "__main__":
    main()
