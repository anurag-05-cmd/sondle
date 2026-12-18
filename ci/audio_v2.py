"""Compare the release EXEs on one delayed range origin and report actual consumer time."""
from pathlib import Path
import argparse
import hashlib
import http.server
import json
import math
import random
import subprocess
import threading
import time
from bench_ranges import Handler
from startup import run
import v2_fixtures as fixtures
import windows_memory as wm

BASE = "2ad2f0ac7d03e10333982ae352bb6637676120c7b7ebad88d8b8e37b090ab92b"


def memory_probe(app, addr):
    rows = []
    with subprocess.Popen([app, "queue-probe", "ready,5000", addr],
                          stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL) as proc:
        start = time.monotonic()
        while proc.poll() is None:
            if time.monotonic() - start > 25:
                proc.kill()
                raise RuntimeError("memory playback timeout")
            sample, partial = wm.sample(proc.pid)
            if not partial and sample[0]:
                rows.append([*sample,wm.private_ws(proc.pid)])
            time.sleep(.05)
        assert proc.returncode == 0
    assert rows
    labels = ["total_ws","private_commit","tree_ws","tree_commit","private_ws"]
    result = {k:max((x for x in column if x),default=None) for k,column in zip(labels,zip(*rows))}
    result["commit_change_after_1s"] = rows[-1][1]-rows[20][1] if len(rows)>20 else None
    return result


def stats(values):
    v = sorted(values)
    return {"n":len(v), **{f"p{q}":v[math.ceil(len(v)*q/100)-1] for q in (50,95,99)}}


def compare(app, server, kind, data, seconds, count, candidate):
    url = f"http://127.0.0.1:{server.server_port}/audio"
    server.case = data, .012, 0
    r = run(app, ["fixture-fast",url],timeout=360,interval=.01)
    assert not r["code"] and len(r["completed"])==1, (kind,r["error"],r["operations"][-1:])
    full = r["completed"][0]
    assert abs(full["decoded_seconds"] - seconds)<.1, full
    result = {"full":full,"cpu_ms_per_audio_s":r["cpu_ms"]/seconds if r["cpu_ms"] is not None else None,
              "underruns":next((o["underruns"] for o in r["operations"] if "underruns" in o),None)}
    if result["cpu_ms_per_audio_s"] is not None:
        result["core_percent"]=result["cpu_ms_per_audio_s"]/10
    result["memory_bytes"]=memory_probe(app,url)
    rows = {name:[] for name in ["startup","cold","repeat","prepared"]}
    rng = random.Random(244)
    for _ in range(count):
        server.case = data, rng.uniform(.022,.038), 1024*1024
        t = rng.randrange(102000,171000)
        targets = [t,2100,t]
        r = run(app,["queue-probe","ready,20,"+"".join(f"seek={x},ready,20," for x in targets)+"30",url],
                timeout=35,interval=.01)
        ops=r["operations"]
        assert not r["code"] and not r["timeout"], (kind,ops[-2:])
        [start]=[o for o in ops if "submitted" in o]
        seeks=[o for o in ops if "seek_submitted" in o]
        assert len(seeks)==3, seeks
        for op,target in zip(seeks,targets):
            assert "seek_failed" not in op and abs(op["position"]-target)<35,op
            if candidate:
                assert op["pcm_epoch"]==op["prepared_epoch"],op
                assert abs(op["pcm_end_us"]/1000-target)<65,op
        if candidate:
            epochs=[o["pcm_epoch"] for o in seeks]
            assert epochs[0]<epochs[1]<epochs[2] and seeks[-1]["ranges"]==0,seeks
        rows["startup"].append(start)
        cold = seeks[0]
        if cold["ranges"] == 1 and "range_ready" in cold and "seek_mixer_pull" in cold:
            cold["transfer_ms"] = cold["range_ready"] - cold["range_start"]
            cold["after_transfer_ms"] = cold["seek_mixer_pull"] - cold["range_ready"]
        rows["cold"].append(cold)
        rows["repeat"].append(seeks[-1])
        r=run(app,["queue-probe","prepared",url],interval=.01)
        assert not r["code"] and not r["timeout"]
        [op]=[o for o in r["operations"] if o["origin"]=="prepared_dispatch"]
        assert op["ranges"]==0 and "first_mixer_pull" in op,op
        rows["prepared"].append(op)
    if candidate:
        for label, key, budget, requests in [
            ("startup", "submitted", 1000, 1),
            ("cold", "seek_submitted", 500, 3),
            ("repeat", "seek_submitted", 50, 0),
        ]:
            assert max(o["ranges"] for o in rows[label]) <= requests, (kind, label, "range limit")
            assert stats(o[key] for o in rows[label])["p95"] < budget, (kind, label, "latency")
        assert max(o["first_mixer_pull"] for o in rows["prepared"]) < 150
        if kind == "aac":
            assert all("sidx_jump" in o for o in rows["cold"])
    for label,group in rows.items():
        keys = ["ranges","verified_bytes","worker","decoder_start","decoder_ready","decoded","range_start",
                "range_headers","range_ready","transfer_ms","after_transfer_ms","seek_start","sidx_jump","landed_ms","seek_decoded",
                "seek_submitted","submitted","first_mixer_pull","seek_mixer_pull"]
        result[label]={k:stats([o[k] for o in group if k in o]) for k in keys if any(k in o for o in group)}
    return result


def main():
    p=argparse.ArgumentParser()
    p.add_argument("baseline",type=Path)
    p.add_argument("candidate",type=Path)
    p.add_argument("--experimental2", type=Path)
    p.add_argument("--layout", choices=["aac", "opus", "opus-tail"])
    p.add_argument("--count",type=int,default=100)
    p.add_argument("--packets",default="packets.bin")
    p.add_argument("--report",default="comparison.json")
    args=p.parse_args()
    apps=[args.baseline.resolve(),args.candidate.resolve()]
    if args.experimental2:
        apps.append(args.experimental2.resolve())
    digests=[hashlib.sha256(a.read_bytes()).hexdigest() for a in apps]
    assert digests[0]==BASE
    if args.experimental2:
        assert digests[2]=="4098beaf6f0f04d4451cfb93643bb4f98bfc5e065e88428664323b7a17853452"
    report={"sha256":digests,"method":"Synthetic loopback. Times are cumulative milliseconds from dispatch. "
            "Cold seeks use 22–38 ms jitter and 1 MiB/s. Memory peaks cover 5 s paced playback. "
            "CPU is sampled process time over accelerated audio including HTTP. No physical or live claim."}
    with http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            for kind,pair in [("aac",fixtures.aac()),("opus",fixtures.webm(args.packets)),
                              ("opus-tail",fixtures.webm(args.packets,True))]:
                if args.layout and args.layout != kind:
                    continue
                report[kind]={}
                for i,name in enumerate(["baseline","v2","experimental2"][:len(apps)]):
                    print(kind,name,flush=True)
                    report[kind][name]=compare(apps[i],server,kind,*pair,args.count,i==1)
                    Path(args.report).write_text(json.dumps(report,indent=2),encoding="utf8")
        finally:
            server.shutdown()


if __name__=="__main__":
    main()
