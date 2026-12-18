"""Synthetic single-track DASH variants built solely from the repository AAC tone."""
from pathlib import Path
import http.server
import threading
import struct
import sys
import tempfile
import os
import json
import subprocess
import time
import hashlib
from audio_v2 import BASE, stats

from fragmented_fixture import box, full, u32, children, child, fragmented_aac
from bench_ranges import Handler
from startup import run


def dash(layout, count=108):
    tone = Path("tests/fixtures/tone.m4a").read_bytes()
    ftyp, movie, *parts = children(bytes(8) + fragmented_aac(tone, count))
    trak = child(movie, b"trak")
    rate = struct.unpack_from(">I", child(child(trak,b"mdia"),b"mdhd"),20)[0]
    track = struct.unpack_from(">I", child(trak,b"tkhd"),20)[0]
    ticks = struct.unpack_from(">I",child(child(parts[0],b"traf"),b"trun"),12)[0]*1024
    if layout in ("edit","padded"):
        duration=round(count*ticks*1000/rate) if layout=="edit" else 1000*int(count*ticks/rate)
        edit=box(b"edts",full(b"elst",0,u32(1,duration,1024,65536)))
        movie=box(b"moov",movie[8:].replace(trak,box(b"trak",trak[8:]+edit)))
    scale = 1000 if layout == "rounded" else rate
    start = 2048 if layout == "origin" else 0
    def stamp(i):
        return round((i*ticks+start)*scale/rate)
    def index(refs):
        return full(b"sidx", 1<<24, u32(track,scale)+struct.pack(">QQ",stamp(0),0)+u32(count)+refs)
    pos = len(ftyp+movie+index(bytes(12*count)))
    ref = bytearray()
    data = bytearray()
    for i,(moof,mdat) in enumerate(zip(parts[::2],parts[1::2])):
        mfhd = child(moof,b"mfhd")
        lead = box(b"styp",b"msdh"+u32(0)+b"msdh") if layout == "prefixed" else b""
        if layout == "large":
            lead = u32(1)+b"free"+struct.pack(">Q",16)
        trun = child(child(moof,b"traf"),b"trun")
        time = full(b"tfdt",1<<24,struct.pack(">Q",i*ticks+start))
        if layout == "implicit":
            time = b""
        if layout=="bad-time" and i==40:
            time=full(b"tfdt",1<<24,struct.pack(">Q",i*ticks+2*rate))
        absolute = layout == "absolute"
        anchor = full(b"tfhd",1,u32(track)+struct.pack(">Q",pos)) if absolute else full(b"tfhd",0x20000,u32(track))
        padding = box(b"free",bytes(8500)) if layout=="long-header" else b""
        def build(offset):
            return box(b"moof",mfhd+padding+box(b"traf",anchor+time+trun[:16]+u32(offset)+trun[20:]))
        segment = lead+build(len(build(0))+8)+mdat
        ref.extend(u32(len(segment),stamp(i+1)-stamp(i),0x90000000))
        data.extend(segment)
        pos += len(segment)
    return ftyp+movie+index(ref)+data,count*ticks/rate


class Origin(Handler):
    def do_GET(self):
        self.server.ranges.append(self.headers["Range"])
        start=int(self.headers["Range"].split("=")[1].split("-")[0])
        if self.server.refuse and start>=1048576:
            self.send_error(403)
            return
        data,delay,bandwidth=self.server.case
        self.send_range(data,delay + (start%11)*self.server.jitter,bandwidth)

    def end_headers(self):
        if self.server.policy:
            self.send_header("Cache-Control", self.server.policy)
        super().end_headers()


def serve(app, check):
    with tempfile.TemporaryDirectory() as root,http.server.ThreadingHTTPServer(("127.0.0.1",0),Origin) as server:
        os.environ["LOCALAPPDATA"]=root
        server.ranges=[]
        server.policy=""
        server.refuse=False
        server.jitter=0
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            return check(app,server,f"http://127.0.0.1:{server.server_port}/audio")
        finally:
            server.shutdown()


def operations(app, server, addr, targets, delay=.025):
    server.ranges=[]
    data=server.case[0]
    server.case=(data,delay,1024*1024)
    script="ready,"+"".join(f"seek={target},ready,25," for target in targets)+"50"
    result=run(app,["queue-probe",script,addr],interval=.01,timeout=40)
    seeks=[o for o in result["operations"] if "seek_start" in o]
    assert result["code"]==0 and len(seeks)==len(targets),(result["error"],seeks[-2:])
    return seeks


def proof(app, server, addr):
    server.jitter=.001
    summary={}
    for layout in ("relative","absolute","prefixed","large","long-header","implicit","origin","rounded","edit"):
        data,seconds=dash(layout)
        server.case=(data,0,0)
        targets=[round(seconds*p) for p in [500,100,900,500]]
        seeks=operations(app,server,addr,targets)
        for target,o in zip(targets,seeks):
            assert "sidx_jump" in o and "seek_failed" not in o,o
            assert o["ranges"]<=2 and o["verified_bytes"]<=131072,o
            assert abs(o["pcm_end_us"]/1000-target)<40 and o["pcm_epoch"]==o["prepared_epoch"],o
        assert seeks[-1]["ranges"]==0 and seeks[-1]["seek_mixer_pull"]<50,seeks[-1]
        summary[layout]=[[o["ranges"],o["verified_bytes"],o["seek_mixer_pull"]] for o in seeks]
        print(layout,summary[layout],flush=True)
    data,seconds=dash("absolute")
    for policy in ("no-store","no-cache","private, max-age=0, must-revalidate"):
        server.case=(data,0,0)
        server.policy=policy
        seeks=operations(app,server,addr,[91000,210000,91000])
        assert all(1<=o["ranges"]<=2 and "sidx_jump" in o for o in seeks),seeks
        assert all("seek_failed" not in o for o in seeks)
    server.policy=""
    server.case=(*dash("bad-time")[:1],0,0)
    # A corrupt target must roll back without dropping the rest of the index.
    target=round(seconds*40500/108)
    seeks=operations(app,server,addr,[target,155000])
    bad,good=seeks
    assert "sidx_timeline_mismatch" in bad and "rollback_ms" in bad and "seek_submitted" not in bad,bad
    assert "sidx_jump" in good and abs(good["position"]-155000)<30,good
    reports=Path(os.environ["LOCALAPPDATA"])/"SondleAudioV2"/"diagnostics"
    assert list(reports.glob("audio-*.json"))
    # Program names, paths and a secret-looking query must never reach the report.
    server.policy="no-store"
    server.case=(data,.015,0)
    server.refuse=True
    for flag,redirect in [(False,False),(False,True),(True,True)]:
        server.ranges=[]
        env=dict(os.environ)
        env.pop("SONDLE_PLAYBACK_TRACE",None)
        if flag:
            env["SONDLE_PLAYBACK_TRACE"]="1"
        script = ("ready,300,pause,paused,seek=209000,paused,200,resume,ready,1600,past=1400"
                  if flag else "ready,seek=209000,ready,1600,past=1100")
        r=subprocess.run([app,"queue-probe",script,addr+"?token=private-canary",addr+"/never"],
                         stdout=subprocess.PIPE,stderr=subprocess.PIPE if redirect else subprocess.DEVNULL,
                         env=env,timeout=20)
        assert r.returncode==0 and b"queue_probe=complete" in r.stdout,(r.returncode,r.stdout[-200:])
        if flag:
            events=[json.loads(line.split(b"=",1)[1]) for line in r.stderr.splitlines()
                    if line.startswith(b"playback_trace=")]
            kept=next(e for e in events if e["stage"]=="preserved_epoch")
            resumed=next(e for e in events if e["stage"]=="resume")
            assert resumed["us"]>kept["us"]
            assert any(e["stage"]=="epoch" and e["value"]==kept["value"] and e["us"]>resumed["us"] for e in events)
            assert not any(e["stage"] in ("landed_ms","rollback_ms","prepared_epoch","queue_failure_skip") for e in events)
        assert sum(int(span[6:].split("-")[0])>=1048576 for span in server.ranges)==1,server.ranges
    server.refuse=False
    # Close the pipe before launch, independent of which thread runs first.
    # Legacy progress messages and optional traces share this destination.
    for trace in ("0","1"):
        reader,writer=os.pipe()
        os.close(reader)
        try:
            r=subprocess.run([app,"queue-probe","ready,seek=91000,ready,100",addr],
                             env=dict(os.environ,SONDLE_PLAYBACK_TRACE=trace),
                             stdout=subprocess.PIPE,stderr=writer,timeout=12)
        finally:
            os.close(writer)
        assert r.returncode==0 and b"queue_probe=complete" in r.stdout,r.returncode
    records=list(reports.glob("audio-*.json"))
    assert len(records)==4,records
    for item in records:
        raw=item.read_bytes()
        assert len(raw)<=192*1024 and all(x not in raw.lower() for x in
            (b"private-canary",b"127.0.0.1",b"http://",b"https://",b"authorization",b"cookie"))
        record=json.loads(raw)
        assert 0<len(record["events"])<=1536
        assert all(isinstance(e[3],int) for e in record["events"])
        assert record["trigger"] in ("playback_failed","seek_failed","duration_mismatch")
        assert any(e[2] in ("sidx_timeline_mismatch","transfer_denied","range_headers") for e in record["events"])
    (reports/"disabled").touch()
    server.refuse=True
    r=run(app,["queue-probe","ready,seek=209000,ready,800,past=500,failed",addr,addr+"/never"],timeout=65)
    assert r["code"]==0 and len(list(reports.glob("audio-*.json")))==4
    server.refuse=False
    (reports/"disabled").unlink()
    server.policy=""
    print("Rollback, queue, refusal, privacy, opt-out and trace matrix passed",flush=True)
    return summary


def faults(app,server,addr):
    import re
    data,seconds=dash("absolute")
    server.policy="private, max-age=300, must-revalidate"
    server.case=(data,0,0)
    hits=operations(app,server,addr,[91000,210000,91000])
    assert hits[-1]["ranges"]==0 and hits[-1]["position"]==91000,hits[-1]
    server.policy="max-age=1"
    r=run(app,["queue-probe","ready,seek=91000,ready,seek=210000,ready,1150,seek=91000,ready,50",addr])
    ops=[o for o in r["operations"] if "seek_submitted" in o]
    assert not r["code"] and len(ops)==3 and ops[-1]["ranges"]>0 and ops[-1]["position"]==91000,ops
    server.policy="no-store"
    cases={}
    for t in [45,59,60,61,65,90,120]:
        # Corrupt a complete fragment header at or after the requested time.
        i=round(t*108/seconds) + int(t==61)
        at=list(re.finditer(b"moof",data))[i].start()-4
        server.case=(data[:at]+u32(4)+data[at+4:],.005,0)
        target=round(i*seconds*1000/108)-650
        r=run(app,["queue-probe",f"ready,seek={target},ready,failed",addr,addr+"/never"],timeout=12)
        assert r["code"]==0 and not r["completed"],(t,r["code"],r["error"])
        reports=Path(os.environ["LOCALAPPDATA"])/"SondleAudioV2"/"diagnostics"
        latest=max(reports.glob("audio-*.json"))
        events=json.loads(latest.read_bytes())["events"]
        reasons={e[2]:e[3] for e in events}
        assert "decoder_failure" in reasons and "queue_natural" not in reasons,reasons
        assert abs(reasons["last_consumed_ms"]-target-650)<40,reasons
        cases[t]=reasons["last_consumed_ms"]
    server.policy=""
    server.case=(data,.100,0)
    cancellations=[]
    for _ in range(5):
        r=run(app,["queue-probe","20,next,"*24+"ready,100",*[addr+str(i) for i in range(25)]])
        assert not r["code"],r["error"]
        cancellations.extend(o["cancel_done"]-o["cancel_start"] for o in r["operations"]
                             if "cancel_start" in o and "cancel_done" in o)
    assert len(cancellations)>=100,len(cancellations)
    result=dict(failures_preserved_ms=cases,cancel_ms=stats(cancellations),fresh_repeat=hits[-1]["ranges"],expired_repeat=ops[-1]["ranges"])
    print("Freshness, shutdown and malformed fragment checks",result,flush=True)
    return result


def paced(app, server, addr):
    data,seconds=dash("absolute")
    server.case=(data,.075,512*1024)
    server.jitter=.002
    server.policy="no-store"
    server.ranges=[]
    start=time.monotonic()
    r=run(app,["engine-headless",addr],interval=.1,timeout=330)
    elapsed=time.monotonic()-start
    assert not r["code"] and len(r["completed"])==1,(r["code"],r["error"])
    done=r["completed"][0]
    assert abs(done["decoded_seconds"]-seconds)<.1 and abs(elapsed-seconds)<6,done
    m=done["transport"]
    assert m["received_bytes"]==len(data)>2*1024**2 and m["requests"]==len(server.ranges),m
    assert any("ahead_transient_only" in o for o in r["operations"])
    assert not any("sink_starved" in o for o in r["operations"])
    # A synchronous software consumer cannot starve independently. Require
    # every follow-on response to be ready before the decoder asks for it.
    ready=sum(o.get("ahead_ready_count",0) for o in r["operations"])
    assert ready==m["requests"]-1 and all("ahead_wait" not in o for o in r["operations"]),ready
    print("Complete paced no-store playback",done,flush=True)
    return dict(ahead_ready=ready,audio_s=seconds,wall_s=elapsed,transport=m,peak_ws=r["peak_ws"],
                peak_private=r["peak_private"],tree_ws=max(s[4] for s in r["samples"]),
                tree_commit=max(s[5] for s in r["samples"]))


def history(app, server, addr):
    server.jitter=.001
    server.policy=""
    server.case=(dash("absolute")[0],0,0)
    rows=[]
    for target in (91000,120000,209000):
        [op]=operations(app,server,addr,[target],.020)
        rows.append({k:op[k] for k in ("position","sidx_jump","sidx_rejected","ranges","verified_bytes","seek_mixer_pull","seek_failed","rollback_ms") if k in op})
    print("Historical workload",rows,flush=True)
    return rows


if __name__ == "__main__":
    exe=Path(sys.argv[1]).resolve()
    if len(sys.argv)==2:
        serve(exe,proof)
        serve(exe,faults)
    else:
        stable,previous=[Path(f).resolve() for f in sys.argv[2:4]]
        digests=[hashlib.sha256(f.read_bytes()).hexdigest() for f in [stable,previous,exe]]
        assert digests[:2]==[BASE,"f0b59b275a21447830909a7d47cb0e86d31e96082e1cd52e8cc372ce74d4aefb"]
        summary={"sha256":digests,"layouts":serve(exe,proof)}
        for label,file in zip(["stable","experimental4","candidate"],[stable,previous,exe]):
            summary[label]=serve(file,history)
        for target,op in zip((91000,120000,209000),summary["candidate"]):
            assert "sidx_jump" in op and op["ranges"]<=2 and op["verified_bytes"]<=131072 and abs(op["position"]-target)<35,op
        summary["faults"]=serve(exe,faults)
        summary["paced"]=serve(exe,paced)
        Path("reliability.json").write_text(json.dumps(summary,indent=2),encoding="utf8")
