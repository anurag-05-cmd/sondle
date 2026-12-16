"""Opt-in Windows queue stress. Generates original PCM and uses loopback only."""
import argparse
import http.server
import io
import json
import math
from pathlib import Path
import struct
import threading
import wave

from bench_ranges import Handler, fragmented_aac
from startup import run


def tone(index):
    rate = (22050, 32000, 44100, 48000)[index % 4]
    channels = 1 + (index//4) % 2
    frames = rate*(200 + index*4)//1000
    samples = bytearray()
    for frame in range(frames):
        for channel in range(channels):
            angle = math.tau*(170 + index*7 + channel*23)*frame/rate
            samples.extend(struct.pack("<h", int(2000*math.sin(angle))))
    out = io.BytesIO()
    with wave.open(out, "wb") as f:
        f.setparams((channels, 2, rate, 0, "NONE", "not compressed"))
        f.writeframes(samples)
    return out.getvalue(), frames*channels


class Tracks(Handler):
    def do_GET(self):
        self.send_range(self.server.tracks[self.path], self.server.delay, 0)


def stress(binary, dest):
    tones = [tone(i) for i in range(100)]
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Tracks) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        server.tracks = {f"/{n}": t[0] for n, t in enumerate(tones)}
        server.delay = .005
        thread.start()
        url = f"http://127.0.0.1:{server.server_port}"
        try:
            for start in range(0, 100, 25):
                entries = [url+f"/{i}" for i in range(start, start+25)]
                r = run(binary, ["engine-headless", *entries])
                print(json.dumps(dict(case="wav", **r)), file=dest, flush=True)
                assert r["code"] == 0
                assert [o["samples"] for o in r["completed"]] == [t[1] for t in tones[start:start+25]]
            server.delay = .120
            for _ in range(10):
                r = run(binary, ["queue-probe", "15,next,"*31+"ready,100",
                                 *[url+f"/{i}" for i in range(32)]], interval=.01)
                print(json.dumps(dict(case="rapid32", **r)), file=dest, flush=True)
                assert r["code"] == 0
                workers = [o for o in r["operations"] if "worker" in o]
                assert "submitted" in workers[-1] and all("submitted" not in o for o in workers[:-1])
            server.tracks["/aac"] = fragmented_aac(Path("tests/fixtures/tone.m4a").read_bytes(), 60)
            server.delay = .020
            for _ in range(10):
                r = run(binary, ["queue-probe", "ready,seek=400,ready,seek=94000,ready,seek=800,ready,100",
                                 url+"/aac"], interval=.01)
                print(json.dumps(dict(case="seek", **r)), file=dest, flush=True)
                assert r["code"] == 0
                seeks = [o for o in r["operations"] if "seek_submitted" in o]
                assert len(seeks) == 3
                assert all(abs(o["position"]-ms) <= 30 for o, ms in zip(seeks, (400, 94000, 800)))
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    with args.output.open("x") as dest:
        stress(args.binary.resolve(), dest)
