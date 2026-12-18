# Playback regression investigation · Experimental 9

Use E6 (`852e8d37`) as the comparison build. The downloaded E9 executable completed one authorized Windows streaming run and a separate interactive playback check. These post-publication results supplement the prerelease notes written before the live checks. Stable v0.2.4 and main retain the original player. Live service behavior can vary between sessions, even on the same machine.

## Four supplied E7 reports

These reports overlap. Their events belong to **one desktop process** on `dc10dbd8` with tracing off. Counting each snapshot independently would overstate the failures. No personal reports, identifiers, tickets or media were added to Git.

* Two selections failed before PCM. In each, the 16,384-byte AAC prefix received HTTP 302 and the alternate Opus prefix also received 302. Redirects were disabled and both responses became invalid transport data. The reports omit Location, so we cannot determine whether those destinations pass the new validation.
* Two indexed jumps landed at 50,418 ms and 57,586 ms. The subsequent forward transfers at 874,832 and 999,147 received 403. After the second refusal, two seeks could not read SIDX metadata. Both rolled back, to 58,567 and 59,206 ms. They did not reach their requested positions.
* A different selection recovered from a prefix timeout and landed at 13,101 and 54,947 ms. A later foreground request at 1,081,960 received 403. The failed target was 66,733 ms. The last consumed position was 55,658 ms.
* No background prediction failure or failure-driven queue skip appears in these snapshots. These 403s occurred on ordinary forward and foreground requests. The logs cannot establish why the provider refused them, a universal byte threshold or a tracing effect.

## Separate bisections

All released EXEs came from the published Windows artifacts and were identified by their SHA-256 digests. The HTTP fixture serves generated fragmented AAC with absolute offsets and private max-age. A malformed 206 is injected at one specific range. The success condition includes continued PCM around 93 and 13 seconds, matching prepared and consumed epochs and no queue advance.

| Build | Obsolete 256 KiB forward reply on seek | Malformed 64 KiB optional fill | No-store control |
| --- | --- | --- | --- |
| E4 51103dea | Pass | No fill, playback passed | Pass |
| E5 c78b54aa | Failed | No fill, playback passed | Pass |
| E6 852e8d37 | Failed | No fill, playback passed | Pass |
| E7 dc10dbd8 | Failed | Failed | Pass |
| E8 c11156d2 | Failed | Failed | Pass |
| E9 2c5d97f7 | Pass | Fault observed, playback passed | Pass |

1. E5 introduced private cache freshness in `199d144`. This exposed a pre-existing error path. E4 dropped the obsolete transfer on seek under this policy. E5 kept the reply and accepted its error even when the seek needed unrelated bytes. E6 changed visitor setup, queue staging and offline cancellation. It retained this failure mode. Without an E5 live trace we cannot attribute the user's E5 session to this defect.
2. E7 introduced optional fill in `811f246`. A malformed optional response set the same permanent error as an invalid required read. Both E7 and E8 stopped at 3,041 ms on this fixture. `dc10dbd8` deferred forward reads until consumer acknowledgement and a dwell period. It did not isolate the error. E8 retained the same code during its transition and resampler changes.

## What changed

* Native signed readers use demand traffic and one forward transfer. Automatic fill, scrub and metadata speculation stay disabled there. Other readers discard malformed optional responses, stop predicting after failure and fetch required data normally. They also ignore malformed obsolete forward responses. A demanded corrupt response, positive representation mismatch or refusal still fails closed.
* A committed seek frees a forward slot that no longer covers the reader's next boundary. Expired data is evicted and newly verified fresh responses may start history again. No-store, no-cache and explicit history opt-out remain conservative. The compressed cache stays at 5 MiB.
* The transport publishes denials before releasing scheduler capacity. Renewal checks cancellation, supersession, old and new ticket denial and remaining lifetime before changing the URL. It cannot clear a denial. No refusal triggers another resolution.
* Only a pinned native representation may follow up to two routing hops for 302, 307 or 308, within the original deadline. Require an absolute HTTPS Googlevideo media URL, a single Location, a matching media path, ID, itag, length, microsecond revision and expiry. Reject userinfo, fragments, nonstandard ports, duplicate identity fields and extra ticket headers. Keep the range and If-Range validators. Direct HTTP sources still reject redirects. This covers validated redirects only.

## Reproduction

From the repository root on Windows, use `python ci/replay_regression.py <exe>` for the candidate gate. Supplying multiple EXEs produces a historical comparison without requiring old builds to pass. `python ci/ticket_replay.py` drives the Rust recording parser and reader against generated DASH with a pinned date and no ETag. The test replaces only the origin in test code. The exact requests were 0–16,383, 16,384–278,527, 1,834,491–1,900,026, 735,483–801,018 and 3,299,835–3,365,370. Returning to the first jump required no new request. This tests signed-range handling separately from the packaged consumer.

Use `python ci/live_v2.py <exe> --fixture --device` for a Windows device comparison. Without `--fixture`, supply an authorized recording via the local AUTHORIZED_ID environment variable. Use a recording over 100 seconds. The default is a paced software consumer with a natural finish. The optional `--device` uses Windows audio and a per-process endpoint meter. The optional `--gui` launches the desktop player with an explicit queue, exercises the controls and uses two generated local successors for skip and transition checks. GUI automation needs an uninterrupted desktop. Missing authorization or endpoint evidence must remain unverified. A nonzero exit after interrupted playback is not a live pass.

Open **Settings → Playback diagnostics → Export latest report** after an unexpected failure. Reports are local under `%LOCALAPPDATA%\SondleAudioV2\diagnostics`. Exported JSON can be shared manually. Keep personal data, URLs and credentials out of bug reports.

## Candidate and verification

[Windows run 50303663314](https://github.com/anurag-05-cmd/sondle/actions/runs/50303663314) completed successfully in 597 seconds. [Experimental 9](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-9) points to `2c5d97f70a80d6997fe662a6a6f5f4667327180470dc9c20c9d76909891f6646`. The public EXE, CI provenance and ZIP member all give SHA-256 `be77c11f214adb7253518bd6c3260e16f56703eaf114b4f6053e72f96be47ace`. All 14 public files were downloaded and verified. The main ref remained `50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c`.

* In addition to the released binaries, separate local Rust CLI builds of `199d144`, `e83e6a0` and `811f246` reproduced the first two obsolete-reply failures and the optional-fill failure respectively. The E9 release passed all three cases after download. The malformed optional reply was observed once, with no terminal reader error. The forward and backward landings were 92,000 and 12,000 ms, with PCM still advancing to 93,021 and 13,021 ms.
* CI passed 114 desktop tests, native drag seeking, the 510-switch stress test, fault injection, rollback, privacy, queue preservation, packaging and isolated upgrade tests. The delayed synthetic 240.74-second recording completed in 241.05 seconds, with ten verified transfers, nine ready forward reads and no retries. The paced process tree peaked at 12.56 MiB working set and 4.11 MiB private commit.
* The idle standalone E9 profile peaked at 9.07 MiB private commit, 7.24 MiB private working set and 36.71 MiB total working set. Tree commit and working set matched the native process. For E6 the idle private commit and total working set were 8.89 and 36.59 MiB. The measurements are synthetic and exclude live-provider and interactive library workloads.

## Windows playback evidence

The live test used the repository's Blender Foundation reference through the production InnerTube resolver, the published EXEs and the same Windows output device. Clean profiles were isolated from personal settings. The endpoint check samples the player process's Windows render session. A signal is evidence of rendered audio, not a microphone capture or proof of physical speaker latency. PCM timestamps come from the consumer epoch. Differences from targets measure position error, not seek latency. Each run is a single observation. Service conditions varied between runs.

| Published build | Interface | Verified HTTP 206s | Consumer and result |
| --- | --- | ---: | --- |
| E4 | Device probe | 24 | PASS. Natural end, 5,007,990 verified bytes |
| E5 | Device probe | 19 | PASS. Natural end, 4,287,094 verified bytes |
| E6 | Desktop GUI | 5 | FAIL. Reached 62,520 ms and resumed from pause. First forward seek failed with a transport error. Exact HTTP status unavailable |
| E7 | Device probe | 66 | PASS. Natural end, 4,415,603 verified bytes |
| E8 | Desktop GUI | 14 | FAIL. Last sampled position 16,059 ms. Automatic fill at 1,064,960 received HTTP 403. Further access UNVERIFIED |
| E9 | Device probe | 19 | PASS. Natural end, 4,287,094 verified bytes |

The device probe ran past 63 seconds, sought to 92 seconds, paused and resumed, sought back to 15 seconds and repeated the jump to 92 seconds. E9 consumed PCM at 92,029, 15,009 and 92,010 ms respectively, with epochs 2, 3 and 4. The last periodic sample was 271,690 ms, followed by one natural completion. E9 used fewer ranges than E7 on this workload. Neither run establishes the odds of a provider refusal.

**E9 live desktop upgrade check · PASS.** A disposable E6 profile was written to disk and then opened with the downloaded E9 GUI. The E6 setup run produced audio but its automated pause check was inconclusive. For the E9 run, a local keyboard harness exercised the native controls on the explicitly queued authorized recording. The first seek followed 62,519 ms of consumed playback and pause/resume. Target → first consumed PCM was 67,729 → 67,740 ms, 63,870 → 63,879 ms and 70,059 → 70,068 ms. The process had an active Windows render signal. Six valid 206 responses provided 1,327,104 bytes. The forward range at 1,064,960 succeeded here. Manual next selected local audio, followed by a natural transition to a second local fixture and a natural end. This run exercised real GUI playback with keyboard input, without driving a search or testing a live-to-live transition. The separate E9 device probe above verified the provider track through its own natural end.

The earlier E6 and E8 desktop runs used the same reference and device, but used window controls instead of the scripted device sequence. An earlier E6 attempt stopped during startup after a 2,930 ms sample, without a classified cause. No refused ticket was retried. The supplied E7 recordings are anonymous and could not be matched to the public test reference. No live E5 trace from the user's failure was available.

The local generated AAC device comparison passed across E4 through E9 with a positive Windows session signal, three matching consumer epochs, pause/resume, manual skip and two natural completions. Separate GUI trials were sensitive to keyboard focus and media command delivery. Some timed out before a seek command reached the engine. Those attempts are inconclusive. The upgrade tests used generated library data, without opening or modifying a personal profile.
