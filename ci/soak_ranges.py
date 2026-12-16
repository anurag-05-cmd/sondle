"""Paced two-hour range playback through the real headless playback worker."""
import argparse
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import threading

from bench_ranges import Handler
from fragmented_fixture import fragmented_aac
from startup import run


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("--fragments", type=int, default=3240)
    args = p.parse_args()
    tone = Path("tests/fixtures/tone.m4a").read_bytes()
    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server, args.output.open("x") as dest:
        server.case = (fragmented_aac(tone, args.fragments), 0, 0)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            result = run(args.binary.resolve(), ["engine-headless", f"http://127.0.0.1:{server.server_port}/tone"],
                         timeout=60+args.fragments*3, interval=min(10, args.fragments/100))
            print(json.dumps(result), file=dest)
            assert result["code"] == 0 and len(result["completed"]) == 1
            assert result["completed"][0]["samples"] == args.fragments*12288*8
        finally:
            server.shutdown()
            thread.join()
