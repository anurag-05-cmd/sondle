"""Use the native Rust ticket parser and reader against a generated DASH fixture."""
from email.utils import formatdate
import http.server
import os
from pathlib import Path
import subprocess
import tempfile
import threading
from reliability import dash


class Signed(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        data = self.server.data
        start, end = map(int, self.headers["Range"][6:].split("-"))
        end = min(end, len(data)-1)
        stamp = formatdate(1762416099, usegmt=True)
        if self.server.ranges:
            assert self.headers["If-Range"] == stamp
        else:
            assert (start,end) == (0,16383)
        self.server.ranges.append((start,end))
        self.send_response(206)
        self.send_header("Content-Range",f"bytes {start}-{end}/{len(data)}")
        self.send_header("Content-Length",str(end-start+1))
        self.send_header("Last-Modified", stamp)
        self.send_header("Cache-Control","private, max-age=3600, must-revalidate")
        self.end_headers()
        try:
            self.wfile.write(data[start:end+1])
        except ConnectionError:
            pass


with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1",0), Signed) as server:
    server.data = dash("absolute", 180)[0]
    server.ranges = []
    file = Path(tmp)/"signed.m4a"
    file.write_bytes(server.data)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        subprocess.run(["cargo","test","--locked","--features","catalog","--lib","signed_dash_replay",
                        "--","--ignored"],check=True,timeout=180,
                       env=dict(os.environ,SONDLE_TEST_PORT=str(server.server_port),SONDLE_TEST_FILE=str(file)))
    finally:
        server.shutdown()
    assert server.ranges[1] == (16384,278527)
    assert len(server.ranges) == 5, server.ranges
    print("PASS signed DASH prefix, forward buffering, three indexed jumps and cached return", server.ranges)
