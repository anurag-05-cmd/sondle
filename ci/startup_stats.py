"""Summarize successful stage timings separately from missing submissions."""
from collections import defaultdict
import json
import math
from pathlib import Path
from statistics import median
import sys


def stats(values):
    if not values:
        return "-"
    values = sorted(values)
    return "/".join(f"{v:.2f}" for v in (median(values), *[values[math.ceil(len(values)*p)-1]
                                                          for p in (.9, .95, 1)]))


def summary(path):
    groups = defaultdict(list)
    for line in path.read_text().splitlines():
        r = json.loads(line)
        groups[r.get("case", path.stem)].append(r)
    for case, rows in groups.items():
        print(case, len(rows), "failed", sum(r["code"] != 0 for r in rows),
              "timeout", sum(r.get("timeout", False) for r in rows))
        for field in ("peak_ws", "peak_private", "cpu_ms"):
            print(field, stats([r[field]/(1 if field == "cpu_ms" else 1048576)
                                for r in rows if r.get(field) is not None]), end=" ")
        print()
        if any("signal_ms" in r for r in rows):
            signals = [r["signal_ms"] for r in rows if r.get("signal_ms") is not None]
            print("above -80 dBFS", len(signals), stats(signals))
        by_index = defaultdict(list)
        gaps = []
        for r in rows:
            previous = None
            for i, op in enumerate(o for o in r["operations"] if "worker" in o):
                by_index[i].append(op)
                if previous and "submitted" in op and "track_end" in previous and op["origin"] == "automatic":
                    gaps.append((op["start"]-previous["start"])/1000 + op["submitted"]-previous["track_end"])
                previous = op
        for i, ops in by_index.items():
            ok = [o for o in ops if "submitted" in o]
            print(i, len(ok), "/", len(ops), "hit tickets/prefix",
                  sum("ticket_hit" in o for o in ok), sum("prefix_hit" in o for o in ok),
                  "ms", stats([o["submitted"] for o in ok]), end=" ")
            for field in ("resolver_requests", "ranges", "verified_bytes", "resolver_done", "range_body",
                          "range_ready", "decoder_ready", "output_pull"):
                if values := [o[field] for o in ok if field in o]:
                    print(field, round(median(values), 2), end=" ")
            pulls = [o["output_pull"] for o in ok if "output_pull" in o]
            if pulls:
                print("pull_ms", len(pulls), stats(pulls), end=" ")
            print()
        if gaps:
            print("gap", stats(gaps))


if __name__ == "__main__":
    for name in sys.argv[1:]:
        summary(Path(name))
