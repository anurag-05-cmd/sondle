"""Controlled remote AAC startup and cancellation measurements on Windows."""
import argparse
import http.server
import json
from pathlib import Path
import re
import threading
import time

from fragmented_fixture import fragmented_aac
from startup import run


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def handle(self):
        try:
            super().handle()
        except ConnectionResetError:
            # Rapid navigation can cancel a keep-alive socket between requests.
            pass

    def do_GET(self):
        self.send_range(*self.server.case)

    def send_range(self, data, latency, throttle):
        a, b = map(int, re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers["Range"]).groups())
        b = min(b, len(data)-1)
        time.sleep(latency)
        try:
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {a}-{b}/{len(data)}")
            self.send_header("ETag", '"fixture-1"')
            self.send_header("Content-Length", str(b-a+1))
            self.end_headers()
            while a <= b:
                end = min(a+8192 if throttle else b+1, b+1)
                if throttle:
                    time.sleep((end-a)/throttle)
                self.wfile.write(data[a:end])
                a = end
        except OSError:
            self.close_connection = True


def suite(binary, dest, count):
    tone = Path("tests/fixtures/tone.m4a").read_bytes()
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        url = f"http://127.0.0.1:{server.server_port}/"
        try:
            for i in range(count):
                fragments = 12+i
                server.case = (fragmented_aac(tone, fragments), .020, 0)
                result = run(binary, ["queue-probe", "ready,75", url+"tone"], interval=.01)
                print(json.dumps(dict(case="latency", fragments=fragments, **result)), file=dest, flush=True)
            for name, delay, rate, script in [
                ("slow", .050, 256*1024, "ready,100"),
                ("rapid", .100, 0, "30,next,30,next,ready,100"),
                ("automatic", .025, 0, "end"),
                ("local", 0, 0, "ready,100"),
            ]:
                for _ in range(10):
                    server.case = (fragmented_aac(tone, 8) if name != "automatic" else tone, delay, rate)
                    sources = [url+str(i) for i in range({"rapid": 3, "automatic": 2}.get(name, 1))]
                    if name == "local":
                        sources = ["tests/fixtures/tone.m4a"]
                    result = run(binary, ["queue-probe", script, *sources], interval=.01)
                    print(json.dumps(dict(case=name, **result)), file=dest, flush=True)
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--count", type=int, default=100)
    args = p.parse_args()
    with args.output.open("x") as dest:
        suite(args.binary.resolve(), dest, args.count)
