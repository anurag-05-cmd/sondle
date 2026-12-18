# Native streaming investigation • experimental Audio V2

The tested source is [4dab532](https://github.com/anurag-05-cmd/sondle/commit/4dab5322a784b71468918e5138496e0b7feb2629ea9ca6fb75646dae34612944). The investigation removed automatic publication from this branch. No change to the stable application, update manifests or user profile is needed.

## Five supplied V9 reports

All five came from one process running 2c5d97f7. The four seek snapshots and one playback failure contain 186, 354, 573, 739 and 478 event rows. Deduplication by monotonic microsecond, operation, stage and numeric value leaves 1,217 unique rows from 2,330. The global report trigger and the operation event describe the same seek failure. Counting seek starts yields five, rather than counting every marker. These are overlapping windows with a gap before the last report. No report or personal identifier was added to Git.

| Operation | Requested ms | Indexed start | HTTP sequence for target | Rollback marker ms |
| --- | ---: | ---: | --- | ---: |
| 3 | 78,830 | 1,132,346 | 302 → 302 → 403 | 765 |
| 8 | 125,989 | 1,940,342 | 302 → 403 | 749 |
| 10 | 135,447 | 2,101,831 | No new request after denial | 2,338 |
| 14 | 173,177 | 2,748,293 | 403 | 629 |
| 20 | 147,355 | 2,263,496 | 403 | 879 |

Across all windows, 11 responses were 206, nine were 302 and five were 403. Four distinct 64 KiB target requests were refused. A fifth refusal involved uninterrupted playback. Operation 29 received contiguous 256 KiB ranges starting at 278,528, 540,672 and 802,816. The request for bytes 1,064,960–1,327,103 returned 403 at 520,019,318 µs. The last consumed timestamp was 65,509 ms about 4.82 seconds later. That delay is consistent with draining existing audio. Initial prefix requests for this operation fall outside the window. Sampled tickets had roughly six hours left. The captured 206 responses were fresh. Neither a successful prefix nor a future expiry guarantees subsequent access.

## Causal distinction and change

The HTTP refusal occurs before Symphonia, resampling or the device can receive the target. The probe reproduces it without these components. Refusals occurred with and without redirects and on both E6 and E9. The observations cannot establish why the CDN declined a particular request. A universal byte cap, token requirement, missing header, session affinity and timing-based policy all lack causal proof. No client substitution, cookie injection, signature change or retry after refusal was added.

There was also an independent, deterministic propagation defect. E9's normal Read path archived the active block before fetching a seek target. A failed target read latched a permanent reader failure. Restoring the offset did not restore that block or clear the failure. A rollback could still decode from Symphonia's internal buffer, publish a new epoch and then hit the poisoned reader. The first supplied session has a decoder failure immediately after its rollback marker.

For a new known DASH anchor, the engine now stages the first required range through the same validated transport before the demuxer moves. It reuses the response without another download, counts it against the existing seek budget and commits PCM only after ordinary seek validation and preroll. A rejected staged range keeps the active cursor, decoder, DSP, pause state, selection and epoch. The recorder emits seek_failed, seek_preserved_ms and preserved_epoch. A superseded command cannot publish a stale landing. A positive representation change is terminal. A shared ticket denial remains authoritative. Only pending audio and an already completed contiguous forward response can drain. The next unavailable byte stops playback with an error. This cannot make refused content playable.

The guard covers cold indexed fragment starts. Same-fragment traversal, partially cached metadata, deferred indexes, WebM and failures after the initial validated read still use the existing bounded decoder rollback. A successful rollback does not certify that subsequent transfers will succeed. No cache or PCM capacity increased.

## Source comparison

| Revision | Relevant behavior |
| --- | --- |
| Stable v0.2.4 to E4 51103de | The direct native player request remains. V2 adds provider index hints, a shared runtime and different decoder and output architecture. E4 already separates transient forward data from history. |
| E5 c78b54a | 199d144 introduced response freshness, stricter renewal identity and cancellation changes. The old read-ahead regression can be reproduced independently of a provider. |
| E6 852e8d3 | e83e6a0 shares visitor setup, pools connections and stages the next prefix. 852e8d3 checks offline state before publishing a token. The historical obsolete read-ahead fault still reproduced on E6. |
| E7 dc10dbd | 811f246 added prediction and lazy track growth. dc10dbd delayed forward work until after seek consumption. Malformed speculative data could poison the reader. |
| E8 c11156d | Added transition and resampling work. The E7 optional fill issue remained. |
| E9 2c5d97f to investigation base f568e5f | f51860f isolated optional range errors, gated native prediction and validated redirects. Both old synthetic regressions passed. f568e5f changed evidence only. |

See [E4–E9 regression and endpoint evidence](CI-V2-REGRESSIONS.md). Earlier user successes on E4 and E6 and failures on later versions are valuable observations. They do not isolate a CDN policy change.

### Request audit

The resolver uses one anonymous player context, passes the visitor value in the player request and sends the selected player user agent on media GETs. It requires a direct trusted HTTPS URL and rejects protected or ciphered options. When a version is available the resolver checks itag, length and microsecond last-modified fields against the URL. The media client parses the original URL without adding signature or range query parameters. It sends inclusive Range, identity encoding and If-Range after a validator has been established. Signed media uses pinned Last-Modified and length. Direct HTTP fixtures can use an ETag and a different prefix. The reader checks returned range, length, identity and body completeness.

Reqwest clients are pooled, automatic redirects and implicit retries are off. E9 handles at most two trusted 302/307/308 hops with matching path, resource, format, length, revision and expiry. The original ticket remains the starting point for subsequent requests. Captured transfers used HTTP/1.1. Connection reuse is possible, but the traces do not prove socket identity. Renewal near expiry requires equivalent audio and a valid new ticket, and rechecks cancellation and refusal. No renewal explains the observed early denials. Reusable history expires at the earliest freshness deadline. Explicit no-store and no-cache responses disable historical reuse independently of forward streaming.

## Native dependency decision

[RustyPipe 0.11.4](https://docs.rs/crate/rustypipe/0.11.4) was the latest published version found. Its [stream filter](https://docs.rs/crate/rustypipe/0.11.4/source/src/param/stream_filter.rs) selects audio-only metadata. Its [player](https://docs.rs/crate/rustypipe/0.11.4/source/src/client/player.rs) uses client-dependent deobfuscation and authorization data. The [manifest](https://docs.rs/crate/rustypipe/0.11.4/source/Cargo.toml.orig) includes rquickjs without a feature switch, and the [deobfuscator](https://docs.rs/crate/rustypipe/0.11.4/source/src/deobfuscate.rs) runs JavaScript. A client path without a particular transform cannot establish a JS-free distribution or authorized playback. The separate [rustypipe-downloader 0.3.1](https://docs.rs/crate/rustypipe-downloader/0.3.1/source/src/lib.rs) can stream response chunks into a download. Its public download interface does not supply a seekable playback reader and still depends on RustyPipe. E and F were excluded. There is no defensible CPU, memory, Windows playback or startup comparison for an excluded implementation.

The experimental catalogue previously brought in QuickJS even though Sondle's playback resolver was native. A [pinned catalogue-only source subset](../vendor/rustypipe-catalog/README.md) removes the player, JS runtime and parser. The normal desktop dependency gate rejects JS engines. The vendored code retains its upstream GPL-3.0 notice and requires ongoing upstream maintenance. This is a source maintenance tradeoff, independent of the 403. No new streaming dependency was justified.

## Probe evidence

[Build and usage](CI-V2-PROBES.md) • [Rust source](../tools/native-probe/src/main.rs) • [comparison script](../tools/native-probe/build-matrix.ps1)

The script extracts the exact E6 and E9 source trees. It checks the resolver, session, protocol, module and catalog implementations after removing only the E9 media redirect helper and its export. That helper belongs to transport. A/D and B/C therefore collapse to two binaries using one common probe lockfile. These are release-mode component comparisons, not the historical desktop binaries. Separate processes ran on the same Windows host with the same connection. They received independent anonymous tickets. No session was replayed.

| Blender Foundation recording | E6 transport A/D | E9 transport B/C |
| --- | --- | --- |
| Big Buck Bunny reference | 16,384 bytes then MediaForbidden on immediate jump | Skipped after refusal |
| Coffee Run | All 2,989,839 bytes, 13 verified responses, EOF | Same length, 13 verified responses, EOF |
| Spring | HTTP 206 then 403 | Three verified ranges and two cache hits across four jumps |
| CHARGE | Three verified ranges and two cache hits across four jumps | HTTP 206 then 403 |

Spring ran B/C first. CHARGE ran A/D first. Both second sessions were refused, so order and time remain confounders. Coffee Run passed in both sessions. No denied ticket was repeated. The jump reads byte 1,064,960 immediately after the 16 KiB prefix, then zero, the target again and 278,528. These checks cover compressed input only. The probe uses the production resolver and range reader but omits desktop queue scheduling and renewal callbacks. It cannot prove PCM accuracy or an authorization mechanism. See [Blender Studio's open film information](https://studio.blender.org/remixing/).

## Live Windows tests of 4dab532

[First Windows run](https://github.com/anurag-05-cmd/sondle/actions/runs/50345004146) • [investigation package](https://github.com/anurag-05-cmd/sondle/actions/runs/50345004146/artifacts/17249755135)

The packaged executable and the early player artifact both hashed to `0d3957c93508eff3cd013003efd781062390e1181e2dbf929447e4a7f3f02668`. The early artifact ran the first test. The packaging copy ran the others. The measurements use seven independent processes, ten distinct Blender movies, disposable profiles, the same Windows device, 2% app volume and the desktop executable's queue-device-probe mode. Each process used production resolution, range validation, decoding and CPAL output. All seven had a scalar peak greater than 0.0001 on the process's Windows render session. The meter sampled no microphone or media. It cannot certify physical speaker latency or every sample of every track. Live provider success is limited to each stated workload. No account, URL, anonymous visitor value, ticket or media body is included here.

| Workload | Observations |
| --- | --- |
| Caminandes 3 | PASS for uninterrupted playback. 11 × 206, 2,430,993 bytes, final PCM 150,140 ms, one natural end. Two underruns counted at finish, no sink_starved during production. |
| Agent 327 | PASS. Immediate jump to 110 s at byte 1,778,873, pause and resume, back to 10 s, cached return to 110 s, then scrub 22 → 34 → 43 s. Consumer epochs 2 through 5 matched, with first positions 110,020 / 10,010 / 110,030 / 43,010 ms. Each continued for over a second. |
| Sprite Fright → Cosmos Laundromat | PASS for manual Next. Two resolutions, four 206s. A prepared prefix was used. First callback 16.4 ms after selection. Second track played for 4,799 ms. |
| Sintel → Tears of Steel | PASS for indexed seek and natural queue transition. Two requests, target 875 s, first PCM 875,030 ms. Reached 888,093 ms and advanced once. The second recording played for 8,959 ms. Two underruns counted at the first end. |
| Elephants Dream | FAIL for access. A 302 then 403 at byte 1,779,321 prevented the 110 s target. PASS for containment. No new epoch, no request after refusal. Epoch 1 reached 2,299 ms before the target-position assertion stopped the trial. No claim beyond the available audio. |
| Glass Half → Caminandes 2 | PASS for manual Next. Two resolutions, two 302s and four 206s. The second track played for 4,699 ms. An unprepared selection took 737 ms to the first callback, above the preferred target. |
| Coffee Run | FAIL for access and paused recovery. The prefix and forward range succeeded. A paused jump from 3,499 ms to 111 s at byte 1,778,765 returned 403 despite 21,597 seconds of ticket lifetime. The player preserved epoch 1 but stayed at 3,499 ms after Resume for 60 seconds. The earlier probe sessions on this film completed. They did not exercise the paused seek. |

For Agent 327, elapsed time from seek request to the callback's first_pull_us was 70.5 / 78.8 / 23.1 / 17.2 ms. Media requests were 1 / 1 / 0 / 1. Sintel took 231.3 ms. The later engine acknowledgement was 253.1 ms. These few live samples do not support percentiles. The 150 s Caminandes trial took 1,742 ms from trace start to first pull. Excluding the first 3.5 and final 0.6 seconds, it averaged 23.16 MiB total working set and 6.99 MiB private commit at 2.17% of one core (about 21.7 CPU-ms/audio-second). This device mode does not draw a Slint window. Do not equate it with full UI memory. Live extended endurance, the user's anonymized selections and consistent service availability remain UNVERIFIED.

### Follow-up paused recovery

The paused refusal revealed a deadlock in the initial change. The active ring was already full. Marking a preserved epoch as a newly prepared paused seek caused Resume to wait for fresh PCM before enabling consumption. The producer waited for free space. The fix keeps the previous playback epoch and uses the pause flag alone, so Resume releases consumption immediately. A truly committed paused seek still waits for its new PCM. A regression test checks both paths without a producer push.

A Windows loopback origin serving only the generated indexed tone returned 403 on the 160 s seek while playback was paused. The packaged 4dab532 player stalled at 2,099 ms in the nine-second trial. The locally corrected binary preserved 2,109 ms and advanced to 4,571 ms after Resume. Both received one refusal with zero subsequent requests. No actual denied ticket was retried.

## Synthetic validation and performance

The Windows suite at 4dab532 passed the earlier E5/E7 replay cases, denied-target preservation with no false landing, refusal at the next unavailable byte, representative AAC layouts, WebM front and tail Cues, corruption tests, privacy, opt-out, cancellation and a 240.744 s paced no-store playback. Ten ranges supplied 2,199,963 bytes with zero retries. All nine forward responses were ready on demand. Cancellation over 125 samples took 7.91 / 15.43 / 19.21 ms at p50/p95/p99. The first instant job missed a predicted prefix once and did a 65,536-byte foreground transfer. The [unchanged artifact rerun](https://github.com/anurag-05-cmd/sondle/actions/runs/50345004146/attempts/2) passed all six manual and six near-end transitions. A slow startup can suppress speculative work. The log did not capture enough data to prove the cause of that miss. No assertion or latency limit was relaxed.

The new transport tests exercise the signed-ticket-equivalent 16 KiB prefix, the exact 1,064,960 boundary, a refusal with a completed contiguous forward response, cacheable and no-store policies, a changed Last-Modified, a malformed reply, rate limiting and exactly one successful target transfer. The pause test checks that the consumer can resume even when the producer cannot push. On the local Windows GNU toolchain 100 tests passed, three were ignored and library Clippy passed. The catalogue subset emits upstream unused-code and lifetime warnings. The Windows normal dependency graph had 355 distinct package names for the full app and 87 for the probes. Neither had a JS engine. The probe had no RustyPipe, Slint, Symphonia, Opus or CPAL dependency. Existing CI uses separate test tooling for cloud checks, packaging and fixtures. Neither Rust executable invokes that tooling.

All table times are milliseconds at p50 / p95 / p99 to a software consumer, 100 cold processes per layout. The generated loopback fixture has 22–38 ms injected delay and 1 MiB/s transfer bandwidth. CPU is process milliseconds per audio-second for accelerated playback. Divide by ten for equivalent percent of a logical core at normal speed. The same benchmark script ran for [E6](https://github.com/anurag-05-cmd/sondle/actions/runs/50289370214) and [E9](https://github.com/anurag-05-cmd/sondle/actions/runs/50303663314). Their archived measurements match the published executable hashes, but runner load and hardware vary. Stable and E4 ran alongside the final candidate.

| Layout | Build | Startup | Prepared | Uncached seek | Repeat seek | CPU |
| --- | --- | --- | --- | --- | --- | --- |
| aac | v0.2.4 | 102.80 / 109.76 / 111.33 | 2.82 / 5.27 / 13.45 | 96.57 / 103.91 / 103.97 | 0.46 / 0.67 / 0.75 | 2.36 |
| aac | E4 | 101.93 / 110.98 / 121.98 | 0.93 / 1.13 / 1.41 | 97.02 / 104.58 / 104.92 | 0.26 / 0.39 / 0.51 | 1.71 |
| aac | E6 | 100.51 / 108.69 / 110.80 | 0.67 / 0.74 / 1.94 | 96.72 / 104.53 / 106.57 | 0.20 / 0.26 / 0.36 | 1.22 |
| aac | E9 | 101.39 / 109.27 / 123.99 | 0.93 / 1.02 / 1.31 | 97.36 / 104.62 / 105.07 | 0.23 / 0.29 / 0.32 | 2.28 |
| aac | 34ef686 | 102.45 / 110.34 / 111.42 | 1.04 / 1.28 / 1.47 | 97.32 / 104.62 / 105.13 | 0.24 / 0.30 / 0.38 | 2.45 |
| opus | v0.2.4 | 101.02 / 108.79 / 110.42 | 2.82 / 3.73 / 4.67 | 110.08 / 124.19 / 126.29 | 18.14 / 22.34 / 22.77 | 274.91 |
| opus | E4 | 99.86 / 107.13 / 112.04 | 0.47 / 0.52 / 0.58 | 97.02 / 104.38 / 105.43 | 0.51 / 0.63 / 1.67 | 4.77 |
| opus | E6 | 100.53 / 108.30 / 110.84 | 0.50 / 0.56 / 0.68 | 96.97 / 104.67 / 105.05 | 0.56 / 0.78 / 1.25 | 4.86 |
| opus | E9 | 100.30 / 108.13 / 109.21 | 0.50 / 0.57 / 0.67 | 97.07 / 104.73 / 105.80 | 0.55 / 0.72 / 1.10 | 4.77 |
| opus | 34ef686 | 99.73 / 107.22 / 108.10 | 0.50 / 0.60 / 1.07 | 97.21 / 104.74 / 105.62 | 0.56 / 0.71 / 0.94 | 4.77 |
| opus-tail | v0.2.4 | 103.08 / 110.98 / 194.83 | 3.26 / 27.68 / 58.90 | 151.88 / 171.95 / 178.08 | 29.61 / 34.86 / 38.46 | 405.56 |
| opus-tail | E4 | 101.27 / 109.23 / 111.97 | 0.64 / 0.81 / 0.88 | 130.40 / 145.52 / 146.15 | 0.98 / 1.22 / 1.36 | 8.07 |
| opus-tail | E6 | 100.91 / 109.39 / 112.97 | 0.65 / 0.95 / 1.01 | 130.15 / 145.90 / 146.82 | 1.02 / 1.33 / 3.83 | 8.16 |
| opus-tail | E9 | 100.24 / 108.54 / 188.36 | 0.55 / 0.72 / 0.76 | 130.55 / 145.93 / 193.57 | 0.80 / 0.94 / 1.27 | 6.77 |
| opus-tail | 34ef686 | 101.30 / 109.06 / 109.92 | 0.65 / 0.81 / 0.98 | 130.37 / 145.87 / 146.54 | 1.01 / 1.18 / 1.25 | 8.33 |

For 34ef686 AAC the median transfer took 96.734 ms, with 0.406 ms from range readiness to software pull. The synthetic full runs reported zero underruns. Core equivalents were 0.245% AAC, 0.477% Opus and 0.833% tail-Cues Opus. The candidate does not consistently beat E6 or E9 on CPU. The Windows idle check sampled 36.64 MiB total working set, 9.02 MiB private commit, 7.19 MiB private working set and 0.105% of one core. Tree working set and commit were identical to the player in that sample. The separate five-second headless AAC measurement peaked at 12.63 MiB total and tree working set, 4.54 MiB private and tree commit and 2.90 MiB private working set. These short observations cannot establish long-term stability.

## Corrected Windows build 34ef686

[Source](https://github.com/anurag-05-cmd/sondle/commit/34ef686700f75c0c80d4bae51717f533bb4d7b79c5aa8125e3aef30489e7b729) • [Windows CI](https://github.com/anurag-05-cmd/sondle/actions/runs/50347968315) • [test package](https://github.com/anurag-05-cmd/sondle/actions/runs/50347968315/artifacts/17249827648)

The early EXE, packaged EXE and portable ZIP's embedded EXE all have SHA-256 `cac42176872a23f9ba9d61f7675da8059902bec01cdd5f4129f86a29665ad926`. The portable ZIP hashes to `8d2a8a70d7e36ad11102550f38a389b72e2a2e98c4d55125e3e6a178602dbb7e`. The production EXE passed the same simulated paused-refusal test on the Windows render device. It held the original epoch at 2,121 ms, resumed through 4,572 ms and sent no request after refusal.

**Live GUI.** The native Slint window opened Agent 327 from an explicit queue entry with a fresh experimental profile. The window received keyboard Play, Pause, Resume, Right, Left and Right. Eight 206s delivered 1,851,392 bytes. The range at 1,064,960 succeeded. Pause lasted 1.566 seconds. Three cached seek requests reached their first consumer callback in 17.89, 21.72 and 9.40 ms with matching epochs 2, 3 and 4. The first target was 81,239 ms and the first sample stamp was 81,259 ms. The last confirmed position was 95,256 ms before close. The Windows session peaked at 0.0198. Mean steady UI working set was 46.21 MiB, private commit 14.28 MiB and CPU 1.99% of one logical core. These readings cover the player process. Live private working set and aggregate tree memory were not separately measured. The GUI run did not test catalogue search or an existing personal profile.

**Live playback with the packaged queue and device.** The following are separate trials of 34ef686 with isolated profiles. A positive Windows session peak and consumer timestamps establish rendered playback. Script exit alone cannot establish a successful seek.

| Workload | Result |
| --- | --- |
| Caminandes 3 | PASS. All 2,430,993 bytes arrived over 11 HTTP 206 responses, including byte 1,064,960. First pull at 618 ms. Natural completion at 150,140 ms. No sink starvation event. The final counter reported one underrun, so zero underruns is unverified. |
| Sprite Fright | FAIL for access, PASS for paused recovery. After two 206 responses the 111 s jump to byte 1,779,192 returned 403 with 21,597 seconds left on the ticket. The app saved a seek_failed report and stayed at 3,099 ms in epoch 1 while paused. It consumed original audio through 6,599 ms on resume. No new request, false landing or skip occurred. |
| Glass Half → Caminandes 2 | PASS. Four 206 responses. Manual Next changed the selection, with final PCM at 3,809 and 3,499 ms. |
| Sintel → Tears of Steel | FAIL for access. The same target and byte offset that worked earlier now returned HTTP 403. The active epoch progressed from 3,699 to 5,711 ms before the test stopped. Tears of Steel had a verified 16 KiB prefix only in this trial. No natural transition was established in this trial. |
| Sintel trailer → Caminandes 1 | The trailer played through 3,699 ms before manual Next. The second resolver response was HTTP 200 but preparation failed. No playable prefix or PCM was established for that selection. The specific provider decision is UNVERIFIED. No second attempt. |
| Tears of Steel teaser → Tears of Steel | PASS. The teaser reached natural end at 39,915 ms. The next recording reached 4,889 ms. Six 206s and two consumer epochs. There was a gap of about 194 ms from queue_natural to the next first pull. |
| Cosmos Laundromat | PASS. Immediate forward seek to 110 s, pause/resume, back to 10 s, repeat to 110 s, then 22 → 34 → 43 s scrub. Requests 1 / 1 / 0 / 1. Callback latencies 48.48 / 19.07 / 12.13 / 40.45 ms. First PCM positions 110,010 / 10,010 / 110,020 / 43,020 ms in epochs 2–5. Each continued for over a second. |

Eight fresh Windows sessions exercised eleven distinct selections. Ten produced PCM. Two of those ten subsequently refused specific ranges. The eleventh selection failed to open. This is a partial live result, with no claim of ten complete recordings. Two manual and natural transition examples also show the effect of preparation. Glass Half → Caminandes 2 reused the prefix and took 7.7 ms to first pull after selection. The unprepared natural transition above took longer. Production startup is variable and the warm-start targets are not established.

The [final CI run](https://github.com/anurag-05-cmd/sondle/actions/runs/50347968315) completed with 19 jobs successful. The separate comprehensive visual suite and stable package were skipped. The Windows checks included compilation, Clippy, dependency checks, queue continuity, pointer and keyboard controls, fault injection, privacy, cache and epoch checks, latency, memory and installer validation. The 125 cancellation samples took 7.24 / 15.15 / 16.07 ms at p50/p95/p99. The [assembled evidence](https://github.com/anurag-05-cmd/sondle/actions/runs/50347968315/artifacts/17250466769) is a time-limited Actions artifact, not a published release.

### Reproduction and limits

Use [the Windows probe instructions](CI-V2-PROBES.md) for compressed data. For normal use choose Settings → Playback diagnostics → Export latest report. Reports are local under `%LOCALAPPDATA%\SondleAudioV2\diagnostics`. Do not share a library, account data or ticket. On a refusal stop testing that recording. The desktop and probe use native Rust media code. The test controller measured process memory and the Windows per-process render session without modifying the system sound settings. Each queue-device-probe session used 2% application volume and a disposable profile.

To reproduce the successful Cosmos workload on other authorized material over 120 seconds long, run the following in a disposable test profile. Substitute an authorized video ID, never a URL. Stop if access is unavailable. The position assertions abort a trial if the target was not reached.

```powershell
$env:SONDLE_PLAYBACK_TRACE = '1'
.\Sondle-Audio-V2-Experimental.exe queue-device-probe 'ready,seek=110000,ready,2300,past=111000,pause,paused,650,resume,ready,seek=10000,ready,2100,past=11000,seek=110000,ready,2200,past=111000,seek=22000,seek=34000,seek=43000,ready,2200,past=44000' 'yt:AUTHORIZED_ID'
Remove-Item Env:SONDLE_PLAYBACK_TRACE
```

Observe range_headers, range_ready, target_ms, prepared_epoch, consumed_epoch and consumed_us. A rejected seek should have seek_preserved_ms and preserved_epoch instead of a new landing. A completed queue script or HTTP 200 from the resolver alone is insufficient. All provider tests used public open-film material including [Agent 327](https://www.youtube.com/watch?v=mN0zPOpADL4), [Caminandes 3](https://www.youtube.com/watch?v=SkVqJ1SGeL0), [Sprite Fright](https://studio.blender.org/projects/sprite-fright/pages/about/) and [Glass Half](https://www.youtube.com/watch?v=trRTiB6WTu4). Credit belongs to the original filmmakers and Blender Foundation. No media was redistributed.

The investigation did not establish a way to make the CDN authorize a refused range. The corrected app can drain permitted bytes but still stops at an unavailable boundary. Long unattended playback, consistent live performance and the provider's precise authorization decision remain UNVERIFIED. No public prerelease was issued.
