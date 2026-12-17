# Sondle 0.2.4 Windows playback validation

[Historical comparison](https://github.com/anurag-05-cmd/sondle/actions/runs/50091159295) · [Original incremental probe](INNERTUBE-PERFORMANCE.md)

## Reproduction

The historical Windows job verified release executable SHA-256 values before running. It used the real GUI queue with the software mixer and a fresh process per random destination. Each run served identical generated 190-second audio over local HTTP with a strong ETag, 60 ms response delay and a 1 MiB/s limit. The sequence jumped from the beginning to a late timestamp, back near the start and then back to the original target. These observations exclude provider resolution, device startup and speaker latency. Entries show p50 / nearest-rank p95 in milliseconds to PCM submission. At these small sample sizes p95 is the maximum.

| Release and layout | Startup | Distant cold seek | Repeat seek | Cold requests |
| --- | ---: | ---: | ---: | ---: |
| 0.1.1 AAC | 130 / 158 | 5041 / 5424 | 126.57 / 127.40 | 40 / 43 |
| 0.2.2 AAC | 133 / 480 | 5046 / 5419 | 0.24 / 0.35 | 40 / 43 |
| 0.2.3 AAC | 132 / 133 | 5048 / 5430 | 0.24 / 0.28 | 40 / 43 |
| 0.2.3 Opus, front cues | 209 / 210 | 146 / 147 | 19.21 / 20.25 | 1 / 1 |
| 0.2.3 Opus, tail cues | 271 / 304 | 146 / 146 | 19.49 / 19.93 | 1 / 1 |
| 0.2.4 AAC | 133.13 / 143.44 | 126.76 / 253.78 | 0.49 / 0.55 | 1 / 2 |
| 0.2.4 Opus, front cues | 141.04 / 143.51 | 134.80 / 142.00 | 7.83 / 19.45 | 1 / 1 |
| 0.2.4 Opus, tail cues | 141.03 / 143.73 | 197.11 / 205.06 | 7.97 / 18.77 | 2 / 2 |

Five samples per historical layout and ten per candidate layout. All candidate starts took one 64 KiB request. Cold bytes at p50 / p95 were 65,536 / 131,072 for AAC, 65,536 / 65,536 for front cues and 66,305 / 66,305 for tail cues. All candidate repeat seeks used zero requests. No latency trials failed in any candidate layout. AAC start time was effectively unchanged. The deferred WebM index added about 51 ms to a first distant jump with tail cues.

## Actual Windows controls and PCM

[Candidate run](https://github.com/anurag-05-cmd/sondle/actions/runs/50095127757) · [Latency job](https://github.com/anurag-05-cmd/sondle/actions/runs/50095127757/job/154465743006)

The Windows job injected mouse events into the production Slint player with a separate native download probe running concurrently. The clock runs from the Slint callback through the first corresponding PCM in the software mixer. It excludes OS delivery before the callback and hardware output latency. Each layout below had one click and eight forward/backward drags. There were 26 background requests during each test. Prepared starts used a preloaded prefix and six samples per layout with zero additional requests.

| Audio | Click (ms) | Release to mixer (ms p50 / p95) | Requests per drag (p50 / p95) | Prepared (ms p50 / p95) |
| --- | ---: | ---: | ---: | ---: |
| AAC | 132.70 | 126.42 / 127.57 | 1 / 1 | 3.51 / 4.07 |
| Opus | 140.81 | 133.51 / 148.02 | 1 / 1 | 11.64 / 12.51 |

Prepared Opus with tail cues took 11.55 / 13.83 ms. A separate rapid scrub with 110 ms server delay landed in 179 ms for AAC and 185 ms for Opus. A representative AAC start began its first range at 1.29 ms and finished at 142.09 ms. Decoder initialization ran from 142.21 to 143.32 ms. First decode, submission and mixer consumption followed at 143.41, 143.45 and 143.53 ms.

## Findings and corrections

- The original progressive AAC optimization still worked at startup. All three historical versions required a single initial request. On a distant seek, Symphonia 0.5.5 read the MP4 segment index but still enumerated intervening fragments. A representative 174.901 s jump fetched 2,818,048 bytes before landing. The flush and PCM submission overhead was below 1 ms in this headless sample.
- The new path uses a bounded front-loaded sidx, checks timescale, reference boundaries, track and fragment decode time, then exposes the initialization metadata and selected suffix to the demuxer. The existing decoder, range validator, compressed cache and output remain in use. Unindexed streams or incompatible layouts can still require scanning. Header-only and out-of-range data are never counted as successful audio.
- WebM followed the SeekHead during opening, adding a second HTTP request for end-of-file cues. The initial demuxer now stops at playable audio. The first seek obtains the full index, which stays available for subsequent seeks. This trades a potential extra read on the first jump for faster startup.
- A [diagnostic run](https://github.com/anurag-05-cmd/sondle/actions/runs/50094662449) exposed a cached Opus seek that spent 61 ms waiting for the worker before entering the demuxer. Shorter Opus batches bound work between commands. The output queue holds six 40 ms blocks per previous 250 ms block. The user-facing timer starts at the native callback. The Windows test waits for the injected pointer's final position before releasing, then verifies the landed playback position.
- As in [OpenTune's buffering policy](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt#L490), startup work and steady buffering have separate budgets. Sondle keeps its existing 6 MiB compressed history with up to 128 prior spans and a single upcoming prefix. Pinned native seek reads are limited to 64 KiB, while steady transfers retain 256 KiB. Background resolution leaves one lane available. Superseded reads interrupt transient retry waits.
- The fixture isolates container and sink work. It does not reproduce live resolver contention, signed URL expiration, alternate selection, provider throttling or shared TLS scheduling. There was no basis to remove authorization checks, race multiple formats, discard seek rollback or replace the network runtime.

## Correctness and limits

- All six candidate jobs passed. The engine suite passed 86 tests with two ignored, and the desktop suite passed 108. The stress jobs included 250 complete accelerated playbacks, 1,000 additional backend seeks, 510 switches, paced playback, transient 503 recovery and queue preservation on refusal.
- With a 15 ms response delay and no bandwidth cap, complete accelerated stereo playback produced 190.037 s of AAC in 48 requests and 190.014 s of Opus in 33 requests without early termination. CPU time was 0.766 s for AAC and 71.797 s for Opus. The existing Rust Opus decoder remains expensive on this runner.
- Short Windows process-tree samples varied by workload. Idle averaged 43.95 MB and the library peaked at 69.30 MB. These runs do not establish a sub-20 MB steady state.
- [Live check on the exact Windows EXE](https://github.com/anurag-05-cmd/sondle/actions/runs/50099929197) measured 21 microseconds waiting for the resolver and reached a YouTube bot verification requirement at 243 ms. No ticket was issued. Live click-to-audio, live seek performance and physical device latency remain unverified.
