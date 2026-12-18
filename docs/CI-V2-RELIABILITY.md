# Audio V2 Experimental 4 validation

[Windows run 50259598914](https://github.com/anurag-05-cmd/sondle/actions/runs/50259598914) validated [commit 51103dea](https://github.com/anurag-05-cmd/sondle/commit/51103deac84e793bcd9cfcb26d15cf61ad802af6121c0992190172744f0fc42d).
The [experimental release](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-4) includes the exact EXE, portable ZIP, installer, provenance and raw results.
EXE SHA-256 `f0b59b275a21447830909a7d47cb0e86d31e96082e1cd52e8cc372ce74d4aefb`. The public EXE matches the ZIP entry and both measurement files.
Stable 0.2.4 and Experimental 2 (`c2937a6c`) were downloaded and checked by digest.

## What changed on a previously rejected layout

Each row uses a fresh player on the same 240.74 s generated AAC file. Its tfhd uses an explicit absolute base and trun supplies a relative offset. An independent local origin adds 20–30 ms delay and caps each response at 1 MiB/s. Timing ends at software consumption. These three observations per binary are individual trials.

| Build | Target s | Requests | Verified bytes | Time ms |
|---|---:|---:|---:|---:|
| 0.2.4 | 91 | 13 | 816,027 | 1151.24 |
| 0.2.4 | 120 | 17 | 1,080,603 | 1517.79 |
| 0.2.4 | 209 | 29 | 1,894,683 | 2651.20 |
| Exp 2 | 91 | 13 | 816,027 | 1153.22 |
| Exp 2 | 120 | 17 | 1,080,603 | 1527.13 |
| Exp 2 | 209 | 29 | 1,894,683 | 2647.00 |
| Exp 4 | 91 | 1 | 65,536 | 90.28 |
| Exp 4 | 120 | 1 | 65,536 | 94.26 |
| Exp 4 | 209 | 1 | 65,536 | 96.97 |

All 9 layout checks passed at 50%, 10%, 90% and a repeat of 50%. The last seek took at most 0.44 ms with zero requests. Counts include new requests before submission. A jump into an outstanding transfer can wait for it. The timestamp check uses the first consumed block and compares the generation with the prepared epoch. This is not a sample-by-sample comparison against a provider recording.

The earlier fixture covered relative addressing. The old validator also failed on generated prefixed, extended-size, long metadata and timing variants. The sparse view now preserves absolute addresses. Unsupported timing rolls back with a distinct event and retains the index for the next seek. The original live rejection field remains unknown.

## Read-ahead and intermittent failures

On the local Windows development host, four concurrent 71 s paced runs used the same relative-addressed AAC, 75–95 ms delay and 512 KiB/s. All passed the 61 s position and selection check. Seconds below are origin arrival times for the second request from launch. Only the local candidate was a debug build, so these timings illustrate the scheduling change.

| Player | Cache policy | Trace | Second request s | Requests in trial |
|---|---|---|---:|---:|
| Exp 2 | unspecified | on | 0.294 | 4 |
| Exp 2 | no-store | on | 7.142 | 10 |
| Development | no-store | on | 0.246 | 4 |
| Development | no-store | off | 0.247 | 4 |

The hosted candidate played 240.74 s in 241.03 s under no-store. It verified 2,199,963 bytes in 10 requests with 0 retries and 0 historical hits. All 9 follow-on responses were complete when demanded. The headless consumer runs synchronously, so readiness and wall time matter more than its underrun counter. Peak process commit and working set were 4.10 and 12.49 MiB. Tree peaks were 4.10 and 12.49 MiB.

The [initial validation run](https://github.com/anurag-05-cmd/sondle/actions/runs/50258214105) failed while parsing trace JSON in four jobs, including the final paced run. CI now captures stdout and stderr separately. Opt-in traces are written as complete lines and progress logging handles broken pipes. With the stderr read end closed before launch, the previous release timed out after four seconds with tracing off and exited with code 101 with tracing on. Both modes completed in the new build. This is distinct from launching with a working PowerShell terminal. No causal link to the reported one-minute stop was established.

Simulated denial stopped new requests, preserved queue selection and produced a local report with tracing off or on. A malformed target rolled back before a successful later jump. Automated checks cover report rotation, opt-out, numeric fields and leakage canaries. [Report instructions](AUDIO-V2-REPORT.md#how-to-share-a-failure-report) apply to normal desktop launches.

I also tested the downloaded Windows EXE with tracing unset, a fresh experimental profile, no-store and successful HTTP 206 responses. To reproduce this fault with the repository fixture, generate `dash("absolute")` from `ci/reliability.py`, change the size of its 31st moof to 4, and use `queue-probe ready,seek=61000,ready,failed` with another entry waiting in the queue. The decoder stopped at 66,863 ms with selection, history and next item intact. A 5,480-byte local report recorded `decoder_packet_failure`, the last consumer timestamp, `decoder_failure`, the release commit and the disabled trace flag. The query canary was absent. The damaged file is synthetic and was never committed.

## Typical indexed layouts

Timing in ms, p50 / p95 / p99 from 100 trials per cell. The loopback origin adds 22–38 ms and limits each transfer to 1 MiB/s. Startup excludes provider resolution. Prepared playback starts with a verified prefix. WebM cases use front and tail Cues. These files already worked in Experimental 2.

| Layout | Build | Startup | Prepared | Uncached seek | Cached seek | Cold ranges p95 |
|---|---|---|---|---|---|---:|
| aac | 0.2.4 | 101.94 / 109.59 / 110.71 | 2.78 / 3.68 / 7.66 | 96.43 / 103.94 / 104.78 | 0.43 / 0.67 / 1.06 | 1 |
| aac | Exp 2 | 102.00 / 109.42 / 110.30 | 2.65 / 3.58 / 5.79 | 96.57 / 103.97 / 104.56 | 0.45 / 0.62 / 2.35 | 1 |
| aac | Exp 4 | 101.38 / 109.02 / 110.22 | 0.94 / 1.11 / 1.30 | 97.25 / 104.68 / 104.96 | 0.25 / 0.33 / 0.37 | 1 |
| opus | 0.2.4 | 103.28 / 111.28 / 117.73 | 3.57 / 4.55 / 5.45 | 118.23 / 133.22 / 134.64 | 27.16 / 32.00 / 33.66 | 1 |
| opus | Exp 2 | 103.45 / 178.38 / 274.37 | 2.52 / 38.26 / 50.36 | 97.79 / 105.85 / 106.63 | 1.26 / 1.62 / 1.94 | 1 |
| opus | Exp 4 | 101.39 / 109.23 / 110.17 | 0.65 / 0.80 / 0.88 | 98.12 / 105.35 / 105.75 | 0.95 / 1.20 / 3.90 | 1 |
| opus-tail | 0.2.4 | 102.57 / 110.73 / 128.50 | 3.33 / 4.79 / 5.37 | 148.64 / 166.17 / 173.91 | 27.59 / 32.58 / 34.99 | 2 |
| opus-tail | Exp 2 | 102.10 / 109.18 / 110.35 | 2.34 / 4.49 / 5.68 | 130.08 / 144.78 / 146.07 | 1.15 / 1.39 / 1.42 | 2 |
| opus-tail | Exp 4 | 101.33 / 108.51 / 108.88 | 0.64 / 0.77 / 0.89 | 130.24 / 145.21 / 147.23 | 0.97 / 1.19 / 1.28 | 2 |

Single-request AAC median phases were 0.18 ms before requesting bytes, 96.68 ms to receive and verify them, and 0.37 ms from readiness to consumption. Independent medians need not sum to the median end-to-end time.

## Resource measurements

Accelerated process CPU covers decoding, HTTP and software consumption. Peak memory in MiB is from separate five-second paced samples.

| Layout | Build | CPU ms/audio s | One core % | Private commit | Private WS | Total WS | Tree commit | Tree WS |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| aac | 0.2.4 | 2.04 | 0.20 | 3.20 | 2.07 | 11.55 | 3.20 | 11.55 |
| aac | Exp 2 | 1.79 | 0.18 | 5.58 | 2.74 | 12.27 | 5.58 | 12.27 |
| aac | Exp 4 | 1.71 | 0.17 | 5.61 | 2.71 | 12.35 | 5.61 | 12.35 |
| opus | 0.2.4 | 404.86 | 40.49 | 3.01 | 1.89 | 11.38 | 3.01 | 11.38 |
| opus | Exp 2 | 8.51 | 0.85 | 5.99 | 2.31 | 11.84 | 5.99 | 11.84 |
| opus | Exp 4 | 8.25 | 0.82 | 6.11 | 2.31 | 11.94 | 6.11 | 11.94 |
| opus-tail | 0.2.4 | 411.11 | 41.11 | 2.98 | 1.87 | 11.40 | 2.98 | 11.40 |
| opus-tail | Exp 2 | 8.51 | 0.85 | 5.99 | 2.30 | 11.83 | 5.99 | 11.83 |
| opus-tail | Exp 4 | 8.07 | 0.81 | 6.11 | 2.32 | 11.96 | 6.11 | 11.96 |

Native desktop peaks in MiB. The tree includes the player. CPU is a percentage of host capacity. These short runs on different hosted machines cannot resolve tiny differences.

| Mode | Build | Private commit | Private WS | Total WS | Tree commit | Tree WS | CPU % |
|---|---|---:|---:|---:|---:|---:|---:|
| idle | Exp 2 | 9.14 | 7.29 | 36.67 | 9.14 | 36.67 | 0.026 |
| library | Exp 2 | 12.65 | 10.65 | 43.34 | 18.35 | 66.70 | 0.104 |
| smoke | Exp 2 | 4.20 | 2.53 | 17.62 | 4.20 | 17.62 | 0.191 |
| combined | Exp 2 | 4.18 | 2.93 | 15.10 | 4.18 | 15.10 | 0.131 |
| import | Exp 2 | 5.84 | 4.43 | 17.38 | 8.12 | 29.18 | 0.131 |
| idle | Exp 4 | 9.20 | 7.31 | 36.70 | 9.20 | 36.70 | 0.000 |
| library | Exp 4 | 11.62 | 9.66 | 42.33 | 16.21 | 64.17 | 0.104 |
| smoke | Exp 4 | 5.13 | 3.88 | 17.80 | 5.13 | 21.40 | 0.074 |
| combined | Exp 4 | 4.32 | 2.92 | 15.20 | 4.32 | 15.20 | 0.130 |
| import | Exp 4 | 8.62 | 6.66 | 19.64 | 8.62 | 19.64 | 0.651 |

Idle private working set rose by 0.02 MiB and combined private working set fell by 0.01 MiB. There was no measurable idle CPU increase in these samples. The library process tree still exceeded the 50 MiB goal at 64.17 MiB. The short import sample showed higher CPU and native private commit, so these results do not establish a general memory or CPU improvement.

The encoded page pool remains capped at 5 MiB. The recorder holds 1,536 entries (60 KiB of event payload on x64) for up to 60 seconds. Fault snapshots, staging ranges, index data, device buffers, TLS, heap slack, assets and thread stacks are separate costs.

## Windows regression coverage

The successful run passed 84 engine and 110 desktop tests. Two engine tests were ignored. The stress suite exercised 250 exact PCM completions, 1,000 seeks, 510 rapid switches, paused seeks, supersession, interrupted and refused transfers, offline playback and a temporary 503. During 68 s of paced AAC alongside rendering, measured tree commit growth was 4 KiB. Native pointer checks during downloads measured up to 128.41 ms from drag release to the software consumer over eight gestures per format. The [visual suite](https://github.com/anurag-05-cmd/sondle/actions/runs/50258214105/job/155010123130) passed on the same Slint inputs in the prior run and was skipped for the logging-only follow-up. The stable packaging job was excluded.

## Limits of the evidence

- **PASS** applies to the automated fixtures and Windows checks in the linked run. The software consumer measures playback position before speaker latency.
- **UNVERIFIED** for the reported intermittent one-minute failure, actual provider fragment metadata, tracing effects under live conditions, sustained hardware output and full manual UI parity. The supplied 204 successful HTTP 206 responses do not establish a universal delivery cutoff or a 403 cause.
- **SKIPPED** for live account requests. No live credentials or copyrighted provider media were used. Provider refusals and rate limits still stop requests.
