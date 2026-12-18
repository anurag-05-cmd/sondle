"""Windows only. Compare real demuxers on identical unprotected delayed ranges."""
from pathlib import Path
import hashlib
import json
import os
from concurrent.futures import ThreadPoolExecutor
import http.server
import math
import random
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import zipfile

from bench_ranges import Handler
from startup import run, summarize

RELEASES = {
    "0.1.1": "b3397571cc42f492e8e2e5113a9b58a74f52b0964fbea66129c632ec8bc38ded",
    "0.2.2": "0fb03074df3cdac9f1920f972604a4bee6391bba6c96b1bfb76b829b0c84df3d",
    "0.2.3": "3457a40b9a15a70383d307bec3b16a78105577c65e213319b18cf2abde528910",
}


def fetch(path, url, digest):
    subprocess.run(["curl.exe","-q","-fsSL","--retry","3","--proto","=https","-o",str(path),url],check=True,timeout=120)
    assert hashlib.sha256(path.read_bytes()).hexdigest() == digest, path
    return path


def encoder(root):
    # Extract only the pinned encoder binary, never install Python package code.
    archive = fetch(root/"tools.zip",
        "https://files.pythonhosted.org/packages/2c/c6/fa760e12a2483469e2bf5058c5faff664acf66cadb4df2ad6205b016a73d/imageio_ffmpeg-0.6.0-py3-none-win_amd64.whl",
        "02fa47c83703c37df6bfe4896aab339013f62bf02c5ebf2dce6da56af04ffc0a")
    exe = root/"encode.exe"
    with zipfile.ZipFile(archive) as z:
        [binary] = [x for x in z.namelist() if x.endswith(".exe") and "/ffmpeg-" in x]
        exe.write_bytes(z.read(binary))
    return exe


def generate(root, exe, kind, duration=190):
    webm = kind.startswith("opus")
    output = root/("test.webm" if webm else "test.m4a")
    flags = (["-c:a","libopus","-cluster_time_limit","5000","-cues_to_front",str(int(kind=="opus"))]
             if webm else ["-c:a","aac","-movflags","+empty_moov+default_base_moof+global_sidx","-frag_duration","5000000"])
    subprocess.run([str(exe),"-nostdin","-loglevel","error","-y","-f","lavfi","-i",
        f"anoisesrc=color=pink:amplitude=0.08:seed=2424:sample_rate=48000:duration={duration}",
        "-ac","2","-b:a","128k",*flags,str(output)],check=True,timeout=90)
    return output.read_bytes()


class Server(Handler):
    def do_GET(self):
        self.server.requests.append(self.headers["Range"])
        if self.path=="/audio":
            self.send_range(*self.server.case)
        else:
            self.server.background+=1
            self.send_range(self.server.downloads[self.path],.065,512*1024)


def quant(values):
    if not values:
        return "-"
    return f"{statistics.median(values):.2f}/{sorted(values)[math.ceil(.95*len(values))-1]:.2f}"


def profile(app, version, kind, server, data, candidate):
    addr = f"http://127.0.0.1:{server.server_port}/audio"
    rows = {"start":[], "cold":[],"repeat":[]}
    failures = 0
    rng = random.Random(243)
    server.case = (data, .060, 1024*1024)
    for n in range(10 if candidate else 5):
        target = rng.randrange(106000,178000)
        targets = [target, 2000, target]
        script = "ready,40,"+"".join(f"seek={t},ready,40," for t in targets)+"80"
        server.requests=[]
        r=run(app,["queue-probe",script,addr],timeout=42,interval=.01)
        ops=r["operations"]
        starts=[o for o in ops if "submitted" in o]
        seeks=[o for o in ops if "seek_submitted" in o]
        if r["timeout"] or r["code"] or not starts or len(seeks)!=len(targets) or any(
                abs(o.get("position",-1)-t)>35 or "seek_failed" in o for o,t in zip(seeks,targets)):
            print("FAIL",version,kind,n,r["code"],r["error"],len(server.requests),ops[-2:])
            failures+=1
            if failures>=2: break
            continue
        for label,op in [("start",starts[0]),("cold",seeks[0]),("repeat",seeks[-1])]:
            rows[label].append(op)
        if not n:
            print("sample",version,kind,len(data),starts[0],seeks[0],server.requests[:5])
    for label,group in rows.items():
        key="submitted" if label=="start" else "seek_submitted"
        print("LAT",version,kind,label,"n",len(group),"failures",failures,"ms",quant([o[key] for o in group]),
              "requests",quant([o["ranges"] for o in group]),"bytes",quant([o["verified_bytes"] for o in group]))
    if candidate:
        assert not failures
        for label,key,budget,limit in [("start","submitted",1000,1),("cold","seek_submitted",500,3),("repeat","seek_submitted",50,0)]:
            assert max(o["ranges"] for o in rows[label])<=limit,rows[label]
            assert sorted(o[key] for o in rows[label])[math.ceil(.95*len(rows[label]))-1]<budget,rows[label]
        if kind=="aac":
            assert all("sidx_jump" in o for o in rows["cold"])
        warm=[]
        for _ in range(6):
            result=run(app,["queue-probe","prepared",addr])
            assert result["code"]==0
            [op]=[o for o in result["operations"] if o["origin"]=="prepared_dispatch"]
            assert op["ranges"]==0 and "first_mixer_pull" in op,op
            warm.append(op["first_mixer_pull"])
        print("PREPARED",kind,quant(warm),"ms to mixer, no requests")
        assert max(warm)<150
    return rows


def gestures(root,app,server,kind,duration_ms=190000):
    # Real Slint window with the production callbacks, local network fixture and software mixer.
    sys.path.insert(0,str(Path("prototypes/studio-slint").resolve()))
    from keyboard_support import C, W, user, until, window_for
    report=root/(kind+".json")
    def state():
        try: return json.loads(report.read_text(encoding="utf8"))
        except (OSError,ValueError):return {}
    def wait(predicate):
        try:
            return until(lambda: (s if (s:=state()) and predicate(s) else None),"gesture failed")
        except AssertionError:
            print("Last player state",state())
            raise
    env=dict(os.environ,SLINT_SCALE_FACTOR="1",SLINT_BACKEND="winit-software",SONDLE_PLAYBACK_TRACE="1",LOCALAPPDATA=str(root))
    with tempfile.TemporaryFile() as log,ThreadPoolExecutor(max_workers=1) as pool:
        proc=subprocess.Popen([app,"studio-keyboard-probe","loopback:"+str(server.server_port),report],
                             stdout=subprocess.DEVNULL,stderr=log,env=env)
        try:
            hwnd=until(lambda:window_for(proc.pid),"player not visible")
            user.SetWindowPos(hwnd,W.HWND(-1),15,15,0,0,0x41)
            user.SetForegroundWindow(hwnd)
            until(lambda:user.GetForegroundWindow()==hwnd,"missing focus")
            start=wait(lambda s:s["scrub"][2]>90)
            def move(x,y):
                p=W.POINT(round(x*start["scale"]),round(y*start["scale"]))
                assert user.ClientToScreen(hwnd,C.byref(p))
                assert user.SetCursorPos(p.x,p.y)
            server.background=0
            task=pool.submit(run,app,["studio-offline-probe",str(server.server_port)],timeout=70)
            until(lambda:server.background>=2,"download did not start")
            move(*start["play_point"])
            time.sleep(.08)
            user.mouse_event(2,0,0,0,0)
            time.sleep(.04)
            user.mouse_event(4,0,0,0,0)
            wait(lambda s:s["playing"] and s["position"]>0)
            x,y,span=start["scrub"]
            for i,target in enumerate([.81,.07,.81,.22,.66,.33,.66,.07]):
                move(x+span*.45,y)
                time.sleep(.045)
                user.mouse_event(2,0,0,0,0)
                try:
                    wait(lambda s:s["held_seek"])
                    for j in range(1,11):
                        move(x+span*(.45+(target-.45)*j/10),y)
                        time.sleep(.012)
                    # Wait until the window has received the last SetCursorPos.
                    # The timing interval starts at the subsequent button-up.
                    wait(lambda s:s["held_seek"] and abs(s["preview"]-target)<.004)
                    if i==3:
                        time.sleep(.35)
                        wait(lambda s:s["held_seek"] and s["commits"]==i)
                finally:user.mouse_event(4,0,0,0,0)
                wait(lambda s:s["commits"]==i+1 and not s["pending"] and abs(s["position"]-target*duration_ms)<1500)
            assert not task.done() and server.background>5, "missing transfer overlap"
        finally:
            if proc.poll() is None:proc.terminate()
            proc.wait(timeout=10)
            log.seek(0)
            ops=summarize(log.read().decode(errors="replace").splitlines())
            print("UI traces",kind,[(o["origin"],o.get("first_mixer_pull"),o.get("seek_mixer_pull"),o.get("position")) for o in ops][-14:])
        [click]=[o for o in ops if o["origin"]=="on_toggle_play" and "submitted" in o]
        drags=[o for o in ops if o["origin"]=="scrub_release"]
        assert len(drags)==8 and all("seek_mixer_pull" in o and "seek_failed" not in o for o in drags),drags
        down=[o["start"] for o in ops if o["origin"]=="scrub_down"]
        if down:
            assert len(down)==len(drags)
            print("SCRUB",kind,"down to pull ms / release to pull ms / requests",
                  [(round((o["start"]-at)/1000+o["seek_mixer_pull"],2),o["seek_mixer_pull"],o["ranges"])
                   for at,o in zip(down,drags)])
        print("GESTURE",kind,"click to mixer",click["first_mixer_pull"],"drag ms",quant([o["seek_mixer_pull"] for o in drags]),
              "requests",quant([o["ranges"] for o in drags]),"background",server.background)
        assert max(o["seek_mixer_pull"] for o in drags)<1000 and click["first_mixer_pull"]<1000
        result=task.result()
        assert result["code"]==0,result["error"]


def complete(app,kind,server,data):
    addr=f"http://127.0.0.1:{server.server_port}/audio"
    server.case=(data,.015,0)
    server.requests=[]
    r=run(app,["fixture-fast",addr],timeout=240)
    assert r["code"]==0 and len(r["completed"])==1,(r["error"],r["operations"][-1:])
    length=r["completed"][0]["decoded_seconds"]
    print("COMPLETE",kind,length,"seconds",len(server.requests),"requests",r["cpu_ms"],"cpu ms")
    assert abs(length-190)<.1
    server.case=(data,.11,1024*1024)
    r=run(app,["queue-probe","ready,seek=175000,25,seek=1500,22,seek=118000,ready,100",addr])
    landed=[o for o in r["operations"] if "seek_submitted" in o]
    assert r["code"]==0 and landed and abs(landed[-1]["position"]-118000)<35,landed
    print("RAPID",kind,landed[-1]["seek_mixer_pull"])


def main(root,server):
    historical=sys.argv[1]=="--historical"
    apps={}
    if historical:
        for version,sha in RELEASES.items():
            apps[version]=fetch(root/(version+".exe"),f"https://github.com/anurag-05-cmd/sondle/releases/download/v{version}/veloce.exe",sha)
    else:
        apps["candidate"]=Path(sys.argv[1]).resolve(strict=True)
    if not historical:
        from playback_stress import opus_webm
        from fragmented_fixture import fragmented_aac,child
        import struct
        tone=Path("tests/fixtures/tone.m4a").read_bytes()
        mdia=child(child(child(b"\0"*8+tone,b"moov"),b"trak"),b"mdia")
        rate=struct.unpack_from(">I",child(mdia,b"mdhd"),20)[0]
        samples=struct.unpack_from(">I",child(child(child(mdia,b"minf"),b"stbl"),b"stsz"),16)[0]
        server.downloads={"/aac":fragmented_aac(tone,math.ceil(190*rate/(samples*8*1024))),"/webm":opus_webm()}
    exe=encoder(root)
    for kind in ["aac","opus","opus-tail"]:
        data=generate(root,exe,kind)
        for version,app in apps.items():
            if kind!="aac" and version in ("0.1.1","0.2.2"):continue
            profile(app,version,kind,server,data,not historical)
            if not historical and kind!="opus-tail":
                gestures(root,app,server,kind)
                complete(app,kind,server,data)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1",0),Server) as httpd:
        threading.Thread(target=httpd.serve_forever,daemon=True).start()
        try:
            main(Path(tmp),httpd)
        finally:
            httpd.shutdown()
