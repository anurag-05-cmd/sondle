# Windows 0.1.0 validation

16 December 2026 · Windows x64 · [Validated source](https://github.com/anurag-05-cmd/sondle/tree/580fa329e97669a666fec540043f9cc940e12a0d83b3a7f766277b63b2b63762) · [Windows candidate](https://github.com/anurag-05-cmd/sondle/actions/runs/49760211909)

## What changed

Compared with Preview 8, playback now uses native InnerTube range requests. Compared with the last experimental build, this version restores the signed updater and opt-in encrypted LAN Sessions, adds link review and local topic scoring and links the MSVC runtime statically. PE inspection confirmed there is no dynamic Visual C++ runtime requirement. The existing RustyPipe catalogue dependency still pulls in rquickjs at build time. The packages include no standalone JavaScript or Python runtime, downloader, browser or media helper.

The existing Sondle data directory, credential keys and version 2 library format remain in use. No profile migration runs in Setup. Existing InnerTube builds require one manual installation because their updater was compiled out. The signed in-app update replaces just the player. Setup also removes the two obsolete external executables at the old desktop install location.

## Measurements

The comparison uses the experimental Windows player with SHA-256 `51e2eadf291c274d7bb2a3b782ea264657c9e10cf32ff1fc3921663a44b6152f` and the stable player with SHA-256 `67aa63945157034a80952990aa0cbeac75fbf6c329127362818b22d1f67b5840`. Each memory cell is **sample mean / sampled peak** in decimal MB. WS is resident working set including shared pages. Private is committed private bytes. Tree sums the player and descendants, so shared pages may be counted more than once. CPU is native process CPU divided by elapsed wall time and logical processor count. Samples cannot guarantee a hard peak between observations. The 150 MB budget is a test limit.

Use the [Windows reproduction steps](WINDOWS.md) with the same Windows machine and scale. Idle and library use a three-second warm-up. Library loads 1,000 likes. Smoke runs native actions. Combined exercises synchronized LRC, playback, rankings, LAN loopback, a download and backup batching. Import adds a concurrent 2,500-entry fixture, including 500 repeated IDs. These short probes use the Slint test harness. The separate [window probe](tools/measure_window.py) renders a 1,000 by 700 window, plays a silent WAV and verifies that the mixer advanced. Device AAC combines three audio-device probe runs. Paced AAC uses 300 fragments, a loopback server and 29,491,200 decoded samples. Timed headless probes omit the first 100 ms from their memory means. These are short and medium-duration tests. No two-hour soak was run.

## InnerTube 7f639d1

| Workload | Seconds | Native WS | Native private | Tree WS | Tree private | CPU |
|---|---:|---:|---:|---:|---:|---:|
| idle | 15.0 | 36.93 / 36.93 | 10.61 / 10.61 | 36.93 / 36.93 | 10.61 / 10.61 | 0.007% |
| library | 14.9 | 42.59 / 42.64 | 12.93 / 13.01 | 42.59 / 42.64 | 12.93 / 13.01 | 0.013% |
| smoke | 27.8 | 17.80 / 18.64 | 4.00 / 4.24 | 17.83 / 29.23 | 4.01 / 5.86 | 0.070% |
| combined | 3.2 | 16.79 / 17.05 | 4.64 / 4.74 | 16.79 / 17.05 | 4.64 / 4.74 | 0.154% |
| window | 18.9 | 28.50 / 28.51 | 8.54 / 8.56 | 28.50 / 28.51 | 8.54 / 8.56 | 0.072% |
| Device AAC | 10.4 | 14.13 / 14.53 | 3.34 / 3.68 | 14.13 / 14.53 | 3.34 / 3.68 | 0.179% |
| Paced AAC | 694.1 | 11.87 / 12.71 | 4.05 / 4.48 | 11.87 / 12.71 | 4.05 / 4.48 | 0.025% |
| Paired portable | 208.4 | 12.55 / 12.86 | 3.70 / 4.10 | 12.55 / 12.86 | 3.70 / 4.10 | 0.003% |
| Live AAC | 287.4 | 17.96 / 18.20 | 4.85 / 5.10 | 17.96 / 18.20 | 4.85 / 5.10 | 0.013% |

## Stable 0.1.0

| Workload | Seconds | Native WS | Native private | Tree WS | Tree private | CPU |
|---|---:|---:|---:|---:|---:|---:|
| idle | 14.9 | 54.67 / 54.69 | 12.16 / 12.19 | 54.67 / 54.69 | 12.16 / 12.19 | 0.000% |
| library | 14.9 | 42.72 / 42.76 | 12.98 / 13.07 | 42.72 / 42.76 | 12.98 / 13.07 | 0.000% |
| smoke | 28.0 | 21.90 / 22.63 | 4.08 / 4.31 | 22.15 / 37.82 | 4.12 / 5.75 | 0.059% |
| combined | 3.2 | 21.30 / 21.44 | 4.49 / 4.70 | 21.30 / 21.44 | 4.49 / 4.70 | 0.092% |
| import | 3.1 | 23.25 / 23.95 | 6.70 / 7.05 | 23.45 / 32.46 | 6.72 / 7.05 | 0.218% |
| window | 18.9 | 84.67 / 87.03 | 7.98 / 7.99 | 84.67 / 87.03 | 7.98 / 7.99 | 0.072% |
| Device AAC | 10.4 | 20.74 / 21.06 | 3.35 / 3.65 | 20.74 / 21.06 | 3.35 / 3.65 | 0.207% |
| Paced AAC | 697.1 | 29.84 / 30.49 | 4.11 / 4.61 | 29.84 / 30.49 | 4.11 / 4.61 | 0.003% |
| Paired portable | 208.5 | 17.73 / 18.07 | 3.48 / 3.96 | 17.73 / 18.07 | 3.48 / 3.96 | 0.003% |
| Live music, 2 tracks | 264.8 | 34.21 / 34.55 | 5.00 / 5.32 | 34.21 / 34.55 | 5.00 / 5.32 | 0.010% |

## Windows CI, stable player

| Workload | Seconds | Native WS | Native private | Tree WS | Tree private | CPU |
|---|---:|---:|---:|---:|---:|---:|
| idle | 14.9 | 46.72 / 46.74 | 12.35 / 12.38 | 46.72 / 46.74 | 12.35 / 12.38 | 0.000% |
| library | 15.0 | 45.30 / 45.36 | 12.29 / 12.39 | 45.30 / 45.36 | 12.29 / 12.39 | 0.052% |
| smoke | 26.9 | 16.99 / 17.78 | 3.90 / 4.11 | 17.00 / 19.94 | 3.91 / 4.26 | 0.102% |
| combined | 3.0 | 16.51 / 16.77 | 5.06 / 5.26 | 16.51 / 16.77 | 5.06 / 5.26 | 0.648% |
| import | 3.1 | 17.91 / 18.53 | 5.91 / 6.16 | 18.19 / 33.15 | 6.01 / 10.65 | 0.638% |

## Interpreting the memory target

The visible playback probe first reported 28.50 MB working set for the experimental build and 84.67 MB for the stable build. The first stable run peaked at 87.03 MB. To check that difference, I repeated the identical silent WAV test in experimental, stable, stable, experimental order. The mixer clock advanced on every run.

| Run | Average working set in MB | Average private memory in MB |
|---|---:|---:|
| Experimental | 29.70 | 8.39 |
| Stable | 30.29 | 8.50 |
| Stable | 30.33 | 8.50 |
| Experimental | 29.72 | 8.41 |

The paired means were 29.71 and 30.31 MB working set, and 8.40 and 8.50 MB private. The unusually high first stable working set did not recur. Its cause is unresolved. **The visible player did not demonstrate a sub-20 MB working set.** Its private memory remained below that target. The stable combined lyrics test peaked at 21.44 MB tree working set and the concurrent import at 32.46 MB. The ideal idle working set remains unmet. No measured scenario breached the 150 MB test ceiling.

## Live playback and limitations

The earlier experimental binary completed the Blender reference with 24,059,904 samples. The intermediate stable candidate also completed it. On the final static build YouTube returned HTTP 403 after about 69.6 seconds. Audio stopped and that refusal was not retried. This is a failed full-track run. No memory comparison treats the partial run as a completed track.

The two other open-licensed music references each completed 11,028,480 samples with verified durations. Their PCM fingerprints were `83d9ff6c9ad5a4a6` and `03d428410fcad806`, matching the [earlier full-playback results](INNERTUBE-PERFORMANCE.md). The live rows cover different recordings. They cannot establish a before-and-after change in resource use on the same live track. A provider can decline access even when search and the first audio request succeed.

The paired portable rows are additional 90-fragment runs using the extracted executables side by side. The longer runs, network tests and some desktop checks overlapped independent tests. Sampling covers each player and its children separately. File-backed pages, other system activity, connection quality and Windows caching can affect results. The visible window and the headless player exercise different code paths.

## Verification scope

* The local engine suite passed 76 tests with two opt-in network tests excluded. The desktop suite passed 99 tests. Thirty Python tests, six Worker and deployment tests, release signature checks, Rust formatting and strict Clippy passed.
* The final player passed a 100-file queue exercise, 310 rapid skips and 30 forward or backward seeks within 30 ms. The direct catalogue test covered 30 WAV tracks and one AAC recording. The HTTPS fixture, transport fault injection, mixed sources, PCM identity, retry bounds, and terminal denial cases passed.
* Live anonymous YouTube Music discovery returned 12 of 12 album rows and 75 of 75 playlist rows with artwork. These counts establish coverage for the selected examples only. A MusicBrainz lookup found a complete 12-track release via a Spotify album link. Spotify oEmbed returned a preview without track rows. [Provider limitations](IMPORTS.md) apply.
* Local tests covered callback validation, encrypted LAN invitations and replay, offline file publication, backup deltas and restore, Discord IPC clearing, lyric synchronization and updater rollback. There was no production non-tester Google login, live private library import, cross-device sync with a personal account or live Discord account test. No Google Cloud registration or scope approval changed.
* Windows installer tests use fresh disposable profiles and pinned previous installers. The profile sentinel, registration, player hashes, launch probes and silent uninstall are checked. Those tests cannot prove every existing user library or third-party login is valid.

## Published upgrade and service checks

The [stable publication job](https://github.com/anurag-05-cmd/sondle/actions/runs/49764416658) verified all five versioned downloads without authentication. The latest installer, portable ZIP, checksums and updater manifest also matched the published files in an independent download. The [main branch Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49764416931) passed. A [separate live playback check](https://github.com/anurag-05-cmd/sondle/actions/runs/49764416688) failed with `Unplayable` on the hosted runner.

In a disposable Windows profile, Preview 8 found the public 0.1.0 update and downloaded the signed player. After installation and restart, the player hash matched the release. Likes, a playlist containing repeated entries, settings and listening statistics survived. Existing experimental installations still need [one manual installation](UPGRADES.md).

The released Windows app read the public YouTube Music album `MPREb_yXhSI4FCUo6` and saved all 12 tracks of *OK Computer* without sign-in. Every saved recording ID, title and artist matched the source at the same position. The existing two-entry test playlist retained both copies of its recording. The Spotify album link showed 12 available rows on one attempt and only a link preview on a later attempt. The second attempt saved no playlist. These checks do not establish reliable Spotify matching or public Spotify playlist enumeration.
