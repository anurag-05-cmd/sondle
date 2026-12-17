"""Summarize a GitHub Actions jobs response using elapsed runner seconds."""
from datetime import datetime
import json
from pathlib import Path
import sys


def timestamp(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def seconds(item):
    return (timestamp(item["completed_at"]) - timestamp(item["started_at"])).total_seconds()


def report(payload):
    if payload["total_count"] != len(payload["jobs"]):
        raise ValueError("Incomplete response. Fetch all job pages.")
    jobs = [job for job in payload["jobs"] if job["conclusion"] != "skipped"]
    if not jobs or any(not j["completed_at"] for j in jobs):
        raise ValueError("Run still in progress")
    first = min(timestamp(j["started_at"]) for j in jobs)
    last = max(timestamp(j["completed_at"]) for j in jobs)
    print("| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |")
    print("|---|---|---:|---:|---:|---:|")
    for job in jobs:
        restore = post = build = 0
        for step in job["steps"]:
            if not step.get("completed_at") or step["conclusion"] == "skipped":
                continue
            name = step["name"].lower()
            if "rust-cache" in name or "actions/cache" in name:
                if name.startswith("post "):
                    post += seconds(step)
                else:
                    restore += seconds(step)
            elif "build desktop targets" in name or "cargo build " in name or "compile the production" in name or "--no-run" in name:
                build += seconds(step)
        print(f'| {job["name"]} | {job["conclusion"]} | {seconds(job):g} | {restore:g} | {build:g} | {post:g} |')
    print()
    print(f'Job span {(last-first).total_seconds():g} s. Aggregate {sum(map(seconds, jobs)):g} runner s.')


if __name__ == "__main__":
    for path in sys.argv[1:]:
        report(json.loads(Path(path).read_text(encoding="utf-8-sig")))
