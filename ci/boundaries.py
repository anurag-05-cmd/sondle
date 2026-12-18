"""Compare the software consumer's frame count and fingerprint across splits."""
import json
import os
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile
import wave
from reliability import dash
from v2_fixtures import webm


def write(path,rate,samples):
    with wave.open(str(path),"wb") as w:
        w.setparams((1,2,rate,0,"NONE","NONE"))
        w.writeframes(samples)
    return path


def consume(app,files,script="end"):
    p=subprocess.run([app,"queue-probe",script,*files],timeout=16,
        env=dict(os.environ,LOCALAPPDATA=str(files[0].parent),SONDLE_PLAYBACK_TRACE="1",SONDLE_PCM_PROOF="1"),
        stdin=subprocess.DEVNULL,capture_output=True,check=True)
    events=[json.loads(s.split(b"=",1)[1]) for s in p.stderr.splitlines() if s.startswith(b"playback_trace=")]
    proof=re.search(rb"consumer_proof=(\d+),(\d+)",p.stderr)
    stages=[e["stage"] for e in events]
    assert proof and "queue_failure_skip" not in stages and "sink_starved" not in stages,stages[-12:]
    return (int(proof[1]),int(proof[2])),stages


def run(app,packets):
    with tempfile.TemporaryDirectory() as d:
        root=Path(d)
        padded=root/"trim.webm"
        padded.write_bytes(webm(packets,padded=True)[0])
        aac=root/"trim.m4a"
        aac.write_bytes(dash("padded",1)[0])
        proc=subprocess.run([app,"fixture-fast",padded,aac],stdin=subprocess.DEVNULL,capture_output=True,
                            env=dict(os.environ,LOCALAPPDATA=d),timeout=20,check=True)
        counts=[json.loads(line)["samples"] for line in proc.stdout.splitlines() if b'"track_complete"' in line]
        assert counts==[(180*48000-312-240)*2,2*44100],counts
        print("Verified trimmed WebM and DASH samples",counts)
        frames=96017
        src=random.Random(431).randbytes(2*frames)
        whole=write(root/"whole.wav",48000,src)
        ref,_=consume(app,[whole])
        assert ref[0]==frames
        parts=[write(root/f"{a}.wav",48000,src[2*a:2*b])
               for a,b in [(0,33019),(33019,66537),(66537,frames)]]
        for script in ("end","ready,330,pause,80,resume,end"):
            proof,stages=consume(app,parts,script)
            assert stages.count("boundary_consumed")==stages.count("boundary_epoch")==2,stages[-20:]
            assert stages.count("queue_natural")==3 and proof==ref,(proof,ref)
        changed=write(root/"other.wav",44100,src[:88200])
        proof,stages=consume(app,[parts[0],changed])
        assert "boundary_consumed" in stages and abs(proof[0]-81019)<=1,proof
        print("Verified two natural boundaries, pause and rate change",ref)


if __name__=="__main__":
    run(Path(sys.argv[1]).resolve(),sys.argv[2])
