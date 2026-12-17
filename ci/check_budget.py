"""Run Windows release diagnostics against a fresh local profile, never the user's data."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

import desktop_release
from profile_desktop import measure

LIMIT = 150_000_000


def validate(report):
    if report["partial"]:
        raise ValueError("Incomplete process-tree sampling")
    for field in ("tree_ws", "tree_private"):
        if report[field]["peak_bytes"] > LIMIT:
            raise ValueError(f"{field} exceeded {LIMIT} bytes")


def sample(exe, directory, mode, seconds):
    env = dict(os.environ, LOCALAPPDATA=directory, TEMP=directory, TMP=directory,
               SLINT_BACKEND="winit-software", SLINT_STYLE="fluent-dark", SLINT_SCALE_FACTOR="1")
    root = Path(directory)
    command = [exe]
    if mode in ("smoke","combined","import"):
        desktop_release.write_tone(root / "tone.wav")
        if mode in ("combined","import"):
            (root/"tone.lrc").write_text("[00:00.00]One\n[00:01.25]Two\n", encoding="utf8")
        command.extend(["studio-smoke" if mode=="smoke" else "studio-feature-probe", root / "tone.wav"])
        if mode == "import":
            command.append("import")
    if mode == "library":
        folder = root / "SondleAudioV2"
        folder.mkdir()
        likes = [{"id": f"{i:011d}", "title": f"Recording {i}", "artist": f"Artist {i%64}",
                  "duration_ms": 210000} for i in range(1000)]
        (folder / "library.json").write_text(json.dumps({"version": 2, "likes": likes,
            "playlists": [{"name": "Order", "items": likes[:80]}], "update_mode": 0}), "utf8")
    with subprocess.Popen(command, cwd=root, env=env) as app:
        try:
            if mode in ("smoke","combined","import"):
                data = measure(app, 0, 120)
                if app.wait(timeout=5):
                    raise RuntimeError("Smoke probe failed")
            else:
                data = measure(app, 3, seconds)
                if app.poll() is not None or data.get("elapsed_s", 0) < seconds - 0.5:
                    raise RuntimeError("Incomplete idle workload")
        finally:
            # Only the isolated benchmark launched above, after sampling has finished.
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=5)
    return dict(mode=mode, sha256=desktop_release.digest(exe), **data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--seconds", type=int, choices=range(5, 121), default=15, metavar="5..120")
    parser.add_argument("--combined", action="store_true")
    parser.add_argument("--import-playback", action="store_true")
    args = parser.parse_args()
    binary = args.binary.resolve()
    desktop_release.check_gui_subsystem(binary)
    reports = []
    for name in ["idle", "library", "smoke"] + (["combined"] if args.combined else []) + (["import"] if args.import_playback else []):
        with tempfile.TemporaryDirectory() as tmp:
            result = sample(binary, tmp, name, args.seconds)
            print(json.dumps(result), flush=True)
            reports.append(result)
    for report in reports:
        validate(report)
