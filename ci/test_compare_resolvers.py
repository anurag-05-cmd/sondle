"""No network, media identifiers or external resolver processes required."""
import json
import unittest
from unittest.mock import patch

import compare_resolvers as probe


class Process:
    returncode = 0

    def __init__(self, args, *, stdout, env, **_):
        assert env["SONDLE_RESOLVER"] == "innertube"
        assert "GH_TOKEN" not in env
        self.output = stdout

    def __enter__(self):
        for message in self.rows:
            self.output.write((message + "\n").encode())
        return self

    def __exit__(self, *_):
        pass

    def poll(self):
        return 0

    def wait(self, timeout):
        return 0


class Bench(unittest.TestCase):
    def sample(self, rows, mode="resolver-bench"):
        Process.rows = rows
        with patch.object(probe.subprocess, "Popen", Process), patch.object(
                probe.profile_desktop, "measure", return_value={"partial": 0}):
            return probe.run("app", "innertube", mode, "AAAAAAAAAAA", 3)

    def test_failed_result_is_not_zero_latency(self):
        result = self.sample(['{"provider":"innertube","pass":"cold","ok":false,"error":"https://private.invalid"}'])
        self.assertFalse(result["ok"])
        self.assertNotIn("cold", result)
        self.assertNotIn("private", json.dumps(result))

    def test_label_and_completion_required(self):
        with self.assertRaises(RuntimeError):
            self.sample(["playback_provider=yt-dlp"], "engine-headless")
        self.assertFalse(self.sample(["playback_provider=innertube"], "engine-headless")["ok"])
        self.assertTrue(self.sample(["playback_provider=innertube", "audio_track_first_pcm_ms=43",
                        '{"event":"track_complete","duration_verified":true}'], "engine-headless")["ok"])

    def test_percentiles_and_cache(self):
        self.assertEqual(probe.summary(range(1, 101)), {"n": 100, "p50_ms": 50.5, "p95_ms": 95})
        results = self.sample([json.dumps(dict(provider="innertube", ok=True, bitrate=128000,
                                                ms=ms, **{"pass": label}))
                               for label, ms in [("cold", 500), ("warm", 10)]])
        self.assertTrue(results["ok"])
        self.assertEqual(results["warm"], 10)
