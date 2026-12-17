"""Native pointer tests with a concurrent download against the same tested EXE."""
import http.server
from pathlib import Path
import sys
import tempfile
import threading
from media_latency import Server, gestures
from playback_stress import opus_webm
from v2_fixtures import aac, webm

with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1",0),Server) as server:
    server.requests = []
    server.downloads = {"/aac":aac()[0],"/webm":opus_webm()}
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        # Fragmented AAC has no declared duration. The UI uses its 190 s catalogue hint.
        for name,(data,seconds) in [("aac",(aac()[0],190)),("opus",webm("packets.bin"))]:
            server.case = data,.060,1024*1024
            gestures(Path(tmp),Path(sys.argv[1]).resolve(),server,name,duration_ms=int(seconds*1000))
    finally:
        server.shutdown()
