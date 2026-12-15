# Windows playback verification

## Preview 5

[Release](https://github.com/anurag-05-cmd/sondle/releases/tag/windows-0.1.0-preview.5) | [Player source](https://github.com/anurag-05-cmd/sondle/tree/4536fda9b8187d6f75697d31708a94a889fab3d690db38ef41f49860a2b282b6) | [Candidate checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49517833747) | [Public download checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49520445772) | [Main integration logs](https://github.com/anurag-05-cmd/sondle/actions/runs/49519482757)

The candidate passed 58 desktop and 88 engine tests. The opt-in external audio test did not run on the hosted runner. Rust formatting, strict Clippy and rendered UI checks passed. Twenty-two local Python tests passed with deprecations treated as errors. Two worker tests, the signing suite and four promotion tests passed. Both installed and portable packages decoded two controlled tracks, survived an initial 503, exercised the QuickJS format fallback and stopped at a verification challenge. The Windows installer passed silent install, reinstall and uninstall with library preservation.

The signed player is 27,622,400 bytes. The promotion job verified the Ed25519 manifest and hash of the player extracted from the ZIP, then downloaded and checked five assets anonymously. The first publication attempt was rejected with HTTP 403 after the development branch advanced. Pinning the reviewed commit on its own release branch and retrying succeeded without a new build or permission changes. The 30,233,255-byte installer downloaded on the test machine matched the published hash. The update manifest authenticates the player only. The installer has no Authenticode signature.

### Windows measurements

One GitHub runner per build. All sampled process trees were complete. Units are decimal MB.

| Probe | Preview 4 | Preview 5 |
| --- | ---: | ---: |
| Idle working set, mean | 40.95 | 46.22 |
| Idle private commit, mean | 11.01 | 12.19 |
| 1,000 likes, peak working set | 45.02 | 44.98 |
| Local smoke, peak working set | 23.43 | 19.60 |
| Combined offline, peak working set | 15.62 | 15.92 |

The idle working set exceeded the 30 MB target in both builds. The first candidate with automatic update checks enabled averaged 46.17 MB. The library probe disables checks and showed little change. These results suggest a cost for networking at startup but do not isolate causation. Idle CPU rounded to zero. The combined workload covers playback, LRC, search fixtures, local ranking and sync batch construction. This does not certify the 150 MB limit under all live workloads.

The same release-branch build step took 116 s for Preview 4 and 100 s for Preview 5. Release Clippy took 95 s and 16 s respectively. The package step fell from 146 s to 115 s, including the two isolated playback tests now running in parallel. The main branch's Studio compile fell from 523 s with its old cache to 97 s on the final warm run. These figures exclude queueing and cache restoration. Cold builds can take longer. Preview promotion and homepage links no longer trigger another Windows compile.

### Installed playback

Before upgrading, searching for “Wishes by Talwiinder” returned “Sahiba” first. The LRCLIB record for the 229-second duet version of “Despacito” contained 71 paired cues using a caret. The Rust regression uses synthetic examples covering that format, shared refrains and timing after a language switch.

Windows SmartScreen paused the manual upgrade on the test machine. The Preview 5 live search, lyric switch, in-app check and actual version-to-version replacement still require confirmation. The offline tests above do not establish live playback, helper overlap or feature availability for every region.

## Preview 4

[Release](https://github.com/anurag-05-cmd/sondle/releases/tag/windows-0.1.0-preview.4) | [Player source](https://github.com/anurag-05-cmd/sondle/tree/8a15c90562549a83429361f251d571b766b3e874bebe924e9e9dfcf3ac57e0f4) | [Candidate checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49508207958) | [Public download checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49510254273)

The release workflow verified anonymous downloads of the installer, portable ZIP and checksums. Both editions passed the controlled playback and caption tests below. All 55 desktop tests passed, including two new tests covering lead-only credits, different recordings, cancellation and provider errors. Formatting and strict Clippy passed.

The downloaded installer matched the pinned digest. The in-place upgrade preserved history, liked count and the paused position. All 149 installed manifest entries verified, including the player and both pinned executables. The installer measured 30.15 MB and the installation 75.54 MB.

A live search on the installed app found the previously unmatched duet. With album information available, LRCLIB supplied timed Hindi text. Selecting lines while paused moved the position to 37 and 47 seconds and updated the highlight and scroll position. The track resumed from 5 seconds and reached 16 seconds at about 15.4 seconds after the click. That suggests roughly 4-5 seconds of startup. It does not establish a 2-3 second start. Live YouTube captions were not positively verified. CI checks their selection and timing with fixtures.

The Windows runner measured 40.95 MB idle and tree peaks of 45.02 MB with 1,000 likes, 23.43 MB during smoke and 15.62 MB during the combined offline test. All four sample sets were complete. The local offline helper runs took 3.925, 3.352 and 2.986 s with a 72.15 MB peak working set. The offline overlap protocol below used delays of 0.1, 1.7 and 2.3 seconds. The first series failed the completeness check on one sample in the last trial. A full repeat passed with 494 complete samples and respective tree peaks of 92.82, 93.19 and 101.70 MB. These results do not certify full live concurrency. The idle target remains open.

## Preview 3

[Windows download and release notes](https://github.com/anurag-05-cmd/sondle/releases/tag/windows-0.1.0-preview.3) | [Source](https://github.com/anurag-05-cmd/sondle/tree/05a7352f87f4c4d2d5516ac11821d466cc712dd35348b7f2a36ed260e83ca9b9) | [Candidate checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49503844689) | [Public download checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49506564166)

### Startup

The public installer hash matched the build. All 149 installed manifest entries verified. History, the liked count and the saved position survived the upgrade. On the same PC as Preview 2, two search selections were playing by the first follow-up samples at about 5 and 5.7 seconds respectively. One second had elapsed on the second track. The original selection had taken about 39 seconds in Preview 2. This small manual check suggests about 4-5 seconds of startup. The player clock rounds to seconds, and these observations are not an instrumented measurement of speaker output. The 2-3 second target remains open. One song displayed timed LRCLIB lyrics. The other showed no matching lyrics or captions despite a recording indexed under the lead singer alone.

To isolate local startup, each installed yt-dlp ran three times on the same Windows PC. The input was a local yt-dlp info JSON fixture with a single HTTPS AAC-LC format 140. Each process used simulation mode with --load-info-json, no configuration, plugins, cache, remote components or JavaScript, and printed the selected format. The sampler counted the entire resolver process tree at roughly 40 ms intervals until exit. All six runs returned 140. These timings exclude opening the network stream, playback and the app itself.

| Installed helper | Runs (s) | Median (s) | Peak tree working set |
|---|---|---:|---:|
| Preview 2 | 1.951, 1.855, 1.863 | 1.863 | 77.29 MB |
| Preview 3 | 4.795, 3.923, 3.710 | 3.923 | 72.84 MB |

Repeating the installed Preview 3 benchmark yielded medians of 3.937 and 3.720 s. A verified copy in the workspace took 3.299 s. These isolated format selection times regressed, despite a [hosted Windows version check](https://github.com/anurag-05-cmd/sondle/actions/runs/49502656641) that improved from 1.394 to 0.527 s. The commands and environments differ. The new installation measured 75.57 MB versus 57.62 MB before. The downloaded installer decreased from 33.67 to 30.16 MB.

Running the installed player in an isolated local test profile gave 40.44 MB mean idle, 43.18 MB peak with 1,000 likes, 38.32 MB peak in the smoke test and 36.08 MB peak in the combined offline test. Each measurement had zero partial samples.

The same installed yt-dlp offline format probe ran alongside the headless feature test in three additional trials. The feature test plays a local tone, checks two timed lines, searches a fixture catalogue, ranks a shelf and builds a sync batch. Each sample summed both independent process trees. With the player started 0.1, 1.7 and 2.6 seconds after the helper, the peaks were 94.14, 91.58 and 105.73 MB respectively. All 517 samples were complete, including 209 where both processes were alive. The largest combined private commit was 65.65 MB. This synthetic overlap excludes network traffic, QuickJS, real artwork and a visible window.

### Package and engine checks

- The Windows build passed formatting, strict Clippy, 53 desktop tests and the native UI checks. The [core regression suite](https://github.com/anurag-05-cmd/sondle/actions/runs/49503932512) passed 87 tests with one external test ignored.
- Both packages passed a controlled queue run with a 21-second delay, a direct stream, an alternate AAC format, QuickJS fallback and a verification denial. The package job exercised the bundled resolver offline and tested install, reinstall, library retention and uninstall on a disposable runner. It did not play a live catalogue track in the portable edition.
- Caption fixtures cover LRCLIB misses, cancellation, wrong recordings, language preference, translated and unrelated URLs, automatic captions and timestamped Bengali and Hindi text. Live caption availability depends on the selected recording.
- The first packaging attempt failed with one incomplete sample in the offline smoke test. The same binary was measured again under the original limits. All samples were complete on the second attempt. The Windows runner averaged 41.00 MB idle versus 40.95 MB for Preview 2. Process tree peaks were 44.88 MB with 1,000 likes, 25.80 MB in the smoke test and 15.67 MB in the combined offline test. The 30 MB target remains unmet. These controlled measurements cannot certify the 150 MB ceiling during concurrent live search, audio playback, online lyric lookup and cloud sync.

## Preview 2

The [published Windows preview](https://github.com/anurag-05-cmd/sondle/releases/tag/windows-0.1.0-preview.2) uses [81b96c7](https://github.com/anurag-05-cmd/sondle/tree/81b96c77a3a28eba048262f83afb539c61953f1dea13c7e43998f97636dc0c61). [Publication checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49498334601) fetched the installer, portable ZIP and SHA256SUMS without credentials and compared their digests to the staged files. Windows may flag the unsigned installer as unrecognized. Keep security protections enabled.

### Reproducing the playback regression

These tests run the production search and playlist queue with a paced mixer and no physical output device. A controlled resolver delivered two real fragmented AAC fixtures with the standard format ID. Each track is about 6.7 seconds long. The delayed case waits 21 seconds before the first track sends metadata or audio. Times include decoding and paced playback.

| First track | [Preview 1](https://github.com/anurag-05-cmd/sondle/actions/runs/49497159483) | [Preview 2](https://github.com/anurag-05-cmd/sondle/actions/runs/49497472434/job/152379069363) |
|---|---|---|
| Immediate | Both tracks, 13.58 s | Both tracks, 13.56 s |
| Delayed | First skipped, 26.78 s | Both tracks, 34.59 s |

Preview 1 exhausted the 20-second stall timer while opening the stream. Preview 2 gives startup up to 60 seconds and retains the 20-second limit after data arrives. The first decoded samples in the delayed case arrived after 21.016 seconds. Replacing the helper version alone would not address that timeout.

On a Windows PC, the original search selection failed twice at 0:00. After an in-place upgrade, the installed player and both helpers matched the expected hashes. The same live search selection took roughly 39 seconds to start. The clock advanced to 0:10 and playback was paused. Library history and the liked count remained visible. Startup latency remains high. This single check does not establish universal catalogue availability, a complete live playlist transition or a separate live portable run.

### Checks and limits

- [Windows candidate](https://github.com/anurag-05-cmd/sondle/actions/runs/49496767069) passed 49 desktop tests, formatting, strict Clippy, silent install, reinstall, library sentinel, uninstall and both package tests. The latter checked helper hashes, the actual resolver's offline format selection, delayed alternate AAC, both tracks reaching PCM and a simulated verification denial that stops the queue. The delayed stream uses a test resolver.
- [Core tests and Clippy](https://github.com/anurag-05-cmd/sondle/actions/runs/49496937605/job/152377226684) passed 86 tests with one opt-in external test ignored. A separate [live catalogue check](https://github.com/anurag-05-cmd/sondle/actions/runs/49497472434/job/152379070026) decoded all three open recordings. The external resolver diagnostic initially invoked legacy-only GUI commands on the Studio executable. The [full legacy suite](https://github.com/anurag-05-cmd/sondle/actions/runs/49497631845) passed on the corresponding engine binary.
- The hosted player averaged 40.95 MB idle versus 41.05 MB in the previous candidate. Peak working sets across the process tree were 44.85 MB with 1,000 likes, 26.83 MB in the offline smoke test and 15.76 MB in the combined offline probe. All four sample sets were complete. The 30 MB idle target remains unmet. These figures exclude a full concurrent live search, resolver, playback and sync workload, so the 150 MB ceiling remains unverified for that workload.

## Earlier Preview 1 candidate verification

Built from [bcb509b](https://github.com/anurag-05-cmd/sondle/commit/bcb509bf6cef332551021a23785171c17208650c3b7c8a96b08aa2beddca0164) on the sondle-upgrades branch. [Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49378772771) passed. No tag, public release or cloud deployment was created.

### Original acceptance decision

Hold public rollout. Native idle exceeds 30 MB. The tests do not establish a 150 MB maximum under live concurrent workloads. The packaged build has no account origin or update verification key. The settings page explains these limitations.

## Local measurements

Both packages were extracted after checking the CI archive digest and both levels of SHA-256 manifests. The packaging-only baseline is from [the earlier run](https://github.com/anurag-05-cmd/sondle/actions/runs/49373348194). Both use the same pinned yt-dlp and QuickJS builds. All values use decimal MB.

| Workload | Native mean before → after | Tree peak before → after | Tree private peak before → after |
|---|---:|---:|---:|
| Idle window | 49.80 → 49.89 | 49.80 → 49.89 | 10.74 → 10.78 |
| Library with 1,000 likes | 39.53 → 39.67 | 39.56 → 39.71 | 12.38 → 12.33 |
| Offline smoke | 16.09 → 16.26 | 27.33 → 27.76 | 5.57 → 5.44 |
| Device playback transition | 17.68 → 18.02 | 18.92 → 19.74 | 4.49 → 4.46 |
| Resolver version | 9.71 → 9.71 | 85.84 → 86.21 | 51.56 → 51.28 |
| Combined offline probe | — → 15.54 | — → 23.50 | — → 6.21 |

Native and tree values in the first two columns are resident working sets. The last column reports private commit. All samples were complete. Both idle runs averaged 0.007% of system CPU. The packaged executable is 27,310,080 bytes. The unsigned setup is 33,621,007 bytes and the portable ZIP is 35,373,083 bytes.

To investigate the idle miss, two more alternating launches of each build were sampled after five seconds at scale 1. Windows QueryWorkingSet reported 36.45 MB of resident pages in both candidate launches, including 27.49–27.50 MB of shareable pages and 8.95–8.96 MB of private resident pages. Baseline resident pages were 35.94–36.11 MB. The smaller private portion does not satisfy the total working-set target. Both repeat runs still exceeded 30 MB.

The main table contains one Windows run per build and workload. The variation in repeat measurements exceeds several of the observed changes. The original user-provided binary separately measured 37.22 MB mean native idle with the system scale. Differences in mapped DLLs, graphics allocations, cache temperature and scale can affect working sets considerably. Private commit is reported separately. No working-set trimming or process-tree exclusions were applied.

The idle and library probes sample for 15 seconds after a three-second warm-up. Library uses 1,000 synthetic metadata records and one playlist. Smoke includes offline search, persistence, headless audio playback and transitions. The physical transition runs two short WAV files around a deliberately invalid file and does not establish sustained streaming performance. The resolver probe invokes yt-dlp via Sondle for version reporting only. It is not live playback. The combined probe adds a real mixer, local two-line timed LRC, catalogue fixture search, local ranking and construction of an upload batch. It does not send account data or run against a real streaming provider. CI recorded a 15.78 MB combined tree peak, a 41.05 MB idle mean and a 44.79 MB peak for the library workload.

## Tests and boundaries

- The Windows Studio job passed 48 Rust tests, release-target Clippy with warnings denied, formatting, rendering, window restore, keyboard, drag, queue and local playback probes. The candidate workflow does not rerun every legacy engine or live-provider workflow. Installer and offline replacement memory were not profiled.
- Packaging ran silent installation, same-version reinstall and silent uninstall, checking preservation of a sentinel library. Manual shortcut selection, optional purge, migration across distinct installed versions and clean Windows 10/11 VM tests remain outstanding.
- The signer tests cover valid signatures, tampering, key mismatch and invalid versions. Rust tests check file hashes, failed replacement, simulated launch failure, restoration and preference preservation. Real signed upgrades, power loss and post-launch crashes are unverified.
- Worker tests use real SQLite with a simulated OAuth provider. Two-account isolation, stale writes, retries, tombstones, pagination, logout, expiry and deletion pass. No live Cloudflare or GitHub account was created. Profile linking, full device recovery, large playlist support and live two-device sync still require testing.
- Local timestamp tests cover multiple tags, reverse seeks, offsets, malformed LRC, English, Bengali and Hindi. The multilingual screenshot uses original sample lines in the production component. The sample demonstrates rendering only. Local captures show both Bengali and Hindi glyphs. The bottom keyboard hint is partially obscured by the playback bar at 1488 × 840. Manual click-to-seek, endpoint latency, catalog coverage and provider licensing remain open.
- Synthetic ranking tests exercise relevance, suppression of hidden/skipped tracks, diversity, and the requirement for a positive signal. Live availability, regional/language coverage and long-horizon repetition have not been measured. There is no feature-by-feature causal memory breakdown.
- See [deployment and privacy](../cloud/README.md) and [packaging and updates](UPGRADES.md). Production requires a Cloudflare Free Worker and D1, a GitHub OAuth device client, a pinned public key and protected signing secret, and a redistribution review.