"""Loopback stress for the exact Windows candidate. No credentials or live media."""
from concurrent.futures import ThreadPoolExecutor
import http.server
import io
import math
import os
from pathlib import Path
import random
import re
import statistics
import struct
import sys
import threading
import wave

from bench_ranges import Handler, fragmented_aac
from fragmented_fixture import child
from startup import run
from stress_ranges import tone


def pcm(rate, seconds):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as f:
        f.setparams((1, 2, rate, 0, "NONE", "not compressed"))
        f.writeframes(b"\x80\x00\x80\xff" * (rate * seconds // 2))
    return buf.getvalue()


def opus_webm():
    # Four seconds of 20 ms Opus silence in one WebM cluster.
    def e(tag, payload):
        if isinstance(payload, int):
            payload = payload.to_bytes(max(1, (payload.bit_length()+7)//8), "big")
        return bytes.fromhex(tag) + (0x10000000 | len(payload)).to_bytes(4, "big") + payload
    header = e("1a45dfa3", e("4286",1)+e("42f7",1)+e("42f2",4)+e("42f3",8)
               +e("4282",b"webm")+e("4287",4)+e("4285",2))
    info = e("1549a966",e("2ad7b1",1000000)+e("4d80",b"Sondle")+e("5741",b"Sondle")
             +e("4489",struct.pack(">d",4000.)))
    head = b"OpusHead"+struct.pack("<BBHIhB",1,1,0,48000,0,0)
    tracks = e("1654ae6b",e("ae",e("d7",1)+e("73c5",1)+e("83",2)+e("86",b"A_OPUS")
               +e("63a2",head)+e("23e383",20000000)+e("e1",e("b5",struct.pack(">d",48000.))+e("9f",1))))
    cluster = e("1f43b675",e("e7",0)+b"".join(e("a3",b"\x81"+struct.pack(">hB",20*i,0x80)
                +b"\xf8\xff\xfe") for i in range(200)))
    return header+e("18538067",info+tracks+cluster)


class Faults(Handler):
    def do_GET(self):
        pos = int(re.match(r"bytes=(\d+)-", self.headers["Range"])[1])
        self.server.requests.append((self.path, pos))
        data = self.server.audio.get(self.path, self.server.audio["/wav"])
        if pos >= 1048576 and self.path in ("/403", "/429", "/500", "/short", "/once"):
            if self.path == "/short":
                self.send_response(206)
                size = min(int(self.headers["Range"].split("-")[1])+1, len(data))-pos
                self.send_header("Content-Length", str(size))
                self.send_header("Content-Range", f"bytes {pos}-{pos+size-1}/{len(data)}")
                self.send_header("ETag", '"fixture-1"')
                self.end_headers()
                self.wfile.write(data[pos:pos+size//2])
                self.close_connection = True
                return
            if self.path != "/once" or not self.server.retried:
                self.server.retried = True
                self.send_error(503 if self.path == "/once" else int(self.path[1:]))
                return
        self.send_range(data, self.server.delay, 0)


def stress(binary, server):
    addr = f"http://127.0.0.1:{server.server_port}"
    peaks = []

    def check(mode, *args):
        r = run(binary, [mode, *args], timeout=110)
        assert not r["timeout"] and r["code"] == 0, (mode, str(args[0])[:100], r["error"], r["operations"][-2:])
        if r["samples"]:
            peak=max(r["samples"],key=lambda s:s[4])
            peaks.append(peak[4])
            assert peak[4] < 150 * 1024**2, (mode, "tree WS peak", peak, "first", r["samples"][0],"last",r["samples"][-1])
        return r

    def queue(script, *paths):
        r = check("queue-probe", script, *(addr + p for p in paths))
        if "past=61000" in script:
            # Bound commit growth after decoder initialization, including child processes.
            steady = [s[5] for s in r["samples"] if s[0] >= 10]
            assert len(steady) >= 50, "Incomplete soak"
            growth = statistics.median(steady[-20:]) - statistics.median(steady[:20])
            print("Paced process tree commit peak/growth bytes", max(steady), growth, flush=True)
            assert growth < 8 * 1024**2, "Unexpected steady-state growth"
        return r["operations"]

    source = Path("tests/fixtures/tone.m4a").read_bytes()
    mdia = child(child(child(b"\0"*8+source, b"moov"), b"trak"), b"mdia")
    rate = struct.unpack_from(">I", child(mdia, b"mdhd"), 20)[0]
    table = child(child(child(mdia, b"minf"), b"stbl"), b"stsz")
    seconds = struct.unpack_from(">I", table, 16)[0] * 8 * 1024 / rate
    count = math.ceil(190 / seconds)
    server.audio = {"/webm": opus_webm(), "/aac": fragmented_aac(source, count), "/wav": pcm(8000, 180),
                    "/long": pcm(22050, 600)}
    server.delay = 0
    server.requests = []
    full = check("fixture-fast", addr+"/aac", addr+"/wav", addr+"/long")
    lengths = [x["decoded_seconds"] for x in full["completed"]]
    assert len(lengths) == 3 and all(abs(a-b) < .1 for a, b in zip(lengths, [count*seconds, 180, 600])), lengths
    print("Full AAC/PCM seconds", lengths, flush=True)
    opus = check("fixture-fast", addr+"/webm")
    assert abs(opus["completed"][0]["decoded_seconds"]-4) < .01, opus["completed"]
    print("Verified WebM/Opus 4 s", flush=True)
    server.delay = .05
    offline = check("studio-offline-probe", str(server.server_port))
    server.delay = 0
    print("Fallback metrics", offline["fallback"])
    seeks = [o for o in offline["operations"] if "seek_submitted" in o]
    assert len(seeks) == 2 and all(o["ranges"] == 0 for o in seeks), seeks
    assert any("offline_copy" in o for o in offline["operations"])
    print("Verified M4A transfer, duration rejection, index restore and offline seeks without network", flush=True)
    tones = [tone(i) for i in range(25)]
    for i, (data, _) in enumerate(tones):
        server.audio[f"/tone{i}"] = data
    for _ in range(10):
        r = check("fixture-fast", *(addr+f"/tone{i}" for i in range(25)))
        assert [x["samples"] for x in r["completed"]] == [n for _, n in tones]
        if len(r["samples"]) > 1:
            assert r["samples"][-1][3] - r["samples"][0][3] < 32*1024**2
    print("250 exact PCM completions", flush=True)
    for path in ("/403", "/429", "/500", "/short"):
        server.requests.clear()
        queue("ready,seek=96000,failed", path, "/never")
        assert all(p == path for p, _ in server.requests) and any(n >= 1048576 for _, n in server.requests)
    # Cross the same 1 MiB boundary with ordinary paced reads after a successful seek.
    queue("ready,seek=57000,ready,failed", "/403", "/never")
    server.retried = False
    queue("ready,seek=96000,ready,100", "/once")
    assert server.retried
    server.audio["/eof"] = server.audio["/wav"][:16044]
    queue("failed", "/eof", "/never")
    assert not any(p == "/never" for p, _ in server.requests)
    print("Faults retained selection and queue, transient 503 recovered", flush=True)
    queue("ready,pause,seek=94000,paused,resume,ready,100", "/aac")
    server.requests.clear()
    replay = queue("ready,seek=96000,ready,seek=20000,ready,seek=96000,ready,100", "/wav")
    seeks = [o for o in replay if "seek_submitted" in o]
    assert len(seeks) == 3 and seeks[-1]["ranges"] == 0, seeks
    print("Replayed 96s seek", seeks[-1]["seek_mixer_pull"], "ms without another request", flush=True)
    rng = random.Random(20261217)
    latencies = []
    for batch in range(10):
        aac = batch % 2 == 0
        targets = [rng.randrange(100, 175000 if aac else 590000) for _ in range(100)]
        ops = queue("ready,"+"".join(f"seek={n},ready," for n in targets)+"100", "/aac" if aac else "/long")
        seeks = [o for o in ops if "seek_submitted" in o]
        assert len(seeks) == len(targets), (len(seeks), ops[-2:])
        for op, target in zip(seeks, targets):
            assert abs(op["position"] - target) <= 30 and "seek_failed" not in op, (op, target)
            latencies.append(op["seek_mixer_pull"])
    print("1000 landed seeks, headless mixer ms median/p95", statistics.median(latencies), sorted(latencies)[949], flush=True)
    server.delay = .05
    ops = queue("ready,"+"".join(f"seek={rng.randrange(170000)}," for _ in range(100))+"seek=95000,ready,100", "/aac")
    assert abs([o for o in ops if "seek_submitted" in o][-1]["position"]-95000) <= 30
    for i in range(17):
        server.delay = .5 if i == 0 else .12
        ops = queue("12,next,"*30+"ready,100", *(f"/race{n}" for n in range(31)))
        workers = [o for o in ops if "worker" in o]
        assert "submitted" in workers[-1] and all("submitted" not in o for o in workers[:-1])
    print("510 rapid switches, scrub and cancellation passed", flush=True)
    server.delay = .05
    with ThreadPoolExecutor(max_workers=2) as pool:
        continuous = pool.submit(queue, "ready,68000,past=61000,100", "/aac")
        os.environ.update(SLINT_BACKEND="winit-software", SONDLE_CAPTURE_SIZE="1280")
        check("studio-snapshots", "stress-render")
        ops = continuous.result()
    assert len([o for o in ops if "submitted" in o]) == 1
    print("68s paced AAC with concurrent desktop rendering; peak sampled tree bytes", max(peaks))


if __name__ == "__main__":
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Faults) as httpd:
        threading.Thread(target=httpd.serve_forever, daemon=True).start()
        try:
            stress(Path(sys.argv[1]).resolve(strict=True), httpd)
        finally:
            httpd.shutdown()
