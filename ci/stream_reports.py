"""Offline schema-1 analysis. Keep filenames, wall time, and raw events local."""
from collections import Counter
from pathlib import Path
import json
import re
import sys


def sessions(folder):
    groups = {}
    for p in sorted(folder.glob("audio-*.json")):
        m = re.fullmatch(r"audio-(\d+)-(\d+)-(\d+)\.json", p.name)
        if not m:
            continue
        d = json.loads(p.read_bytes())
        assert d["schema"] == 1 and re.fullmatch("[0-9a-f]{40,64}", d["commit"])
        wall, pid, at = map(int, m.groups())
        assert at == d["failure_us"]
        origin = wall // 1000 - at
        # PID reuse must not join unrelated runs. Clock changes can split one.
        group = next((g for (rev, process, start), g in groups.items()
                      if rev == d["commit"] and process == pid and abs(start-origin) < 2000000), None)
        if group is None:
            group = groups[d["commit"], pid, origin] = dict(
                rev=d["commit"][:8], snapshots=[], raw=0, events=Counter())
        assert d["trigger"] in ("seek_failed", "playback_failed", "repeated_starvation",
                                "failure_skip", "duration_mismatch")
        group["snapshots"].append((at, d["trigger"]))
        group["raw"] += len(d["events"])
        # Multiset union retains same-microsecond repetitions within one snapshot.
        group["events"] |= Counter(tuple(row) for row in d["events"])
    return groups.values()


def summarize(group):
    events = sorted(group.pop("events").elements(), key=lambda e: e[0])
    counts = Counter(k for _, _, k, _ in events)
    headers = Counter()
    denied = []
    crossings = []
    unpaired_headers = 0
    pending = {}
    last = {}
    starts = {}
    timelines = []
    samples = []
    for us, op, k, v in events:
        assert all(type(n) is int for n in (us, op, v))
        info = last.setdefault(op, {})
        info[k] = v
        if k in ("worker", "seek_requested_ms", "dispatch"):
            starts.setdefault(op, {})[k] = us
        if k == "first_pull_us":
            for origin, start in starts.get(op, {}).items():
                if start <= v <= us:
                    timelines.append((op, origin, v-start))
        if k in ("schedule_ahead", "schedule_foreground", "schedule_background"):
            info["lane"] = k
        if k == "range_start":
            pending.setdefault(op, []).append([v, None])
        if k == "range_end" and pending.get(op):
            pending[op][-1][1] = v
        if k == "range_headers":
            headers[v] += 1
            outstanding = pending.get(op, [])
            span = outstanding[0] if len(outstanding) == 1 else None
            if outstanding:
                outstanding.pop(0)
            if span is None or span[1] is None:
                unpaired_headers += 1
            elif span[0] < 1_048_576 <= span[1]:
                crossings.append(dict(op=op, span=span, status=v))
            if v == 403:
                denied.append(dict(us=us, op=op, span=span, last_lane=info.get("lane"),
                                   last_ttl=info.get("ticket_remaining_s"),
                                   last_returned_end=info.get("returned_end")))
        if k in ("last_consumed_ms", "last_decoded_ms", "range_total_us",
                 "first_pull_us", "resolver_total_us", "scheduler_wait_us",
                 "transfer_ms", "buffered_ms_estimate", "consumed_us", "seek_failed",
                 "ticket_miss", "ticket_hit", "transport_failure", "sink_starved",
                 "decoder_packet_failure", "range_ready", "range_headers",
                 "seek_start", "seek_requested_ms", "seek", "playback_failed", "track_end"):
            samples.append((us, op, k, v))
    return dict(**group, unique=len(events), to_pull_us=timelines, headers=dict(headers), refused=denied,
                crossing_1mib=crossings, unpaired_headers=unpaired_headers,
                counts={k: counts[k] for k in ("range_start", "range_ready", "ticket_miss",
                        "ticket_hit", "ticket_renew", "media_redirect", "sink_starved",
                        "decoder_packet_failure", "transport_failure", "seek_failed")},
                verified_bytes=sum(v for _, _, k, v in events if k == "range_ready"),
                samples=samples)


if __name__ == "__main__":
    runs = list(sessions(Path(sys.argv[1])))
    if not runs:
        raise SystemExit("No schema-1 reports found")
    for i, group in enumerate(runs, 1):
        report = summarize(group)
        if "--include-events" not in sys.argv[2:]:
            report.pop("samples")
        print(json.dumps(dict(run=i, **report), separators=(",", ":")))
