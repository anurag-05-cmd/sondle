"""Summarize isolated real endpoint trials. No captured media is saved."""
import argparse
from pathlib import Path
import subprocess
import sys
import hashlib
import json
import math


def stats(values):
    data=sorted(values)
    return dict(n=len(values),**{f"p{p}":data[math.ceil(p*len(data)/100)-1] for p in (50,95,99)})


def trials(app,name,n):
    runs=[]
    failures=[]
    unavailable=False
    for _ in range(n):
        args=[sys.executable,str(Path(__file__).with_name("loopback_v2.py")),"--measure",str(app)]
        if name!="seek":
            args.append("--"+name)
        result=subprocess.run(args,capture_output=True,text=True,timeout=30)
        if result.returncode==2:
            unavailable=True
            break
        if result.returncode:
            failures.append("invalid signal or timing")
            if result.stdout.startswith("{"):
                failures[-1]=json.loads(result.stdout)
        else:
            runs.append(json.loads(result.stdout))
    summary=dict(requested=n,successful=len(runs),failed=failures,unavailable=unavailable,
                 status="FAIL" if failures else "UNVERIFIED" if unavailable else "PASS")
    if runs:
        for key in ("start_ms","seek_ms","skip_ms","endpoint_after_pull_ms"):
            if key in runs[0]:
                summary[key]=[stats(sample) for sample in zip(*(r[key] for r in runs))]
        if name=="boundary":
            summary["boundary_frames"]=stats(r["boundary_error_frames"] for r in runs)
        summary["rows"]=runs
    return summary


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("app",type=Path)
    p.add_argument("file",type=Path)
    p.add_argument("--count",type=int,default=10,choices=range(1,101),metavar="1..100")
    a=p.parse_args()
    report=dict(sha256=hashlib.sha256(a.app.read_bytes()).hexdigest())
    for mode in ("seek","skip","boundary"):
        row=report[mode]=trials(a.app,mode,a.count)
        print(mode,row["status"],row["successful"],len(row["failed"]),flush=True)
        a.file.write_text(json.dumps(report,indent=2))
        if row["unavailable"]:
            break
    if any(report[key]["status"]!="PASS" for key in report if key!="sha256"):
        raise SystemExit(1)
