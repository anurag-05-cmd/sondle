"""Unified engine integration with real AAC and loopback HTTP faults.
No public network, no physical endpoint required.
"""
import hashlib
import http.server
import json
import os
from pathlib import Path
import queue
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time

from fragmented_fixture import fragmented_aac


def events(output):
    return [json.loads(line) for line in output.splitlines() if line.strip()]


def main():
    binary = str(Path(sys.argv[1]).resolve())
    aac = Path("tests/fixtures/tone.m4a").read_bytes()
    # The nonfragmented short tone is repeated as fragmented MP4 for actual AAC.
    # Make the first response fail during startup; a retry must deliver identical PCM.
    payload = fragmented_aac(aac, fragment_count=3)
    attempts = {}
    retry_started = threading.Event()
    release = threading.Event()

    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *args):
            pass

        def do_GET(self):
            match = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
            if not match:
                self.send_error(400)
                return
            start, end = map(int, match.groups())
            end = min(end, len(payload) - 1)
            body = payload[start:end + 1]
            key = (self.path, start)
            attempts[key] = attempts.get(key, 0) + 1
            n = attempts[key]
            if self.path == "/denied":
                self.send_response(403)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(payload)}")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("ETag", '"engine-v1"')
            self.end_headers()
            try:
                if self.path in ("/recover", "/stall") and n == 1:
                    self.wfile.write(body[:len(body)//2])
                    self.wfile.flush()
                    self.close_connection = True
                    self.connection.shutdown(socket.SHUT_WR)
                    return
                if self.path == "/stall":
                    retry_started.set()
                    release.wait(10)
                    return
                self.wfile.write(body)
                self.wfile.flush()
            except OSError:
                pass

    with tempfile.TemporaryDirectory() as temp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        root = Path(temp)
        media = root / "fixture.m4a"
        media.write_bytes(payload)
        baseline = subprocess.run([binary, "profile", str(media)], capture_output=True, text=True, check=True)
        rate, channels, samples = map(int, re.search(r"rate=(\d+) channels=(\d+) samples=(\d+)", baseline.stdout).groups())
        assert rate > 0 and channels > 0 and samples > 0
        seek = subprocess.run([binary, "indexed-seek-smoke", str(media)],
                              capture_output=True, text=True, timeout=15)
        assert seek.returncode == 0 and "indexed_seek=PASS" in seek.stdout, seek
        print(seek.stdout.strip(), flush=True)
        env = dict(os.environ,LOCALAPPDATA=temp,TEMP=temp,TMP=temp)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        base = f"http://127.0.0.1:{server.server_port}"
        try:
            if len(sys.argv)>2:
                old=subprocess.run([str(Path(sys.argv[2]).resolve()),"queue-probe","ready,seek=5600,ready,seek=400,ready,seek=1800,ready,50",base+"/baseline"],env=dict(env,SONDLE_PLAYBACK_TRACE="1"),capture_output=True,text=True,timeout=15,check=True)
                marks=[json.loads(line.partition("=")[2]) for line in old.stderr.splitlines() if line.startswith("playback_trace=")]
                for a,b in zip([e["us"] for e in marks if e["stage"]=="seek_command"],[e["us"] for e in marks if e["stage"]=="seek_submitted"]):
                    print("baseline_seek_submit_ms",(b-a)/1000,"requests",sum(e["stage"]=="range_start" and a<=e["us"]<=b for e in marks),flush=True)
            probe = subprocess.run(
                [binary, "queue-probe", "ready,seek=5600,ready,seek=400,ready,seek=1800,ready,50",
                 base+"/seek"], env=dict(env, SONDLE_PLAYBACK_TRACE="1"),
                capture_output=True, text=True, timeout=15)
            assert probe.returncode == 0, probe
            trace = [json.loads(line.partition("=")[2]) for line in probe.stderr.splitlines()
                     if line.startswith("playback_trace=")]
            stages = [e["stage"] for e in trace]
            assert stages[:stages.index("submitted")].count("range_start") == 1, stages
            assert stages.count("seek_submitted") == 3, stages
            commands = [e["us"] for e in trace if e["stage"] == "seek_command"]
            pulled = [e["us"] for e in trace if e["stage"] == "seek_mixer_pull"]
            assert len(commands) == len(pulled) == 3, trace
            for a,b in zip(commands,pulled):
                events_in_seek = [e["stage"] for e in trace if a <= e["us"] <= b]
                print("seek_ms", (b-a)/1000,"submit_ms",next(e["us"]-a for e in trace if e["stage"]=="seek_submitted" and a<=e["us"]<=b)/1000, "requests", events_in_seek.count("range_start"),
                      "cache_hits", events_in_seek.count("seek_cache_hit"), flush=True)
            landed = [e["value"] for e in trace if e["stage"] == "landed_ms"]
            assert len(landed) == 3 and all(abs(a-b) <= 30 for a, b in zip(landed, [5600, 400, 1800])), landed
            assert base not in probe.stderr
            sources = [str(media), base + "/recover", base + "/clean", str(media), base + "/clean"]
            result = subprocess.run([binary, "engine-headless", *sources], env=env,
                                    stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=65)
            assert result.returncode == 0, result
            ev = events(result.stdout)
            assert all(e["version"] == 1 for e in ev)
            done = [e for e in ev if e["event"] == "track_complete"]
            assert [e["track"] for e in done] == list(range(1, 6)), ev
            assert all(e["samples"] == samples for e in done), done
            assert len({e["pcm_fingerprint"] for e in done}) == 1, done
            assert done[1]["transport"]["retries"] >= 1, done
            assert done[1]["transport"]["peak_block_bytes"] <= 65536
            assert done[2]["transport"]["verified_blocks"] > 0
            resources = [e["player"] for e in ev if e["event"] == "resources"]
            assert len(resources) == 5
            assert all(r["working_set_bytes"] > 0 and r["handles"] > 0 for r in resources)
            # Generous regression guards; snapshots are not a full leak proof.
            assert resources[-1]["handles"] <= resources[0]["handles"] + 32, resources
            assert resources[-1]["private_bytes"] <= resources[0]["private_bytes"] + 16 * 1024 * 1024, resources
            assert str(media) not in result.stdout and base not in result.stdout
            assert ev[-1]["event"] == "finished" and ev[-1]["completed"] == 5
            print("engine_resources=" + json.dumps(resources), flush=True)

            bad = subprocess.run([binary, "engine-headless", base + "/denied", str(media)],
                                 env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=10)
            assert bad.returncode != 0
            bad_events = events(bad.stdout)
            assert any(e["event"] == "track_error" and e["io_kind"] == "PermissionDenied" for e in bad_events)
            assert len([e for e in bad_events if e["event"] == "track_open"]) == 1
            assert attempts[("/denied", 0)] == 1

            proc = subprocess.Popen([binary, "engine-headless", base + "/stall", str(media)],
                                    env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, text=True, bufsize=1)
            messages = queue.Queue()
            def pump():
                for line in proc.stdout:
                    messages.put(json.loads(line))
                messages.put(None)
            threading.Thread(target=pump, daemon=True).start()
            def expect(event, **fields):
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    e = messages.get(timeout=max(0.01, deadline - time.monotonic()))
                    assert e is not None, proc.stderr.read()
                    if e["event"] == event and all(e.get(k) == v for k, v in fields.items()):
                        return e
                raise AssertionError((event, fields))
            def send(cmd, id):
                proc.stdin.write(json.dumps({"cmd":cmd,"id":id}) + "\n")
                proc.stdin.flush()
            try:
                expect("track_open", track=1)
                assert retry_started.wait(8), "HTTP recovery did not begin"
                start = time.monotonic()
                send("skip", 1)
                expect("command_ack", id=1)
                expect("track_skipped", track=1)
                assert time.monotonic() - start < 3
                release.set()
                expect("track_open", track=2)
                expect("first_pcm", track=2)
                proc.stdin.write("x" * 600 + "\n")
                proc.stdin.flush()
                expect("command_rejected")
                send("pause", 2)
                a = expect("command_ack", id=2)
                assert a["paused"]
                time.sleep(0.25)
                send("status", 3)
                b = expect("command_ack", id=3)
                assert b["paused"] and b["decoded_ms"] == a["decoded_ms"]
                send("resume", 4)
                assert not expect("command_ack", id=4)["paused"]
                send("quit", 5)
                expect("command_ack", id=5)
                expect("track_cancelled", track=2)
                expect("finished", completed=0, skipped=1, quit=True)
                assert proc.wait(timeout=10) == 0
            finally:
                release.set()
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
        finally:
            release.set()
            server.shutdown()
            thread.join()
    print("engine_fixture=PASS mixed_sources=pass pcm_identity=pass fault_recovery=pass cancel_retry=pass structured_controls=pass resource_guard=pass terminal_denial=pass")


if __name__ == "__main__":
    main()
