"""One authorized reference, no access retries or disclosure of signed media URLs."""
import json
import os
from pathlib import Path
import subprocess
import sys

# Big Buck Bunny, (c) 2008 Blender Foundation, https://peach.blender.org/about/
app = Path(sys.argv[1]).resolve(strict=True)
probe = subprocess.run([app, "engine-headless", "yt:wuRe9VnV1js"], stdin=subprocess.DEVNULL,
                       env=dict(os.environ, SONDLE_PLAYBACK_TRACE="1"),
                       capture_output=True, text=True, timeout=660)
# Only numeric timing, byte counts and typed statuses may leave this process.
metrics = {}
stages={}
for line in probe.stderr.splitlines():
    if line.startswith("playback_trace="):
        event = json.loads(line.partition("=")[2])
        if event["stage"] in {"command","worker","resolver_wait","resolver_acquired","resolver_done","range_start","range_ready","decoder_start","decoder_ready","decoded","submitted"}:
            stages.setdefault(event["stage"],event["us"])
        if event["stage"] in {"format_aac_lc", "format_opus", "fallback_open_us", "decoder_fallback", "audio_bitrate", "ticket_remaining_s", "range_start",
                              "range_end", "range_headers", "received_bytes", "verified_blocks",
                              "playback_position_ms"}:
            metrics[event["stage"]] = int(event["value"])
print("Stage times in microseconds",stages)
print("Last media telemetry", metrics or "no media ticket", flush=True)
rows = [json.loads(line) for line in probe.stdout.splitlines() if line.startswith("{")]
if probe.returncode:
    # Diagnostic runs distinguish an external refusal from a broken decoder.
    # The default standalone acceptance check still fails on any incomplete run.
    reason = next((row.get("provider_error") for row in rows if row.get("event") == "track_error"), None)
    if sys.argv[2:] == ["--report-provider"] and reason in {
        "MediaForbidden", "MediaGone", "HttpForbidden", "HttpUnauthorized",
        "BotVerificationRequired", "LoginRequired", "AgeVerificationRequired",
        "RateLimited", "Unplayable", "LiveStreamOffline", "TransientNetwork",
        "Upstream(500)", "Upstream(502)", "Upstream(503)", "Upstream(504)",
    }:
        print(f"::warning::Live reference playback unverified ({reason})")
        raise SystemExit(0)
    # Include only the provider enum. Never print the remote response or URL.
    for line in probe.stderr.splitlines():
        if line.startswith("resolver_result="):
            reason = json.loads(line.split("=", 1)[1]).get("error")
            if reason and reason.isalpha():
                raise SystemExit(f"Native reference failed ({reason})")
    raise SystemExit("Native reference failed during transport or decoding")

done = [row for row in rows if row.get("event") == "track_complete"]
if not (any(r.get("event") == "track_open" and r.get("source") == "innertube" for r in rows)
        and any(r.get("event") == "first_pcm" for r in rows)
        and len(done) == 1 and done[0].get("duration_verified") is True
        and done[0].get("samples", 0) > 480_000
        and done[0].get("transport", {}).get("verified_blocks", 0) > 1
        and rows[-1].get("event") == "finished" and rows[-1].get("completed") == 1):
    raise SystemExit("Incomplete native reference playback")
print("Native playback passed", done[0]["samples"], "samples in", done[0]["decoded_seconds"], "seconds")
