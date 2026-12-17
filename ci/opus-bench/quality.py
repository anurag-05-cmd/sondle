"""Report decoded PCM differences, not a subjective listening score."""
from array import array
import math
from pathlib import Path
import sys


def load(name):
    a = array("f")
    a.frombytes(Path(name).read_bytes())
    assert len(a) == 1500*1920 and all(map(math.isfinite, a))
    return a


a,b = map(load,sys.argv[1:3])
signal = sum(x*x for x in a)
noise = sum((x-y)**2 for x,y in zip(a,b))
assert signal>0
print("First 30 seconds",len(a)//2,"stereo frames")
print("native/Rust peaks",max(map(abs,a)),max(map(abs,b)))
print("rms_difference",math.sqrt(noise/len(a)), "relative_dB",
      10*math.log10(signal/noise) if noise else "identical")

