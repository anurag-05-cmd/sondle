"""Windows only. Time the first peak above -80 dBFS of this player's render session.

Reads a scalar, never opens a recording device or stores audio. The clock starts
before process creation. This includes launch and meter polling overhead.
"""
import argparse
import ctypes as c
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid

from startup import summarize

P = c.c_void_p
ole = c.OleDLL("ole32")


def guid(value):
    return (c.c_byte*16).from_buffer_copy(uuid.UUID(value).bytes_le)


def call(obj, slot, *args):
    table = c.cast(obj, c.POINTER(c.POINTER(P))).contents
    fn = c.WINFUNCTYPE(c.c_long, P, *[type(arg) for arg in args])(table[slot])
    result = fn(obj, *args)
    if result < 0:
        raise OSError(f"Core Audio method {slot} failed with HRESULT {result & 0xffffffff:#x}")


@contextmanager
def interface(obj, slot, *args):
    result = P()
    call(obj, slot, *args, c.pointer(result))
    try:
        yield result
    finally:
        call(result, 2)


@contextmanager
def manager():
    ole.CoInitializeEx(None, 0)
    try:
        devices = P()
        ole.CoCreateInstance(guid("bcde0395-e52f-467c-8e3d-c4579291692e"), None, 1,
                             guid("a95664d2-9614-4f35-a746-de8db63617e6"), c.byref(devices))
        try:
            with interface(devices, 4, c.c_int(0), c.c_int(0)) as speaker:
                iid = guid("77aa99a0-1bd6-484f-8bc7-2c654c9a9b6f")
                with interface(speaker, 3, c.pointer(iid), c.c_int(1), P()) as sessions:
                    yield sessions
        finally:
            call(devices, 2)
    finally:
        ole.CoUninitialize()


def find_meter(sessions, pid, stack):
    with interface(sessions, 5) as items:
        size = c.c_int()
        call(items, 3, c.pointer(size))
        for i in range(size.value):
            with interface(items, 4, c.c_int(i)) as item:
                with interface(item, 0, c.pointer(guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"))) as ctrl:
                    owner = c.c_uint()
                    call(ctrl, 14, c.pointer(owner))
                    if owner.value == pid:
                        iid = guid("c02216f6-8c67-4b5b-9d00-d008e73e0064")
                        return stack.enter_context(interface(ctrl, 0, c.pointer(iid)))
    return None


def measure(binary, source):
    with manager() as sessions, ExitStack() as stack, tempfile.TemporaryFile() as log:
        start = time.perf_counter()
        proc = subprocess.Popen([binary, "queue-device-probe", "ready,1000", source],
                                env=dict(os.environ, SONDLE_PLAYBACK_TRACE="1"),
                                stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        meter = found = signal = None
        peak = c.c_float()
        maximum = 0.0
        try:
            while proc.poll() is None and time.perf_counter()-start < 65:
                if meter is None:
                    meter = find_meter(sessions, proc.pid, stack)
                    if meter:
                        found = round(1000*(time.perf_counter()-start), 3)
                if meter:
                    call(meter, 3, c.pointer(peak))
                    maximum = max(maximum, peak.value)
                    # This device reports about 1e-9 even for digital silence.
                    if peak.value > 1e-4 and signal is None:
                        signal = round(1000*(time.perf_counter()-start), 3)
                time.sleep(.005)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
        log.seek(0)
        return dict(code=proc.returncode, meter_ms=found, signal_ms=signal, peak=maximum,
                    operations=summarize(log.read().decode(errors="replace").splitlines()))


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("binary", type=Path)
    p.add_argument("output", type=Path)
    p.add_argument("source")
    p.add_argument("--count", type=int, default=1)
    p.add_argument("--silence", action="store_true", help="expect no signal on a silent control file")
    args = p.parse_args()
    with args.output.open("x") as dest:
        for i in range(args.count):
            result = measure(args.binary.resolve(), args.source)
            print(json.dumps(result), file=dest, flush=True)
            print(i, result["code"], result["meter_ms"], result["signal_ms"], flush=True)
            if result["code"] or result["meter_ms"] is None or (result["signal_ms"] is None) != args.silence:
                raise SystemExit("Unexpected playback or session signal. Inspect the result before continuing.")
