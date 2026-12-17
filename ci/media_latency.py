"""Windows only. Compare real demuxers on identical unprotected delayed ranges."""
from pathlib import Path
import hashlib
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
from startup import run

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
        self.send_range(*self.server.case)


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
    return rows


def main(root,server):
    historical=sys.argv[1]=="--historical"
    apps={}
    if historical:
        for version,sha in RELEASES.items():
            apps[version]=fetch(root/(version+".exe"),f"https://github.com/anurag-05-cmd/sondle/releases/download/v{version}/veloce.exe",sha)
    else:
        apps["candidate"]=Path(sys.argv[1]).resolve(strict=True)
    exe=encoder(root)
    for kind in ["aac","opus","opus-tail"]:
        data=generate(root,exe,kind)
        for version,app in apps.items():
            if kind!="aac" and version in ("0.1.1","0.2.2"):continue
            profile(app,version,kind,server,data,not historical)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1",0),Server) as httpd:
        threading.Thread(target=httpd.serve_forever,daemon=True).start()
        try:
            main(Path(tmp),httpd)
        finally:
            httpd.shutdown()
