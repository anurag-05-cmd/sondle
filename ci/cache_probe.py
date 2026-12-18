"""Sample fresh Windows processes at identical cache occupancy checkpoints."""
import subprocess
import sys
from windows_memory import memory,private_ws

for mode in ("hybrid","sparse"):
    with subprocess.Popen([sys.argv[1],mode],text=True,stdin=subprocess.PIPE,stdout=subprocess.PIPE) as p:
        for line in p.stdout:
            ws,commit=memory(p.pid)
            print(mode,line.strip(),ws,commit,private_ws(p.pid))
            p.stdin.write("\n")
            p.stdin.flush()
        assert p.wait()==0
