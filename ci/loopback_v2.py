"""Opt-in Windows render-loopback probe. Keep other output quiet.
No microphone or stored capture. The input WAV contains only generated codes.
Use --probe for endpoint capability alone, --measure to play and detect.
"""
import argparse
import array
import ctypes as c
import json
import os
from pathlib import Path
import random
import math
import subprocess
import tempfile
import time
import wave
from contextlib import contextmanager
from endpoint_meter import call, interface, guid, ole, P


@contextmanager
def endpoint(quiet=False):
    ole.CoInitializeEx(None, 0)
    try:
        devices = P()
        ole.CoCreateInstance(guid("bcde0395-e52f-467c-8e3d-c4579291692e"), None, 1,
                             guid("a95664d2-9614-4f35-a746-de8db63617e6"), c.byref(devices))
        try:
            with interface(devices,4,c.c_int(0),c.c_int(0)) as device:
                if quiet:
                    peak=c.c_float()
                    meter_id=guid("c02216f6-8c67-4b5b-9d00-d008e73e0064")
                    with interface(device,3,c.pointer(meter_id),c.c_int(1),P()) as meter:
                        for _ in range(10):
                            time.sleep(.05)
                            call(meter,3,c.pointer(peak))
                            if peak.value>1e-4:
                                raise OSError("Other output is active")
                iid = guid("1cb9ad4c-dbfa-4c32-b178-c2f568a703b2")
                with interface(device,3,c.pointer(iid),c.c_int(1),P()) as client:
                    fmt=P()
                    call(client,8,c.pointer(fmt))
                    try:
                        import struct
                        tag,ch,hz,_,stride,bits,size=struct.unpack("<HHIIHHH",c.string_at(fmt,18))
                        if tag==65534 and size>=22:
                            tag=c.c_uint.from_address(fmt.value+24).value
                        if tag!=3 or bits!=32 or ch*4!=stride or not 8000<=hz<=192000:
                            raise OSError("Unsupported mix format, need float32")
                        call(client,3,c.c_int(0),c.c_uint(0x20000),c.c_longlong(1000000),c.c_longlong(0),fmt,P())
                    finally:
                        ole.CoTaskMemFree(fmt)
                    with interface(client,14,c.pointer(guid("c8adbd64-e71e-48a0-a4de-185c395cd317"))) as capture:
                        yield client,capture,ch,hz
        finally:
            call(devices,2)
    finally:
        ole.CoUninitialize()


def codes():
    rng=random.Random(471)
    return [[rng.choice((-1,1)) for _ in range(251)] for i in range(4)]


def code_wave(pattern):
    return [sign*math.sin(math.pi*j/12) for sign in pattern for j in range(24)]


def locate(samples, pattern):
    # Matched filtering in two passes. Sample the sinusoidal peaks first,
    # then verify the entire phase-coded waveform at single-frame precision.
    template=code_wave(pattern)
    def score(i,offsets):
        xy=xx=yy=0.
        for j in offsets:
            x,y=samples[i+j],template[j]
            xy+=x*y
            xx+=x*x
            yy+=y*y
        return xy/(xx*yy)**.5 if xx>1e-12 else 0.
    n=len(samples)-len(template)
    coarse=range(6,len(template),24)
    fine=range(len(template))
    for i in range(0,n,4):
        if score(i,coarse)>.45:
            corr,at=max((score(k,fine),k) for k in range(max(0,i-8),min(n,i+10)))
            # Decode independent chip polarities to reject high-amplitude
            # interference. Require at least 85% of 251 random bits.
            matches=sum(sum(samples[at+j]*template[j] for j in range(lo,lo+24))>0
                        for lo in range(0,len(template),24))
            if corr>0 and matches>=.85*len(pattern):
                return at
    raise AssertionError("marker missing or endpoint muted")


def capture_packets(stream,proc,hz,ch):
    samples=array.array("f")
    packets=[]
    count=c.c_uint()
    until=time.monotonic()+8
    while time.monotonic()<until and proc.poll() is None and len(samples)<hz*6:
        call(stream,5,c.pointer(count))
        if not count.value:
            time.sleep(.002)
            continue
        buf=P()
        flags=c.c_uint()
        device=c.c_ulonglong()
        qpc=c.c_ulonglong()
        call(stream,3,c.pointer(buf),c.pointer(count),c.pointer(flags),c.pointer(device),c.pointer(qpc))
        try:
            if flags.value&4:
                raise OSError("unreliable packet timestamp")
            packets.append((len(samples),qpc.value/10,device.value,flags.value))
            if flags.value&2:
                samples.extend([0.]*count.value)
            else:
                raw=c.cast(buf,c.POINTER(c.c_float))
                samples.extend(raw[i*ch] for i in range(count.value))
        finally:
            call(stream,4,count)
    return samples,packets


def measure(exe,client,stream,ch,hz,boundary=False,skip=False):
    with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryFile() as log:
        f=Path(tmp)/"codes.wav"
        signals=codes()
        src=array.array("h",[0])*(hz*4)
        hop=max(hz//6,6500)
        split=hz+239
        positions=([split-2*hop,split-hop,split,split+hop] if boundary else [0,hop,2*hz,2*hz+hop])
        for at,pattern in zip(positions,signals):
            src[at:at+len(pattern)*24]=array.array("h",[round(s*11000) for s in code_wave(pattern)])
        parts=[src[:split],src[split:split+hz]] if boundary else [src]
        if skip:
            parts=[src[:2*hz],src[2*hz:]]
        paths=[]
        for i,part in enumerate(parts):
            paths.append(f.with_name(str(i)+".wav"))
            with wave.open(str(paths[-1]),"wb") as w:
                w.setparams((1,2,hz,0,"NONE","NONE"))
                w.writeframes(part.tobytes())
        command="end" if boundary else "ready,500,seek=2000,ready,700"
        if skip:
            command="ready,1300,next,ready,700"
        call(client,10)
        try:
            with subprocess.Popen([exe,"queue-device-probe",command,*paths],
                    env=dict(os.environ,LOCALAPPDATA=tmp,SONDLE_PLAYBACK_TRACE="1"),
                    stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=log) as proc:
                try:
                    samples,packets=capture_packets(stream,proc,hz,ch)
                finally:
                    if proc.poll() is None:
                        proc.kill()
                assert proc.wait()==0, "device probe failed"
        finally:
            call(client,11)
        log.seek(0)
        events=[json.loads(l.split(b"=",1)[1]) for l in log if l.startswith(b"playback_trace=")]
        times={e["stage"]:e["us"] for e in events}
        values={e["stage"]:e["value"] for e in events}
        skew=0 if boundary else values["qpc_us"]-times["qpc_us"]
        def when(k):
            start,qpc,_,_=next(p for p in reversed(packets) if p[0]<=k)
            return qpc+(k-start)*1e6/hz-skew
        marks=[locate(samples,s) for s in signals]
        intervals=[marks[k+1]-marks[k]-hop for k in (0,2)]
        if boundary:
            gap=marks[2]-marks[1]-hop
            discontinuities=sum(bool(p[3]&1) for p in packets[1:])
            print(json.dumps(dict(rate=hz,boundary_error_frames=gap,sample_errors=intervals,
                       packet_discontinuities=discontinuities,queued=values.get("boundary_queued"),
                       epoch=values.get("boundary_epoch"))))
            assert abs(gap)<=1 and not discontinuities and all(abs(x)<=1 for x in intervals)
            return
        pulls=[e["value"] for e in events if e["stage"]=="first_pull_us"]
        if skip:
            assert "decoder_hit" in times and "prefix_hit" in times
        else:
            assert values["landed_ms"]==2000
        assert len(pulls)==2
        rows=[]
        for k,stages in enumerate([("dispatch","worker","bytes_available","decoded","submitted"),
                                  ("seek_command","seek_start","seek_bytes_available","seek_decoded","seek_submitted")]):
            if skip and k==1:
                stages=("command","worker","bytes_available","decoded","submitted")
            op_id=next(m["op"] for m in events if m["stage"]==stages[0])
            seq={e["stage"]:e["us"] for e in events if e["op"]==op_id}
            ts=[seq[s] for s in stages]+[pulls[k],when(marks[k*2])]
            rows.append([round((t-ts[0])/1000,3) for t in ts])
        discontinuities=sum(bool(p[3]&1) for p in packets[1:])
        print(json.dumps(dict(rate=hz,start_ms=rows[0],**{('skip_ms' if skip else 'seek_ms'):rows[1]},
              sample_errors=intervals,packet_discontinuities=discontinuities,
              endpoint_after_pull_ms=[round(r[6]-r[5],3) for r in rows])))
        assert all(abs(x)<=1 for x in intervals) and not discontinuities
        assert all(0<=x[5]<=x[6] for x in rows)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    group=parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--probe",action="store_true")
    group.add_argument("--measure",type=Path)
    mode=parser.add_mutually_exclusive_group()
    mode.add_argument("--boundary",action="store_true")
    mode.add_argument("--skip",action="store_true")
    args=parser.parse_args()
    try:
        with endpoint(quiet=bool(args.measure)) as params:
            if args.measure:
                measure(args.measure.resolve(strict=True),*params,boundary=args.boundary,skip=args.skip)
            else:
                print("Render loopback available",params[-1])
    except OSError as error:
        print("UNVERIFIED",error)
        raise SystemExit(2)
