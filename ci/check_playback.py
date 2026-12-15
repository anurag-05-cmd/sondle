"""Exercise the installed and portable players from an unrelated working directory."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from bundle import PINS, digest
from fragmented_fixture import fragmented_aac


def check(player, helper):
    player = player.resolve()
    helper = helper.resolve()
    for name, expected in PINS.items():
        if digest(player.with_name(name)) != expected:
            raise RuntimeError(f"Wrong installed helper {name}")
    with tempfile.TemporaryDirectory(prefix="Sondle playback ") as folder:
        tmp = Path(folder)
        env = {k: v for k, v in os.environ.items() if k not in {
            "SONDLE_YT_DLP", "VELOCE_YT_DLP", "SONDLE_QUICKJS", "VELOCE_QUICKJS", "GH_TOKEN"}}
        env.update(LOCALAPPDATA=folder, TMP=folder, TEMP=folder)

        def run(*args, success=True):
            result = subprocess.run(args, capture_output=True, text=True, encoding="utf8",
                                    errors="replace", cwd=tmp, env=env, timeout=55)
            if (result.returncode == 0) != success or "private-fixture" in result.stderr + result.stdout:
                raise RuntimeError(f"Failed {args[1]} with exit {result.returncode}")
            return result

        assert run(player, "resolver-version").stdout.strip() == "yt-dlp 2026.12.12"
        assert "0.18.0" in run(player.with_name("qjs.exe"), "--version").stdout
        # Offline metadata selection by the actual installed yt-dlp. No media URL is contacted.
        info = tmp / "test.json"
        info.write_text(json.dumps(dict(id="fixture", title="test", duration=5, formats=[
            dict(format_id="140-0", url="https://example.invalid/tone.m4a", protocol="https",
                 ext="m4a", vcodec="none", acodec="mp4a.40.2")
        ])), "utf8")
        selector = "140[protocol=https]/ba[ext=m4a][acodec=mp4a.40.2][protocol=https]"
        result = run(player.with_name("yt-dlp.exe"), "--ignore-config", "--no-plugin-dirs",
                     "--no-remote-components", "--no-cache-dir", "--simulate", "--load-info-json",
                     info, "-f", selector, "--print", "%(format_id)s")
        assert result.stdout.strip() == "140-0"
        # Use the packaged extractor to project timed captions without writing
        # sidecars or downloading either recording or subtitle data.
        metadata = json.loads(info.read_text("utf8"))
        caption = dict(ext="json3", url="https://www.youtube.com/api/timedtext?v=aaaaaaaaaaa&fmt=json3&lang=hi")
        metadata.update(id="aaaaaaaaaaa", language="hi", subtitles={"hi":[caption]})
        info.write_text(json.dumps(metadata), "utf8")
        result = run(player.with_name("yt-dlp.exe"), "--ignore-config", "--no-plugin-dirs",
                     "--no-remote-components", "--no-cache-dir", "--no-js-runtimes",
                     "--extractor-args", "youtube:skip=hls,dash,translated_subs",
                     "--simulate", "--skip-download", "--no-playlist", "--ignore-no-formats-error",
                     "--write-subs", "--write-auto-subs", "--sub-format", "json3",
                     "--sub-langs", "all,-live_chat", "--print",
                     "%(.{id,duration,language,requested_subtitles})j", "--load-info-json", info)
        assert json.loads(result.stdout)["requested_subtitles"]["hi"]["url"] == caption["url"]
        assert not list(tmp.glob("*.json3"))
        # Feed a real AAC stream through the GUI queue, decoder, mixer and prefetch.
        audio = tmp / "audio.m4a"
        audio.write_bytes(fragmented_aac(Path("tests/fixtures/tone.m4a").read_bytes(), fragment_count=3))
        stats = run(player, "profile", audio).stdout
        rate, channels, samples = map(int, re.search(
            r"rate=(\d+) channels=(\d+) samples=(\d+)", stats).groups())
        assert samples > 0
        gate = tmp / "fixture.gate"
        gate.touch()
        env.update(SONDLE_YT_DLP=str(helper), VELOCE_TEST_SLOW_START="1", VELOCE_TEST_PIPE_AAC=str(audio),
                   VELOCE_TEST_PIPE_GATE=str(gate), VELOCE_TEST_PIPE_DURATION=str(samples / (rate * channels)))
        success = run(player, "gui-prefetch-smoke", "yt:WWWWWWWWWWW", "yt:SSSSSSSSSSS")
        assert "gui_prefetch=PASS hits=1" in success.stdout
        assert success.stderr.count("audio_track_first_pcm_ms=") == 2
        first = re.search(r"audio_resolver_first_byte_ms=(\d+)", success.stderr)
        assert first and int(first[1]) >= 21000
        launches = gate.with_suffix(".launches")
        assert launches.read_text().splitlines() == ["SSSSSSSSSSS"]
        # The full resolver remains available for format misses only.
        env.pop("VELOCE_TEST_SLOW_START")
        fallback = run(player, "gui-prefetch-smoke", "yt:XXXXXXXXXXX", "yt:ZZZZZZZZZZZ")
        assert gate.with_suffix(".transient").read_text() == "2"
        assert gate.with_suffix(".miss").read_text() == "direct"
        assert fallback.stderr.count("audio_track_first_pcm_ms=") == 2
        denied = run(player, "gui-prefetch-smoke", "yt:VVVVVVVVVVV", "yt:SSSSSSSSSSS", success=False)
        assert "BotVerificationRequired" in denied.stderr
        assert launches.read_text().splitlines() == ["SSSSSSSSSSS"]
        print("packaged_gui=PASS resolver=2026.12.12 captions=pass direct=pass js_fallback=pass transient_retry=pass startup_21s=pass alternate_aac=pass tracks=2 verification_stop=pass")


if __name__ == "__main__":
    check(Path(sys.argv[1]), Path(sys.argv[2]))
