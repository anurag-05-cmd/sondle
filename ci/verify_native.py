"""Verify the actual packaged Windows GUI executable in an isolated profile."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile


def verify(path):
    app = Path(path).resolve(strict=True)
    tone = Path("tests/fixtures/tone.m4a").resolve(strict=True)
    with tempfile.TemporaryDirectory() as profile:
        def invoke(*args):
            return subprocess.run([app, *args], cwd=profile,
                                  env=dict(os.environ, LOCALAPPDATA=profile, TMP=profile, TEMP=profile),
                                  stdin=subprocess.DEVNULL, capture_output=True, text=True,
                                  check=True, timeout=45).stdout
        assert invoke("resolver-version").strip() == "InnerTube (native)"
        rows = [json.loads(line) for line in invoke("engine-headless", tone).splitlines()]
        assert any(row["event"] == "track_complete" and row["samples"] > 4096 for row in rows)
        assert rows[-1]["event"] == "finished" and rows[-1]["completed"] == 1
        assert "Fixture song" in invoke("songs-search-fixture", "fixture")
    print("Native build verified, catalogue and local AAC playback passed")


if __name__ == "__main__":
    verify(sys.argv[1])
