"""Aggregate numeric probe output. An incomplete soak is never a pass."""
import json
import math
from pathlib import Path
import sys


def latency(values):
    data = sorted(values)
    row = {"n": len(data)}
    for percentile in (50, 95, 99):
        if len(data) >= {50: 5, 95: 20, 99: 100}[percentile]:
            row[f"p{percentile}"] = data[math.ceil(percentile * len(data) / 100) - 1]
    return row


def summarize(path):
    lines = path.read_bytes().splitlines(keepends=True)
    data = [json.loads(line) for line in lines if line.endswith(b"\n")]
    done = bool(data and data[-1].get("status") == "PASS")
    result = {"complete": done, "revision": data[0].get("revision") if data else None}
    samples = [r for r in data if "prefix_us" in r]
    if not samples:
        return result
    result.update(prefix_us=latency([r["prefix_us"] for r in samples]),
                  requests=sum(r["requests"] for r in samples),
                  bytes=sum(r["bytes"] for r in samples))
    if "slot" in samples[0]:
        result.update(wav_prefix_us=latency([r["prefix_us"] for r in samples if r["slot"]]),
                      retries=sum(r["retries"] for r in samples))
        return result
    result.update(drain_us=latency([r["drain_us"] for r in samples]),
                  seek_read_us=latency([v for r in samples for v in r["seek_us"]]),
                  max_connections=max(r["connections_total"] for r in samples),
                  max_tasks=max(r["tasks"] for r in samples),
                  unclean=sum(any(r["queued_active_pages"]) for r in samples))
    if all(r["resources"] for r in samples):
        windows = [r["resources"] for r in samples]
        for key in ("handles", "working_set", "private_commit", "peak_working_set"):
            values = [r[key] for r in windows]
            result[key] = dict(first=values[0], last=values[-1], low=min(values), high=max(values))
            if len(values) >= 100:
                result[key]["medians_by_fifth"] = [
                    latency(values[i*len(values)//5:(i+1)*len(values)//5])["p50"] for i in range(5)]
        result.update(cpu_us=windows[-1]["cpu_us"], last_sample_ms=windows[-1]["process_age_wall_ms"])
    return result


if __name__ == "__main__":
    print(json.dumps({Path(p).stem: summarize(Path(p)) for p in sys.argv[1:]}, indent=2))
