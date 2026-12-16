"""Short multiblock seek comparison using the two unmodified Windows players."""
import http.server
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "ci"))
from fragmented_fixture import fragmented_aac

payload = fragmented_aac(Path("tests/fixtures/tone.m4a").read_bytes(), fragment_count=40)
requests = []


class Recording(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        match = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
        if not match:
            self.send_error(400)
            return
        start, end = map(int, match.groups())
        end = min(end, len(payload) - 1)
        requests.append((start, end))
        time.sleep(.015)
        self.send_response(206)
        self.send_header("Content-Range", f"bytes {start}-{end}/{len(payload)}")
        self.send_header("Content-Length", str(end-start+1))
        self.send_header("ETag", '"seek-fixture"')
        self.end_headers()
        self.wfile.write(payload[start:end+1])


def exercise(exe, address, candidate):
    requests.clear()
    targets = [42000, 500, 42000, 500]
    script = "ready," + "".join(f"seek={ms},ready," for ms in targets) + "60"
    p = subprocess.run([str(Path(exe).resolve()), "queue-probe", script, address],
                       capture_output=True, text=True, timeout=25,
                       env=dict(os.environ, SONDLE_PLAYBACK_TRACE="1"))
    if p.returncode:
        raise RuntimeError(p.stderr[-1600:])
    trace = [json.loads(line.split("=", 1)[1]) for line in p.stderr.splitlines()
             if line.startswith("playback_trace=")]
    def times(name):
        return [e["us"] for e in trace if e["stage"] == name]
    starts = times("seek_command")
    ends = times("seek_submitted")
    pulls = times("seek_mixer_pull")
    assert len(starts) == len(ends) == len(targets)
    if candidate:
        assert len(pulls) == len(targets)
    print(exe, "ranges", len(requests), "transferred", sum(b-a+1 for a,b in requests))
    for i, (a, b) in enumerate(zip(starts, ends)):
        events = [e for e in trace if a <= e["us"] <= b]
        hits = sum(e["stage"] == "seek_cache_hit" for e in events)
        reads = sum(e["stage"] == "range_start" for e in events)
        landed = next(e["value"] for e in events if e["stage"] == "landed_ms")
        assert abs(landed - targets[i]) <= 30, landed
        print(exe, "jump", targets[i], "submit_ms", (b-a)/1000, "pull_ms",
              (pulls[i]-a)/1000 if candidate else "unavailable", "hits", hits, "reads", reads)
        if candidate and i >= 2:
            assert reads == 0, "repeated seek fetched more bytes"


with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Recording) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        for i, player in enumerate(sys.argv[1:]):
            exercise(player, f"http://127.0.0.1:{server.server_port}/audio", i == 1)
    finally:
        server.shutdown()
