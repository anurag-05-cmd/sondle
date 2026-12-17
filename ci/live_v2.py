"""Authorized diagnostic only. Never print provider URLs, IDs or tickets."""
import json
import os
import re
import subprocess
import sys

video = os.environ.get("AUTHORIZED_ID","")
if not video:
    print("SKIPPED — no authorized recording configured")
    sys.exit(0)
if not re.fullmatch("[A-Za-z0-9_-]{11}", video):
    sys.exit("FAIL — malformed authorized ID")
try:
    proc = subprocess.run([sys.argv[1],"engine-headless","yt:"+video],
                          stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=900)
except subprocess.TimeoutExpired:
    sys.exit("FAIL — playback timed out")
events = [json.loads(s) for s in proc.stdout.splitlines() if s.startswith("{")]
if proc.returncode==0 and any(e.get("event")=="track_complete" and e.get("samples",0)>0 for e in events):
    print("PASS — complete software playback")
elif any(e.get("provider_error") for e in events):
    print("UNVERIFIED — provider did not supply playable media")
    sys.exit(2)
else:
    sys.exit("FAIL — incomplete playback")

