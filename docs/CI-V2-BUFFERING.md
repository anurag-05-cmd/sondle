# Signed streaming and Windows output after Experimental 10

Candidate [1a421f6](https://github.com/anurag-05-cmd/sondle/commit/1a421f66eefe5e77e8ee705855a333b81b2e4a2d3b58d812d11aea8640616911) · [Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/50362779128) · [V10 reference](https://github.com/anurag-05-cmd/sondle/actions/runs/50347968315)

## Reproduction before changes

Five V10 reports from one process contained 2,432 unique event tuples. All were triggered by repeated starvation. The 41 partial responses and two redirects contained no HTTP 403. Nine producer observations of starvation included six where one or two blocks had already been queued again. A queue depth read on the producer can lag the callback.

* Operation 158 spent 360 ms in resolution and 2,340 ms on the 16 KiB prefix, including a redirect. Output followed about 28 ms later. The 256 KiB follow-up took 1,141 ms against 562 ms of estimated remaining data. The first body arrived at about 3,276 ms, but the decoder waited from 3,397 to 3,843 ms for full validation. Operations 100 and 148 also waited for their follow-ups. The reports do not establish why the CDN took so long to respond.
* Operations 37 and 89 each fetched metadata, then a second noncontiguous range inside the same fragment. Operation 49 needed a further 754 ms to fetch a hole. In operation 5 only 3,271 bytes remained after jumping inside a 64 KiB response.
* Several cached jumps starved without any network request. In a separate V10 Windows reproduction on Cosmos Laundromat, four underruns lost 1,660 frames. The first three lost 415 frames each. At 44.1 to 48 kHz the initial 512 source frames yield about 545 output frames after filter delay. A 960-frame callback can exhaust that batch before the producer runs again.

## Changes and limits

* Size a foreground signed prefix for about two seconds plus 8 KiB of container data, bounded to 16–48 KiB. Keep background preparation at 16 KiB. Select 32, 64, 128 or 256 KiB for the one sequential transfer based on remaining compressed lead and observed throughput. When the preceding rate puts a full transfer below half the remaining lead, a verified stream with at least two seconds of lead can return to 256 KiB. Recent latency and throughput drive the existing 4–12 second refill watermark. Count consecutive cached pages beyond the pending range. The delivery unit remains a complete verified range. No partial body is exposed on short reads or validator failure.
* For a jump at least 1.5 seconds into a validated SIDX fragment up to 224 KiB, stage the fragment plus 32 KiB of runway, capped at 256 KiB, the next cached span and EOF. Protect its metadata page in the existing 5 MiB pool. The media parser still locates samples and checks timestamps. No bitrate interpolation or predicted ticket fetches. Short lead allows replenishment at the first confirmed pull instead of waiting 180 ms.
* Decode a short contiguous batch for the device, validate seek PCM before invalidation and publish up to three blocks before enabling consumption. For the initial staged seek batch the producer can use spare capacity behind stale blocks. The callback still owns disposal and is the only source of playback progress. Preserve the existing software-consumer frame cadence. Keep a maximum of two idle connections per host for 90 seconds, initialize the pooled media client during existing online visitor warmup and preheat a verified successor from its prefix within four seconds of the end.
* The local recorder now includes scheduler waits, resolver headers and response time, per-hop headers, redirect elapsed time, first body, body and total range time, cache lookup, decoder preparation, seek priming, submitted frames and starved epoch. First body means the first payload chunk delivered by Reqwest. It includes redirects and does not measure wire-level first byte. Use the value of `first_pull_us` on a matching consumed epoch for callback latency. The producer can emit `output_pull` appreciably later.

## Reproduce

Use Settings → Playback diagnostics → Export latest report after a failure. Ordinary launches keep automatic reporting enabled by default. Local files are under `%LOCALAPPDATA%\SondleAudioV2\diagnostics`. The recorder holds at most 1,536 recent events for 60 seconds, 10 files and 2 MiB in total. No report is uploaded by the application.

For the paired seek run, use the same authorized recording longer than 145 seconds on the same output device in disposable experimental profiles. The completed comparison used the [Blender open film Cosmos Laundromat](https://www.youtube.com/watch?v=Y-rmzh0PI3c) with the production provider and a 2% player setting. Stop on access refusal. Trace output is optional for normal playback.

```powershell
$env:SONDLE_PLAYBACK_TRACE = '1'
$targets = @(28319,59094,24100,143577) + (@(28319,59094,143577,24100) * 5)
$steps = @('ready,1600') + @($targets | ForEach-Object { "seek=$_,ready,750" }) + @('past=24500')
.\Sondle-Audio-V2-Experimental.exe queue-device-probe ($steps -join ',') 'yt:AUTHORIZED_ID'
Remove-Item Env:SONDLE_PLAYBACK_TRACE
```

## Intermediate live build and denial

[10bd86a](https://github.com/anurag-05-cmd/sondle/actions/runs/50360715004) passed all 19 applicable CI jobs. SHA-256 of both EXEs was `19f2d9f38bf9e156fd57c6db24a90cf17491113d160ef924a42c4d8d61a51020`.

* On Cosmos it completed 24 seeks with eight ranges, 1,017,521 verified bytes and zero reported starvation. The first two staged responses were 194,532 and 194,302 bytes. Returning to 24.1 seconds required zero transfers. Cached p50/p95 was 19.71/25.58 ms, with one 30.34 ms outlier. Prepared PCM sometimes sat behind stale capacity for about 17 ms. The follow-up uses already available ring slots for this batch.
* On Caminandes 3, all 2,430,993 bytes played to 150.14 seconds. No starvation was observed mid-track, but 37 requests were needed. The 16 KiB decoder read from 64 KiB left 2,981 ms of headroom, just below the step to a larger range. This motivated the throughput rule above and a regression test at 131,892 bps.
* V10 completed another 24-seek trial on Agent 327 with four underruns. The intermediate build received six 206 responses and then a 403 on bytes 2,263,664–2,457,896 at 143.577 seconds. It preserved the existing epoch at 24.849 seconds, made zero subsequent media requests and stopped at 25.831 seconds with a provider failure. The local seek report included the new timing fields and passed a check for URLs, access headers and recording ID. The reason for the refusal is unknown. This selection was excluded from all further runs, including the final build. A successful earlier session provides no guarantee of authorization in another session.

## Final Windows measurements

Both runs used release-mode x64 Slint binaries. Candidate SHA-256 `5310150b80aa1547098aeaff445118b2ef37ceec9c407ec15f0f797b8db917d0`. Published V10 SHA-256 `cac42176872a23f9ba9d61f7675da8059902bec01cdd5f4129f86a29665ad926`. Each session used a clean isolated profile. The tests enabled structured stderr tracing, monitored Windows audio-session peak by process, and checked first-consumed PCM epoch and position. They did not measure acoustic speaker latency. Device probe mode drives the same production provider, decoder and CPAL device without creating the Slint window. Network conditions and provider sessions vary. Times are milliseconds, with nearest-rank quantiles.

### Matched live Cosmos sequence

| Measurement | V10 | Final |
|---|---:|---:|
| Startup dispatch to first callback | 545.3 | 574.3 |
| Time to resolver completion | 480.3 | 492.9 |
| Initial media range | 54.9 | 72.0 |
| 28.319 s seek | 35.10 (2 requests) | 43.70 (1) |
| 59.094 s seek | 62.35 (2) | 34.89 (1) |
| 24.100 s return | 69.14 (1) | 8.33 (0) |
| 143.577 s seek | 64.09 (1) | 92.15 (1) |
| Cached seeks, p50 / p95 | 11.23 / 21.35 (20) | 5.84 / 9.78 (21) |
| All 24 seeks, matched epochs and landings | 24 | 24 |
| In-track starvation events / frames | 4 / 1,660 | 0 / 0 |
| Media responses / verified bytes | 12 / 1,459,840 | 8 / 1,476,273 |
| Mean working set, MiB / one-core CPU | 22.64 / 1.07% | 22.91 / 3.95% |

The final callback timestamps were within 20 ms after the target, consistent with consuming part of the first block. All requested landing values matched. The three uncached responses took 35.13, 25.18 and 86.53 ms. The remainder to first pull was 8.57, 9.71 and 5.62 ms respectively. The longest cached jump took 9.98 ms. The larger contiguous ranges cost extra bytes. In particular one completed forward transfer at byte 519,501 was discarded when navigation changed and later requested again. Avoiding re-admission of unrelated replies preserves the V10 failure boundary. Fewer requests did not guarantee faster individual seeks. CPU sampling for a short, heavily traced seek loop is noisy and the observed increase warrants retesting.

### Other live sessions

Eight fresh launches across six distinct open-film selections produced 56 successful partial responses and two 403s. Six sessions completed their scripts. Across all eight starts, dispatch to first consumed PCM was 550.81 / 721.24 ms p50/p95, including the two whose later jump failed. With this sample p95 is the maximum. The provider and endpoint were real. These launches do not sample the multi-second redirects in the user reports. The traces show 30 matching successful seeks, including 25 cache hits, two access refusals and two superseded commands. No in-track `sink_starved` was observed. The two failed scripts remain failures.

* **Full recording.** Caminandes 3 completed at 150.140 seconds with 11 requests, 2,430,993 verified bytes and no read-ahead waits on the final build. It crossed 1 and 2 MiB. V10 completed the same length and bytes in 11 requests. Both reported a single underrun at drain, without a mid-track starvation marker. The counter alone cannot distinguish final callback padding from an audible gap. Startup was 618.3 ms on V10 and 721.2 ms on the candidate. Mean device-probe working set was 23.08 vs 22.37 MiB, private commit 6.99 vs 7.09 MiB and one-core CPU 1.82% vs 2.30%.
* **Slint GUI.** Glass Half played for a 95-second window with keyboard play, pause, resume and three seeks. The process audio session had nonzero signal in both trials. V10 and the final build respectively measured 601.9 vs 506.6 ms startup, 15.03 vs 5.62 ms median cached seek and 45.05 vs 45.18 MiB average working set. Private commit averaged 13.81 vs 13.98 MiB. CPU averaged 2.53% vs 2.28% of one core. Samples omit the first 3.5 and last 0.6 seconds.
* **Repeated input.** A separate Glass Half session reached 28.319 seconds, paused and resumed. Three seek commands to 22, 34 and 43 seconds arrived within 4 microseconds. Only 43 seconds committed and rendered. A backward jump to 24.1 seconds continued to 26.009 seconds. All three completed callbacks were within 20 ms of target.
* **Queue.** Glass Half to Caminandes 2 used a prepared prefix. The switch took 15.31 ms from command to first pull vs 7.72 ms in the earlier V10 test. In the teaser to Tears of Steel run, the first item finished at 39.915 seconds. The decoder was ready before the boundary, the callback took epoch 2 with 2,352 prefix frames and playback continued through 5.084 seconds on the second item. The warm background resolution took 124.5 ms. V10's earlier run had no prepared successor and measured 193.6 ms from natural completion to next pull. This difference cannot be attributed solely to preheating. Equivalent warm unprepared startup on the final live build is unverified.
* **Refusals.** In independent sessions an immediate 110-second seek on Cosmos and on Caminandes 3 encountered a 403 on a 64 KiB range starting at byte 1,779,252 and 1,778,788 respectively. Both requests were issued before the first callback while the initial follow-up was in flight. The initial 206 responses completed. Both preserved epoch 1, showed consumption to 2.299 seconds before the script stopped, emitted a local seek report and made zero later requests. Neither target was acknowledged. The earlier V10 Cosmos script reached 110 seconds. The final candidate also reached 143.577 seconds on Cosmos in the separate delayed sequence. This timing correlation does not establish a cause. No denied recording was retried or worked around. Live access beyond the initial prefix remains unreliable.

### Controlled Windows tests

* Direct HTTP AAC with 180–260 ms header delay and 20 ms per 8 KiB, same synthetic bytes and device. V10 took 756.58 / 500.79 ms for forward and backward jumps, final 665.46 / 481.05 ms. Both had zero in-track starvation, 11 responses and 1,205,105 verified bytes. This direct path uses ETags. Signed Last-Modified sizing is covered separately in Rust and the live runs.
* An artificial 403 during a paused 160-second jump kept 2.099 seconds, resumed to 4.549 seconds and issued no further request. No false success event was emitted.
* [Windows validation](https://github.com/anurag-05-cmd/sondle/actions/runs/50362779128) finished successfully. All 19 applicable jobs passed. Visual suite and stable packaging skipped. Engine tests passed 56 library, 47 binary, one integration and the separately enabled signed replay. 116 desktop tests passed. The generated 240.74-second no-store playback consumed 2,199,963 bytes in 10 validated requests with no retries. CI's live-provider and speaker checks remain unverified. Windows live results above were measured separately.
* CI idle mean total and process-tree working set were both 36.60 MiB. Private working set was 7.13 MiB and private commit 8.91 MiB. Idle CPU measured 0.1045% of one core. Active local measurements above cover the playback process. Active private working set and total tree memory were not independently sampled locally.

### Synthetic timing comparison

Software consumer, milliseconds p50 / p95 / p99 with 100 repeated and uncached seeks per layout. Different hosted runners introduce CPU variance. These direct HTTP results do not measure the signed range policy or real callback scheduling. Some Opus measurements worsened. No codec changes were made.

| Layout | Build | Startup | Prepared | Uncached seek | Repeated seek | CPU ms/audio s |
|---|---|---|---|---|---|---:|
| aac | V10 | 102.45 / 110.34 / 111.42 | 1.04 / 1.28 / 1.47 | 97.32 / 104.62 / 105.13 | 0.24 / 0.30 / 0.38 | 2.45 |
| opus-tail | V10 | 101.30 / 109.06 / 109.92 | 0.65 / 0.81 / 0.98 | 130.37 / 145.87 / 146.54 | 1.01 / 1.18 / 1.25 | 8.33 |
| opus | V10 | 99.73 / 107.22 / 108.10 | 0.50 / 0.60 / 1.07 | 97.21 / 104.74 / 105.62 | 0.56 / 0.71 / 0.94 | 4.77 |
| aac | Final | 100.28 / 108.18 / 108.99 | 0.79 / 0.93 / 1.13 | 97.26 / 104.54 / 105.14 | 0.32 / 0.38 / 0.41 | 1.71 |
| opus-tail | Final | 101.68 / 109.60 / 110.32 | 0.70 / 0.81 / 0.92 | 130.75 / 146.01 / 147.21 | 1.10 / 1.25 / 1.31 | 9.11 |
| opus | Final | 101.95 / 109.49 / 111.42 | 0.66 / 0.84 / 0.88 | 98.30 / 105.75 / 107.11 | 1.01 / 1.22 / 1.46 | 8.42 |

The [validated Windows artifact](https://github.com/anurag-05-cmd/sondle/actions/runs/50362779128/artifacts/17257955133) includes the executable, installer, archive and CI data. The early player, packaged executable and portable ZIP entry were hash-identical. This is an experimental candidate. Stable distribution, profiles and update manifests remain unchanged.

## Experimental 11 release diagnostic

An additional production-path Windows run on the exact packaged build reproduced the near-minute interruption after the eight sessions above. The independent session used a fresh isolated profile and the Blender open film Glass Half. It failed the sustained playback check. Across all nine live sessions, six scripts completed and three encountered access refusals.

* At startup, HTTP 206 delivered a 40 KiB prefix. Pause and resume worked. The three completed seeks landed at 28.319, 43.000 and 24.100 seconds. Requests at 22 and 34 seconds were superseded by the 43-second request. Matched callback times from the three commands were 38.168, 5.315 and 79.051 ms.
* Eight HTTP 206 responses delivered 1,026,073 verified bytes. A sequential read-ahead for bytes 1,049,320–1,311,463 received HTTP 403 at 43.333 seconds of process time. The earlier 206 for bytes 787,176–1,049,319 had already crossed the 1 MiB offset. The latest recorded ticket lifetime was 21,590 seconds at the preceding seek.
* The active epoch continued for about two more wall-clock seconds. The player recorded a decoder packet failure, transport failure and provider failure. The last confirmed PCM position was 58.499 seconds and the last decoded position was 58.604 seconds. No subsequent media request, in-track starvation marker or natural advance occurred. The later stop command was test cleanup.
* The automatic local `playback_failed` report contained 725 events and captured the 403 before the downstream failure. It was checked locally for URLs, authorization headers, cookies and the recording ID. No raw report is published.

The refused response is confirmed. The server's authorization decision remains unexplained. Earlier playback of the same film passed this position. Neither a universal byte limit nor a particular resolver or header defect follows from this evidence. This build remains experimental.
