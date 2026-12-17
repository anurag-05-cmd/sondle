# Windows validation and publication

The experiment starts from main at `50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c`.
Stable candidate `b59845e` differs from that commit only in the signed
release manifest and two Markdown reports. The published 0.2.4 EXE matches
the digest in that manifest. See [playback architecture](AUDIO-V2.md),
[benchmark methodology](AUDIO-V2-REPORT.md) and the [branch and storage audit](BRANCH-AUDIT.md).

## Dependency graph

Previously the Windows candidate waited for a single job to restore, build,
upload, run desktop tests, run Clippy, render screenshots and save Rust caches.
Only then could transport, continuity, latency and packaging start. Independent
Windows, preview and diagnostic workflows also built engine and UI targets.

The experimental branch has six workflows. The candidate compiles one static
CRT x64 MSVC player. It emits the SHA-256 with an immutable player artifact.
Downstream runners compare their downloaded player to that output before use.

```text
candidate.yml
  player -> smoke, controls, transport, continuity, memory, package
  player + codec fixtures -> three layout comparisons, native pointer tests
  engine, security, desktop tests and Clippy run independently
  UI input diff -> preview renderer and full screenshot suite when applicable
audio-v2.yml
  successful candidate -> assemble and check all reports -> publish -> anonymous verification
dependency-cache.yml
  manifest or toolchain change -> dependency seed outside the release chain
playback-endurance.yml
  manual historical, paced or authorized live diagnostics
publish-preview.yml
  stable signed promotion only on main
cloud.yml
  isolated cloud checks and separate deployment guard
```

Development pushes under dev/** or a fast manual run select formatting, engine
library tests, security checks, production build and smoke tests. They cannot
publish. Candidate pushes cancel superseded runs. The new publisher has no
checkout, signing secret, cloud credential or execution of downloaded code.
It checks branch HEAD before creating a separate prerelease with latest disabled.
Only the publisher receives write access in the experimental chain. Stable
promotion, its signed manifest and the cloud workflow are unchanged. A branch
workflow dispatch requires the workflow to be registered on the default branch.

The shipped Slint graph excludes eframe, egui, the rejected QuickJS spike
and the previous Opus decoder. The optional legacy GUI remains available.
RustyPipe still needs rquickjs for catalogue builds. The dependency gate
allows that specific parent edge. The redundant
legacy validator, BotGuard and lean diagnostics, standalone spike, stdout
rebuild and old InnerTube publication scripts were removed. Historical
measurements belong to their recorded revisions. Static Slint sources and
artwork are unchanged.

## Measurement

All times below come from GitHub job and step timestamps. The span excludes
initial event queueing. Aggregate is the sum of started jobs, including overlaps,
without billing multipliers or minute rounding. Restore and post include action
overhead. Build identifies dedicated compile steps, so tests that compile code
are counted in their job total. Use `python ci/workflow_cost.py jobs.json`
with the complete jobs REST response for each run.

### Stable 0.2.4

[50095127757](https://github.com/anurag-05-cmd/sondle/actions/runs/50095127757)
took 23m09s overall. The production artifact was ready at 16:06:17 UTC and
the first dependent jobs began at 16:18:40, a 743 s delay. Desktop tests,
Clippy and screenshots took 158, 96 and 61 s. Restore, compile and post took
791 s together.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| engine | success | 341 | 6 | 0 | 37 |
| studio / Production Slint player and native UI regressions | success | 1220 | 70 | 356 | 365 |
| transport | success | 65 | 0 | 0 | 0 |
| continuity | success | 125 | 0 | 0 | 0 |
| package | success | 162 | 0 | 0 | 0 |
| latency | success | 148 | 0 | 0 | 0 |

Job span 1386 s. Aggregate 2061 runner s.

[50100604399](https://github.com/anurag-05-cmd/sondle/actions/runs/50100604399)
added 251 s elapsed after promotion. On this branch a release-metadata-only
push no longer revalidates the legacy application.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| verified-studio | success | 25 | 0 | 0 | 0 |
| Core engine checks (legacy frontend, not the app download) | success | 166 | 58 | 0 | 1 |
| lint | success | 84 | 21 | 0 | 0 |
| Native engine and resumable transport | success | 78 | 0 | 0 | 0 |

Job span 247 s. Aggregate 353 runner s.

### Experimental cold build and seed

[50124921461](https://github.com/anurag-05-cmd/sondle/actions/runs/50124921461)
used an empty player cache. Restore attempt plus build took 475 s. The EXE
uploaded at 18:29:23 UTC. Dependent jobs started at 18:29:29, six seconds
later. This run could not publish. The catalogue dependency guard, desktop
lint, paced clock and Opus pointer fixture needed corrections. Supersession
cancelled the unfinished latency job. Its duration is a partial observation.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| checks / visual-inputs | success | 10 | 0 | 0 | 0 |
| checks / engine | failure | 263 | 5 | 0 | 0 |
| checks / codecs | success | 183 | 0 | 0 | 0 |
| checks / desktop | failure | 665 | 16 | 0 | 0 |
| checks / player | success | 495 | 9 | 466 | 0 |
| checks / security | success | 26 | 0 | 0 | 0 |
| checks / visuals | success | 500 | 24 | 398 | 0 |
| checks / continuity | failure | 131 | 0 | 0 | 0 |
| checks / controls | success | 46 | 0 | 0 | 0 |
| checks / package | success | 50 | 0 | 0 | 0 |
| checks / memory | success | 102 | 0 | 0 | 0 |
| checks / pointer | failure | 39 | 0 | 0 | 0 |
| checks / smoke | success | 26 | 0 | 0 | 0 |
| checks / transport | success | 144 | 0 | 0 | 0 |
| checks / latency | cancelled | 252 | 0 | 0 | 0 |
| assemble | cancelled | 0 | 0 | 0 | 0 |
| prerelease | cancelled | 0 | 0 | 0 | 0 |

Job span 751 s. Aggregate 2932 runner s.

[50124921981](https://github.com/anurag-05-cmd/sondle/actions/runs/50124921981)
seeded a 676,258,838-byte cache asynchronously. This cost is paid on
dependency refresh. Candidate jobs restore without saving. The seed runs
a test compilation, so it adds substantial aggregate time to cold changes.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| dependencies | success | 706 | 9 | 633 | 51 |

Job span 706 s. Aggregate 706 runner s.

## Independent Windows checks

The first hosted build passed 109 desktop tests and the production installer
upgrade, user-data preservation and uninstall checks. Visible Slint restore,
drag, keyboard and screenshot checks passed. The hosted runner had no usable
physical endpoint. A blocked provider or missing endpoint is unverified.

On the local Windows GNU development build a synthetic 32,951,411-byte
fragmented AAC recording decoded 3,611.17 seconds in accelerated mode across
127 ranges. Exactly 159,252,480 PCM samples reached the headless pipeline.
The process peaked at 22,085,632 working-set bytes and 12,697,600 bytes of
private commit. This stresses sliding storage with a long recording. It
does not simulate a full hour of wall time. A separate 68-second paced
probe after the clock fix sampled process-tree private commit 1,157 times
after ten seconds. It peaked at 6,230,016 bytes with a median change of
−81,920 bytes between the first and last 20 observations.

The older probes that still require source at an archived revision are
documentary. The current diagnostics distinguish live PASS, FAIL, UNVERIFIED
and SKIPPED. No authorized live recording was used in these measurements.

## Candidate 2 desktop measurements

The verified MSVC player in [50127466417](https://github.com/anurag-05-cmd/sondle/actions/runs/50127466417)
has SHA-256 `4098beaf6f0f04d4451cfb93643bb4f98bfc5e065e88428664323b7a17853452`.
These are peak MiB per counter. The tree includes the player. Peaks may
occur at different times. The library workload preloads 1,000 likes.
Smoke, combined and import use isolated software playback probes, which
do not represent a visible player with a physical output device.

| Workload | Private commit | Private WS | Total WS | Tree commit | Tree WS |
|---|---:|---:|---:|---:|---:|
| idle | 9.14 | 7.29 | 36.67 | 9.14 | 36.67 |
| library | 12.65 | 10.65 | 43.34 | 18.35 | 66.70 |
| smoke | 4.20 | 2.53 | 17.63 | 4.20 | 17.63 |
| combined | 4.18 | 2.93 | 15.10 | 4.18 | 15.10 |
| import | 5.84 | 4.43 | 17.38 | 8.13 | 29.18 |

The library process tree peaked above 50 MiB even though the main process
stayed below that objective. This is visible separately from private bytes.
No working-set trim was applied. The existing 150,000,000-byte process-tree
guard is a regression ceiling, independent of the more ambitious targets.

On the delayed loopback origin, the native pointer probe observed a click
to software consumption time of 134 ms for each codec. Eight drags per
layout reached p95 of 128 ms for AAC and 129 ms for Opus with a simultaneous
background download. These observations use the real UI and software output.

The paced 68-second hosted AAC test ran alongside desktop rendering. After
warm-up, peak process-tree commit was 6,070,272 bytes and median growth was
8,192 bytes. The randomized 1,000-seek test recorded 0.416 ms median and
1.017 ms p95 to the headless consumer on the local, unthrottled origin.
510 switches, 250 PCM completions, offline restoration, skip prevention,
transient recovery and denial handling passed. The real Slint build passed
109 desktop tests and strict Clippy. All 100 prepared AAC probes required
zero additional requests but at least one hit the 150 ms maximum on attempt
one. The assertion did not capture that maximum. The initial attempt failed.

## Warm candidate and retry

The first attempt of run 50127466417 took 623 s from trigger to result.
Player artifact 17151391481 was ready after 307 s at 18:38:44 UTC.
Packaging began seven seconds later. The restore action logged an exact
cache hit. Only the two project crates compiled. The player restore, build
and post steps summed to 252 s against 475 s cold and 791 s on 0.2.4.
Across the cold and warm player jobs this averaged 363.5 s per build.
Counting the separate 706 s seed once adds 353 s per build in this
two-change sample. More generally the seed adds 706/N runner-seconds
per candidate over N uses of that cache. This small sample represents
different commits and runner speeds, not a controlled estimate of savings.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| checks / visual-inputs | success | 10 | 0 | 0 | 0 |
| checks / codecs | success | 128 | 0 | 0 | 0 |
| checks / security | success | 23 | 0 | 0 | 0 |
| checks / engine | success | 221 | 7 | 0 | 0 |
| checks / desktop | success | 414 | 39 | 0 | 0 |
| checks / player | success | 297 | 29 | 223 | 0 |
| checks / visuals | success | 599 | 7 | 525 | 1 |
| checks / package | success | 50 | 0 | 0 | 0 |
| checks / pointer | success | 44 | 0 | 0 | 0 |
| checks / transport | success | 118 | 0 | 0 | 0 |
| checks / controls | success | 37 | 0 | 0 | 0 |
| checks / memory | success | 91 | 0 | 0 | 0 |
| checks / latency (opus) | success | 186 | 0 | 0 | 0 |
| checks / continuity | success | 129 | 0 | 0 | 0 |
| checks / smoke | success | 20 | 0 | 0 | 0 |
| checks / latency (opus-tail) | success | 191 | 0 | 0 | 0 |
| checks / latency (aac) | failure | 147 | 0 | 0 | 0 |

Job span 613 s. Aggregate 2705 runner s.

The full warm validation used more runner time than stable. The UI diff
required the separate preview renderer. Without its 599 seconds, the
other jobs still totalled 2,106 runner-seconds before retries or publishing.
For comparison, stable plus follow-up used 2,414 seconds. The new validation
also exercises two decoder binaries, three 100-sample comparison layouts,
actual consumer timestamps and a separate memory and import suite.
This experiment reduced handoff time. It has not demonstrated a reduction
in total runner seconds for a full visual candidate.

For the prepared timing failure, 100 additional Windows GNU trials per
layout on a separate host gave AAC p50/p95/p99 of 3.30/4.33/4.63 ms and
a maximum of 4.76 ms. Maximums were 3.85 ms for front cues and 4.07 ms
for tail cues. The first hosted failure is unexplained. The retry reused
the original MSVC artifact and the same thresholds. Treat the outlier as
a reproducibility limitation.

### Final result

The [successful retry](https://github.com/anurag-05-cmd/sondle/actions/runs/50127466417/attempts/2)
reused the prior successes. Only the following jobs incurred new execution time.

| Job | Result | Runner s | Restore step s | Build step s | Cache post step s |
|---|---|---:|---:|---:|---:|
| checks / latency (aac) | success | 137 | 0 | 0 | 0 |
| assemble | success | 17 | 0 | 0 | 0 |
| prerelease | success | 34 | 0 | 0 | 0 |

Job span 194 s. Aggregate 188 runner s.

The first trigger at 18:33:37 UTC through publication verification at 18:47:31
took 13m54s including the retry. Across both attempts the candidate consumed
2,893 runner-seconds. This counts the initial failed AAC job once and adds
188 seconds of new work. Reused successful jobs in the second API response
retain their original times and must not be counted twice. The separate
dependency seed and earlier superseded development run are excluded.

[Experimental prerelease 2](https://github.com/anurag-05-cmd/sondle/releases/tag/audio-v2-experimental-2)
points to `c2937a6cc498a23a8dc9da77d0cebbc3574b2d8b4b702662751a0f6a6c7cd252`.
The unsigned release was downloaded anonymously after publication. All
ten SHA-256 entries matched. The portable archive contains the validated
EXE, which also passed local catalogue and AAC smoke tests after download.
The latest stable release remained v0.2.4. This report is a subsequent
documentation-only commit.

## Published comparison

The [machine-readable report](https://github.com/anurag-05-cmd/sondle/releases/download/audio-v2-experimental-2/comparison.json)
contains all phase quantiles. These measurements cover synthetic loopback
only, with 100 trials per operation and layout. Each cell below reports
p50 / p95 / p99 milliseconds from dispatch to software consumption.
Startup excludes live resolution. A verified prefix was available before
prepared dispatch. The cold seek uses 22–38 ms jitter and a 1 MiB/s cap.
Baseline and V2 use different software consumers.

| Layout | Player | Startup | Prepared | Cold seek | Repeat seek | Cold ranges p95 |
|---|---|---|---|---|---|---:|
| aac | baseline | 101.03 / 108.74 / 142.83 | 2.28 / 4.25 / 160.64 | 96.33 / 103.73 / 104.73 | 0.40 / 0.57 / 0.85 | 1 |
| aac | v2 | 101.40 / 113.42 / 159.70 | 2.19 / 3.23 / 6.31 | 96.43 / 103.84 / 105.25 | 0.39 / 0.45 / 0.48 | 1 |
| opus | baseline | 101.53 / 109.57 / 110.51 | 3.57 / 4.29 / 10.09 | 111.73 / 124.72 / 128.81 | 18.92 / 23.17 / 26.11 | 1 |
| opus | v2 | 101.06 / 108.98 / 110.60 | 2.71 / 3.87 / 14.15 | 96.73 / 104.58 / 104.86 | 0.78 / 0.88 / 1.16 | 1 |
| opus-tail | baseline | 101.01 / 108.95 / 109.38 | 2.79 / 4.30 / 5.82 | 142.27 / 162.98 / 167.36 | 17.84 / 22.66 / 23.62 | 2 |
| opus-tail | v2 | 100.45 / 108.53 / 108.85 | 2.02 / 2.77 / 3.48 | 129.65 / 144.45 / 145.65 | 0.68 / 0.79 / 0.84 | 2 |

Full decoded duration was 191.70 s for AAC and 180 s for each Opus layout.
CPU is sampled process CPU over accelerated playback including HTTP. Memory
is peak MiB in a separate five-second paced headless sample.

| Layout | Player | CPU ms/audio s | One core | Requests | Bytes | Commit | Private WS | WS | Tree commit | Tree WS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| aac | baseline | 1.71 | 0.17% | 27 | 1,750,915 | 3.18 | 2.04 | 11.52 | 3.18 | 11.52 |
| aac | v2 | 1.39 | 0.14% | 8 | 1,750,915 | 5.61 | 2.45 | 11.97 | 5.61 | 11.97 |
| opus | baseline | 300.09 | 30.01% | 36 | 2,318,301 | 3.50 | 2.16 | 11.68 | 3.50 | 11.68 |
| opus | v2 | 4.86 | 0.49% | 10 | 2,318,301 | 6.05 | 2.29 | 12.06 | 6.05 | 12.06 |
| opus-tail | baseline | 283.85 | 28.39% | 36 | 2,318,301 | 2.98 | 1.83 | 11.34 | 2.98 | 11.34 |
| opus-tail | v2 | 4.95 | 0.49% | 10 | 2,318,301 | 6.02 | 2.32 | 11.86 | 6.02 | 11.86 |

V2 reduced Opus CPU and repeat seek time. Both codecs used fewer requests
for the same compressed bytes. Repeated V2 seeks used zero requests. AAC
startup p95 was slightly slower and cached compressed media increased
headless private commit for all three layouts. The software consumer reported
zero underruns on these complete runs. Device underruns remain unverified.
