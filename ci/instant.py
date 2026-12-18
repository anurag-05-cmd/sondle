"""Release EXEs against an owned loopback origin. One process per cold trial."""
from pathlib import Path
import hashlib
import json
import sys
import tempfile
import os
import threading
import http.server
from audio_v2 import stats,BASE
from reliability import dash,Origin
from startup import run
from v2_fixtures import webm


class Measured(Origin):
    def do_GET(self):
        self.server.connections.add(self.client_address[1])
        self.server.paths.append(self.path)
        super().do_GET()


def trial(server,app,script,count=1):
    server.connections=set()
    server.paths=[]
    server.ranges=[]
    sources=[f"http://127.0.0.1:{server.server_port}/{i}" for i in range(count)]
    r=run(app,["queue-probe",script,*sources],interval=.02,timeout=24)
    assert not r["code"] and not r["timeout"],(script,r["code"],r["error"])
    return r["operations"]


def switching(server,app,current,n):
    rows=[]
    server.jitter=.001
    server.policy="private, max-age=90"
    for fragments in (108,1):
        server.case=dash("absolute",fragments)[0],.060,1024*1024
        group=[]
        for _ in range(n):
            ops=trial(server,app,"ready,1500,next,ready,100",2)
            [op]=[e for e in ops if "first_mixer_pull" in e and "cancel_start" in e]
            hits=int("prefix_hit" in op)
            ready=int("decoder_hit" in op)
            if current:
                assert hits and op["ranges"]==0 and (fragments!=1 or ready),op
            group.append(dict(ms=op["first_mixer_pull"],prefix_hit=hits,decoder_hit=ready,
                              foreground=op["ranges"],connections=len(server.connections),
                              total_requests=len(server.ranges)))
        rows.append({key:stats(x[key] for x in group) for key in group[0]})
    server.case=dash("absolute")[0],.060,1024*1024
    ops=trial(server,app,"ready,1500",2)
    wasted=sum(o["verified_bytes"] for o in ops if o["origin"]=="prefetch")
    if current:
        assert 0<wasted<=65536 and server.paths.count("/1")==1,wasted
    server.policy="no-store"
    ops=trial(server,app,"ready,1500,next,ready,100",2)
    assert all("prefix_hit" not in o and "decoder_hit" not in o for o in ops)
    if current:
        assert not any(o["origin"]=="prefetch" for o in ops)
    server.policy=""
    return dict(manual=rows[0],near_end=rows[1],abandoned_bytes=wasted,no_store_requests=len(server.ranges))


def profiles(server,app,data,targets,repeats):
    rows=[]
    for delay in (.02,.06,.15):
        for bandwidth in (256,1024,5120):
            server.case=data,delay,bandwidth*1024
            server.jitter=.001
            samples=[]
            for _ in range(repeats):
                ops=trial(server,app,"ready,40,"+"".join(f"seek={t},ready,50," for t in targets)+"25")
                start=next(o for o in ops if "first_mixer_pull" in o)
                seeks=[o for o in ops if "seek_submitted" in o]
                assert len(seeks)==len(targets)
                for o,t in zip(seeks,targets):
                    assert abs(o["position"]-t)<40 and "seek_failed" not in o
                samples.append(dict(start=start["first_mixer_pull"],first=seeks[0]["seek_mixer_pull"],
                            warm=seeks[1]["seek_mixer_pull"],repeat=seeks[-1]["seek_mixer_pull"],
                            first_requests=seeks[0]["ranges"],first_bytes=seeks[0]["verified_bytes"],
                            repeat_requests=seeks[-1]["ranges"],connections=len(server.connections),
                            requests=len(server.ranges)))
            rows.append(dict(delay_ms=int(delay*1000),kib_s=bandwidth,failures=0,
                             **{k:stats(x[k] for x in samples) for k in samples[0]}))
    return rows


def main():
    files=[Path(x).resolve() for x in sys.argv[1:4]]
    hashes=[hashlib.sha256(p.read_bytes()).hexdigest() for p in files]
    assert hashes[:2]==[BASE,"f0b59b275a21447830909a7d47cb0e86d31e96082e1cd52e8cc372ce74d4aefb"]
    report=dict(sha256=hashes)
    with tempfile.TemporaryDirectory() as tmp,http.server.ThreadingHTTPServer(("127.0.0.1",0),Measured) as server:
        os.environ["LOCALAPPDATA"]=tmp
        server.refuse=False
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            for key,app in zip(["stable","experimental4","candidate"],files):
                player=report[key]={}
                player["switch"]=switching(server,app,key=="candidate",6)
                print(key,player["switch"],flush=True)
                for name,data in (("aac",dash("relative")[0]),("opus",webm("packets.bin")[0])):
                    player[name]=profiles(server,app,data,[110000,52000,110000],2)
                    print(key,name,"profiles complete",flush=True)
        finally:
            server.shutdown()
    Path("instant.json").write_text(json.dumps(report,indent=2))


if __name__=="__main__":
    main()
