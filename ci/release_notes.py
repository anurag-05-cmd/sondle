"""Refuse releases without a human changelog and implementation notes."""
from pathlib import Path
import re
import sys


def validate(text):
    parts = re.split(r"^#{1,6} +(.+?)\s*$", text, flags=re.MULTILINE)
    headings = parts[1::2]
    bodies = parts[2::2]
    for heading in ("Changelog", "Technical details"):
        if headings.count(heading) != 1:
            raise ValueError(f"Expected one {heading} section")
        body = bodies[headings.index(heading)].strip()
        if len(body) < 24 or re.search(r"\b(TODO|TBD|FIXME)\b", body, re.I):
            raise ValueError(f"Incomplete {heading} section")


def load(tag):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?", tag):
        raise ValueError("Invalid version tag")
    text = (Path(__file__).resolve().parents[1] / "docs/releases" / (tag + ".md")).read_text("utf-8")
    validate(text)
    return text


if __name__ == "__main__":
    print(load(sys.argv[1]))
