"""One authorized reference, no access retries or disclosure of signed media URLs."""
import json
from pathlib import Path
import subprocess
import sys

# Big Buck Bunny, (c) 2008 Blender Foundation, https://peach.blender.org/about/
app = Path(sys.argv[1]).resolve(strict=True)
probe = subprocess.run([app, "resolver-bench", "wuRe9VnV1js"], stdin=subprocess.DEVNULL,
                       capture_output=True, text=True, timeout=90)
rows = [json.loads(row) for row in probe.stdout.splitlines() if row.startswith("{")]
if not rows or rows[0].get("provider") != "innertube":
    raise SystemExit("Missing native diagnostic")
reason = rows[0].get("error")
if reason == "BootstrapMissing":
    raise SystemExit("Music configuration not found")
if reason:
    print("Live playback unverified", reason if reason.isalpha() else "provider failure")
elif probe.returncode or len(rows) != 2 or not all(r.get("ok") for r in rows):
    raise SystemExit("Incomplete native resolution")
else:
    print("Native cold and warm resolution passed. Full playback unverified.")
