# Audio V2 release measurements

These are Windows x64 release binaries on controlled synthetic inputs. Each release includes checksums, the exact commit, run ID and JSON measurements. All times below are in milliseconds unless stated otherwise. Three numbers in a cell give p50/p95/p99. Software playback ends at the first matching consumer read. Provider resolution and physical output are excluded.

| Release | Commit | Actions | Wall s | Sum of jobs s | Player s | Restore s | Compile s | Cache post-step s |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [5](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-5) | [c78b54aa](https://github.com/anurag-05-cmd/sondle/commit/c78b54aa1843c6e3c7b4a28af7437dde58e6fa16ddce724550e057ba41e5440c) | [50286525150](https://github.com/anurag-05-cmd/sondle/actions/runs/50286525150) | 628 | 2508 | 295 | 37 | 229 | 0 |
| [6](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-6) | [852e8d37](https://github.com/anurag-05-cmd/sondle/commit/852e8d3773f469a170045201c6af03cc97aff479dce3369b046d7965c410c36f) | [50289370214](https://github.com/anurag-05-cmd/sondle/actions/runs/50289370214) | 626 | 2712 | 275 | 26 | 231 | 0 |
| [7](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-7) | [dc10dbd8](https://github.com/anurag-05-cmd/sondle/commit/dc10dbd8b8aa099c08cde6334d7764e2b98a070369c272301f4a673d4d98370b) | [50292310630](https://github.com/anurag-05-cmd/sondle/actions/runs/50292310630) | 657 | 2852 | 315 | 56 | 236 | 0 |
| [8](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-8) | [c11156d2](https://github.com/anurag-05-cmd/sondle/commit/c11156d2cadf9b9225bbaa4d0d3878247e9cc5701dd67b3f30cfe403b10cc3d9) | [50294189741](https://github.com/anurag-05-cmd/sondle/actions/runs/50294189741) | 657 | 3309 | 316 | 34 | 259 | 0 |

Only the final successful run of each phase is counted. Job totals include overlapping hosted jobs. They exclude the superseded builds. Cache step duration includes action overhead. No forced cache purge was performed.

## Playback and seek

Each cell uses 100 trials. The pinned stable and Experimental 4 rows come from the final comparison run. Each phase also repeated those baselines. Cold here means the first uncached distant jump. The local HTTP origin adds 22–38 ms jittered delay and limits transfer to 1 MiB/s. Request and byte counts run through submission. A pending range from an earlier operation can still add wait time even if no additional request starts. See comparison.json for every phase, byte distributions, transfer timing, full-file fingerprints and memory.

| Input | Build | Startup | Prepared | Cold seek | Repeat seek | Cold requests / bytes p50 | Repeat requests p99 | CPU ms/audio s | Underruns |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| aac | Stable | 103.18/110.81/111.52 | 3.38/4.93/11.64 | 96.70/104.73/105.42 | 0.56/0.86/4.17 | 1 / 65536 | 0 | 2.28 | — |
| aac | E4 | 104.33/171.87/282.52 | 1.06/1.62/1.92 | 97.61/105.48/114.71 | 0.32/0.46/0.78 | 1 / 65536 | 0 | 1.79 | 0 |
| aac | E5 | 101.25/109.05/109.93 | 0.93/1.18/1.26 | 97.23/104.67/105.30 | 0.25/0.34/0.43 | 1 / 65536 | 0 | 1.71 | 0 |
| aac | E6 | 100.51/108.69/110.80 | 0.67/0.73/1.94 | 96.72/104.53/106.57 | 0.20/0.26/0.36 | 1 / 65536 | 0 | 1.22 | 0 |
| aac | E7 | 100.97/109.25/111.29 | 0.72/0.77/2.06 | 97.33/104.45/105.73 | 0.24/0.31/2.63 | 1 / 65536 | 0 | 1.3 | 0 |
| aac | E8 | 102.59/110.97/111.88 | 1.11/1.51/1.56 | 98.02/104.95/105.66 | 0.32/0.41/0.49 | 1 / 65536 | 0 | 2.53 | 0 |
| opus | Stable | 102.56/109.92/110.90 | 3.46/5.75/8.17 | 113.50/125.88/127.08 | 19.56/23.61/24.57 | 1 / 65536 | 0 | 288.72 | — |
| opus | E4 | 100.22/108.69/112.13 | 0.53/0.59/0.89 | 97.20/104.89/105.87 | 0.60/0.73/0.84 | 1 / 65536 | 0 | 4.77 | 0 |
| opus | E5 | 102.65/110.27/110.93 | 0.68/0.84/0.88 | 98.28/105.88/106.77 | 1.01/1.27/1.50 | 1 / 65536 | 0 | 8.33 | 0 |
| opus | E6 | 100.53/108.30/110.84 | 0.50/0.56/0.68 | 96.97/104.67/105.05 | 0.56/0.78/1.25 | 1 / 65536 | 0 | 4.86 | 0 |
| opus | E7 | 101.11/114.83/135.68 | 0.54/0.58/0.72 | 97.71/105.46/106.67 | 0.77/0.87/1.07 | 1 / 65536 | 0 | 7.29 | 0 |
| opus | E8 | 101.40/109.00/109.58 | 0.53/0.60/0.66 | 97.89/105.16/106.25 | 0.63/0.80/0.94 | 1 / 65536 | 0 | 5.3 | 0 |
| opus-tail | Stable | 103.75/111.17/111.73 | 4.43/5.76/6.72 | 155.63/174.89/177.41 | 33.41/37.56/44.93 | 2 / 66861 | 0 | 453.21 | — |
| opus-tail | E4 | 102.22/109.61/110.33 | 0.67/0.85/1.13 | 130.73/145.59/146.20 | 0.91/1.11/1.55 | 2 / 66861 | 0 | 8.42 | 0 |
| opus-tail | E5 | 100.14/107.77/109.36 | 0.57/0.68/0.76 | 129.88/145.38/146.65 | 0.79/0.90/1.16 | 2 / 66861 | 0 | 7.2 | 0 |
| opus-tail | E6 | 100.91/109.39/112.97 | 0.65/0.94/1.01 | 130.15/145.90/146.81 | 1.02/1.33/3.83 | 2 / 66861 | 0 | 8.16 | 0 |
| opus-tail | E7 | 101.97/109.35/109.94 | 0.64/0.71/0.86 | 130.50/145.29/146.64 | 0.89/1.08/1.21 | 2 / 66861 | 0 | 7.64 | 0 |
| opus-tail | E8 | 102.46/109.88/112.04 | 0.68/0.80/0.91 | 130.76/145.52/146.91 | 0.93/1.06/1.08 | 2 / 66861 | 0 | 8.68 | 0 |

CPU covers accelerated decode and playback including process startup. Divide ms/audio s by 10 for percent of one core at real time. Individual measurements are noisy at Windows timer resolution.

| Release | Cancellation n=125 | Fresh / expired repeat requests | Paced seconds | Tree peak WS / commit MiB | Manual next n=6 | Near-end next n=6 |
| --- | --- | --- | --- | --- | --- | --- |
| 5 | 7.49/14.85/16.16 | 0 / 1 | 240.74 | 12.49 / 4.07 | — | — |
| 6 | 7.33/15.26/18.34 | 0 / 1 | 240.74 | 12.50 / 4.12 | 0.71/0.77/0.77 | 0.37/0.38/0.38 |
| 7 | 8.05/15.07/17.45 | 0 / 1 | 240.74 | 12.57 / 4.04 | 0.68/0.75/0.75 | 0.32/0.37/0.37 |
| 8 | 7.49/15.01/19.59 | 0 / 1 | 240.74 | 12.50 / 4.10 | 0.69/0.77/0.77 | 0.34/0.40/0.40 |

For stable v0.2.4, manual next was 127.93/129.25/129.25 ms. The unused prefix in the abandonment scenario cost 0 verified bytes.

For Experimental 4, manual next was 127.06/127.51/127.51 ms. The unused prefix in the abandonment scenario cost 0 verified bytes.

For Experimental 8, manual next was 0.69/0.77/0.77 ms. The unused prefix in the abandonment scenario cost 65536 verified bytes.

| 112 s jump | No preview ms | 420 ms hold, release to pull ms | Superseded targets, release to pull ms | New requests | All requested bytes after one hold |
| --- | --- | --- | --- | --- | --- |
| absolute | 128.78 | 0.67 | 0.62 | 1/0/0 | 393216 |
| relative | 135.27 | 0.59 | 0.59 | 1/0/0 | 393216 |
| front | 136.97 | 1.53 | 1.5 | 1/0/0 | 393216 |
| tail | 131.54 | 1.51 | 1.52 | 1/0/0 | 394541 |

These are individual scripted cases, separate from native pointer tests. The held time precedes release and is excluded from release latency. The complete network grid in instant.json is exploratory with two trials per codec and profile. At 256 KiB/s a 64 KiB transfer takes 250 ms before request latency.

## Desktop resources

Fresh profiles in each run. WS and commit are MiB. WS and private bytes are sample means unless marked peak. The combined feature probe includes startup activity. It is not an idle measurement.

| Build | Workload | WS mean / peak | Private WS peak | Private commit | Tree WS / commit | One core % |
| --- | --- | --- | --- | --- | --- | --- |
| 5 | idle | 36.74 / 36.74 | 7.34 | 9.18 | 36.74 / 9.18 | — |
| 5 | library | 41.81 / 42.29 | 9.64 | 11.32 | 44.47 / 11.85 | — |
| 5 | combined | 14.88 / 15.10 | 2.83 | 3.98 | 14.88 / 3.98 | — |
| 6 | idle | 36.59 / 36.59 | 7.13 | 8.89 | 36.59 / 8.89 | — |
| 6 | library | 41.69 / 42.33 | 9.63 | 11.15 | 44.15 / 11.64 | — |
| 6 | combined | 15.09 / 15.31 | 3.03 | 4.55 | 15.09 / 4.55 | — |
| 7 | idle | 36.57 / 36.57 | 7.15 | 8.90 | 36.57 / 8.90 | — |
| 7 | library | 41.73 / 42.18 | 9.53 | 11.36 | 44.07 / 11.84 | — |
| 7 | combined | 14.95 / 15.18 | 3.00 | 4.33 | 14.95 / 4.33 | — |
| 8 | idle | 36.61 / 36.61 | 7.18 | 8.96 | 36.61 / 8.96 | 0.1045 |
| 8 | library | 41.87 / 42.29 | 9.63 | 11.41 | 44.11 / 11.85 | 0.418 |
| 8 | combined | 15.11 / 15.33 | 3.05 | 4.35 | 15.11 / 4.35 | 1.5788 |
| 8 installed | idle | 35.89 / 35.89 | 7.20 | 9.05 | 35.89 / 9.05 | 0.1572 |
| 8 installed | library | 41.67 / 42.17 | 9.51 | 11.24 | 45.14 / 11.94 | 0.6269 |
| 8 installed | combined | 14.97 / 15.19 | 2.90 | 4.25 | 14.97 / 4.25 | 2.0723 |

## Interpretation and limits

The phase 8 run used stable v0.2.4 (b59845e3) and Experimental 4 (51103dea) release executables. The workflow pins their hashes. Every phase passed the release comparison assertions. The included candidate EXE, portable copy, upgraded installation, benchmark identities and SHA-256 manifest were checked. The public standalone and archive downloads were independently verified. Main stayed at 50aba5f5. The experimental profile remains separate.

**Playback timing.** For uncached AAC the phase 8 median transfer was 97.25 ms and the median interval from verified bytes to software pull was 0.47 ms. Opus measured 96.88 and 0.74 ms respectively. Pooling and a verified prefix remove requests from the manual skip path. The six prepared samples all reused the prefix and had no foreground request. The deliberately abandoned prediction cost one 64 KiB range. Neither the grid nor these small samples establish a provider percentile. The slowest grid missed 250 ms. Its 256 KiB/s warm uncached trials reached 279–409 ms across the two codecs and three delay settings. The 1 and 5 MiB/s cells peaked at 222.42 ms. Early tail-index jumps still cost two requests before metadata warms.

**Private cache.** Experimental 4 suppressed history even for a fresh private, max-age=300, must-revalidate response. A local replay took 92.66 ms and one request versus 0.30 ms and none with no directives. All four new releases reused the fresh fixture and refetched after expiry. Live header prevalence is unknown. A local 154-page allocation probe reduced two-page process commit from 5.91 to 0.91 MB. Full occupancy cost about 0.05 MB more and lookup was slower. No page budget increase.

| AAC five-second sample | WS MiB | Private WS | Private commit | Tree WS / commit | Full requests | Full received / discarded bytes |
| --- | --- | --- | --- | --- | --- | --- |
| Stable | 11.50 | 2.02 | 3.14 | 11.50 / 3.14 | 27 | 1750915 / 0 |
| E4 | 12.12 | 2.47 | 5.62 | 12.12 / 5.62 | 8 | 1750915 / 0 |
| E5 | 12.15 | 2.48 | 5.62 | 12.15 / 5.62 | 8 | 1750915 / 0 |
| E6 | 12.16 | 2.50 | 5.64 | 12.16 / 5.64 | 8 | 1750915 / 0 |
| E7 | 12.42 | 2.74 | 4.52 | 12.42 / 4.52 | 8 | 1750915 / 0 |
| E8 | 12.48 | 2.80 | 4.54 | 12.48 / 4.54 | 8 | 1750915 / 0 |

**Regression checks.** Experimental 8 passed 21 applicable jobs. Engine tests passed 91 with two authorized live tests skipped. Desktop tests passed 114. The hosted run checked 1,000 randomized seeks (median 0.59 ms and p95 1.60 ms on this fast fixture), 510 rapid switches, 250 exact completions, pause, supersession, latency, continuity, content validation, screenshots, controls, install, upgrade and uninstall. The paced 240.74 s AAC recording used 10 verified ranges, nine ready forward transfers and zero discarded bytes. During the 68 s concurrent-rendering test, peak sampled tree WS was 40.20 MiB and steady commit grew 0.54 MiB. Installed idle one-core CPU was 0.16%. The installed library tree peaked at 64.49 MiB. UI bounds include 128 known items, eight recent search caches and 5 MiB of decoded art. No artificial trimming. The feature probe is a controlled workload. Real browsing, wakeup attribution, per-stack and TLS accounting and a multi-hour run remain unmeasured.

**Failures investigated.** Run 50288385602 caught a prohibited remote-open callback during offline testing. The cancellation handle now attaches after offline checks. Run 50291052012 caught read-ahead starting before a cached seek submitted PCM. Forward work now waits for matching consumer progress and a short dwell. A tree WS sample in that run exceeded 150 MiB but its value was absent from the assertion. Added peak, first and final samples to the failure message. The spike did not recur in the local 68 s replay or either subsequent release run. Its cause remains unknown. Neither failed candidate was published.

**Endpoint and audio quality.** The native gesture test with a concurrent transfer measured 635.86 ms from pointer-down and 0.22 ms from release for a held AAC drag. Opus measured 636.57 and 0.71 ms. Fast uncached releases took roughly 126–128 ms. These are software consumer timings. The release passed a 96,017-frame consumer fingerprint across two boundaries, pause and a rate change test. AAC edit duration and WebM pre-skip and padding yielded exactly 88,200 mono and 17,278,896 interleaved samples on their separate fixtures. The 24-tap filter increased 10 kHz synthetic signal-to-error ratio from 15 to 60 dB. Accelerated AAC cost 0.253% of a core versus 0.179% for E4 in this run. The quality improvement has a CPU cost.

Single clean local 48 kHz WASAPI render-loopback measurements found 1,681 extra frames at the E4 boundary and 1,201 on E5. The development prototype recorded zero in a clean run. Another prototype trial reported a capture discontinuity. Other attempts lost markers. In one E5 run, launch dispatch to CPAL was 166.26 ms and to endpoint 224.81 ms. A seek measured 2.31 and 70.63 ms respectively. These observations cannot establish a distribution or physical speaker timing. Other output was active during final E8 verification. The quiet-endpoint check skipped the trial series. The 50 ms endpoint goals remain unverified. Run ci/loopback_trials.py with a quiet endpoint following the release notes.

**Open questions.** No authorized live provider run, live policy samples, physical device-removal test or independent DNS, TCP and TLS timings were available. The provider HTTP build lacks HTTP/2. The historical one-minute stop is unresolved. Faults near 45, 59, 60, 61, 65, 90 and 120 seconds preserved selection on the supplied synthetic cases. Neither a universal size cutoff, a universal 403 nor a tracing-dependent cure follows from the evidence. Keep automatic local reports enabled and use Settings → Playback diagnostics → Export latest report after a failure.

## Hosted job seconds

| Job | 5 | 6 | 7 | 8 |
| --- | --- | --- | --- | --- |
| assemble | 12 | 12 | 11 | 14 |
| codecs | 148 | 166 | 190 | 155 |
| continuity | 142 | 136 | 116 | 121 |
| controls | 44 | 38 | 32 | 38 |
| desktop | 290 | 374 | 368 | 344 |
| engine | 190 | 154 | 214 | 217 |
| instant | — | 193 | 215 | 221 |
| latency (aac) | 183 | 182 | 181 | 190 |
| latency (opus) | 269 | 235 | 269 | 238 |
| latency (opus-tail) | 265 | 281 | 283 | 289 |
| memory | 94 | 92 | 92 | 92 |
| package | 35 | 33 | 38 | 103 |
| player | 295 | 275 | 315 | 316 |
| pointer | 44 | 41 | 44 | 35 |
| reliability | 291 | 297 | 288 | 295 |
| security | 26 | 25 | 23 | 19 |
| smoke | 22 | 22 | 21 | 23 |
| transport | 124 | 122 | 117 | 114 |
| visual-inputs | 15 | 10 | 9 | 14 |
| visuals | — | — | — | 449 |
| prerelease | 19 | 24 | 26 | 22 |
