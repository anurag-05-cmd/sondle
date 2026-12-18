"""Reproduce a rejected optional fill on shipped EXEs without contacting a CDN."""
import hashlib
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from reliability import Origin, dash


class DamagedFill(Origin):
    def do_GET(self):
        # After the immediate prefix and the first active transfer, only
        # autonomous fill can ask for this offset during the first 4 s.
        if self.headers.get("Range")==self.server.fault and not self.server.damaged:
            self.server.damaged=True
            self.send_response(206)
            self.send_header("Content-Length","0")
            self.send_header("Content-Range","bytes invalid")
            self.end_headers()
            return
        super().do_GET()


def replay(app,policy,obsolete=False):
    with tempfile.TemporaryDirectory() as tmp,http.server.ThreadingHTTPServer(("127.0.0.1",0),DamagedFill) as s:
        s.fault="bytes=65536-327679" if obsolete else "bytes=327680-393215"
        s.case=dash("absolute")[0],.015,0
        s.refuse=s.damaged=False
        s.policy=policy
        s.jitter=0
        s.ranges=[]
        threading.Thread(target=s.serve_forever,daemon=True).start()
        try:
            script="ready,3750,past=3000,seek=92000,ready,1500,past=93100,seek=12000,ready,1500,past=13100"
            if obsolete:
                script=script.replace("3750,past=3000","650")
            p=subprocess.run([app,"queue-probe",script,f"http://127.0.0.1:{s.server_port}/audio"],
                env=dict(os.environ,LOCALAPPDATA=tmp,SONDLE_PLAYBACK_TRACE="1"),
                capture_output=True,stdin=subprocess.DEVNULL,timeout=25)
        finally:
            s.shutdown()
        events=[json.loads(l.split(b"=",1)[1]) for l in p.stderr.splitlines() if l.startswith(b"playback_trace=")]
        def values(stage):
            return [e["value"] for e in events if e["stage"]==stage]
        pcm=values("consumed_ms")
        success=(not p.returncode and values("landed_ms")==[92000,12000]
                 and values("prepared_epoch")==values("pcm_epoch") and len(values("pcm_epoch"))==2
                 and any(t>=93000 for t in pcm) and pcm[-1]>=13000 and pcm[-1]<15000
                 and not values("queue_natural") and not values("queue_failure_skip"))
        return dict(policy=policy,obsolete=obsolete,damaged=s.damaged,optional_error=len(values("prediction_failed")),
                    terminal=len(values("transport_failure")),pcm_ms=pcm[-8:],seeks=values("landed_ms"),
                    success=success)


if __name__=="__main__":
    for arg in sys.argv[1:]:
        app=Path(arg).resolve()
        result=[replay(app,p) for p in ("private, max-age=90, must-revalidate","no-store")]
        result.append(replay(app,"private, max-age=90, must-revalidate",True))
        print(json.dumps(dict(sha256=hashlib.sha256(app.read_bytes()).hexdigest(),cases=result)),flush=True)
        if len(sys.argv)==2:
            assert all(x["success"] for x in result)
            assert result[0]["damaged"] and result[0]["optional_error"] and not result[1]["damaged"] and result[2]["damaged"]
