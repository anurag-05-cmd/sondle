# Sondle 0.1.2 Windows validation

The [stable Windows release](https://github.com/anurag-05-cmd/sondle/releases/tag/v0.1.2) uses the native Rust, Slint and InnerTube player tested below. The signed update and the portable package share the same executable.

## Stable update verification

The [promotion workflow](https://github.com/anurag-05-cmd/sondle/actions/runs/49798691303) verified the source tag and anonymously downloaded all five public assets. An independent check confirmed that GitHub marked v0.1.2 as the latest stable release. The latest installer and portable ZIP matched the checksums below and the update signature verified against the pinned publisher key.

A copy of the public 0.1.1 player in an isolated Windows profile detected 0.1.2, downloaded it from the public update channel, installed it through the in-app controls and restarted. The running installation matched the approved player hash. The test profile retained its like, both positions of a repeated recording in the playlist, listening statistics, volume and autoplay setting. The test did not modify an existing user installation.

## Recommendation comparison

[Offline comparison](tools/discovery_probe.rs) of the 0.1.1 and candidate rankers on one synthetic 512-row profile with 16 artists, four topics, one repeatedly played song per artist, three version siblings each, search hits, early skips, a hidden recording and less familiar alternatives. The same family definition evaluates both versions. The reference day is fixed.

| Measure | 0.1.1 | 0.1.2 |
|---|---:|---:|
| Daily mix tracks | 20 | 20 |
| Distinct families in daily mix | 15 | 20 |
| Distinct artists in daily mix | 15 | 15 |
| Daily mix tracks from unheard families | 0 | 5 |
| Largest pairwise family overlap as a share of the shorter mix | 100% | 31% |
| Generated mixes retained | 5 | 3 |
| Mean time per six-lens ranking pass, 200 iterations | 177 microseconds | 464 microseconds |

The previous unheard mix returned 20 items across 10 artists, all siblings of familiar recordings. The new unheard mix returned 15 items across 15 artists, all from unfamiliar families. Neither ranker surfaced the hidden family on this profile. The candidate excludes hidden families from mix ranking, uses one slot per artist in Side streets, up to two in Daylight and up to four in rotation and radio. It omits lists with fewer than two results or more than half of the smaller list shared with a prior mix. This trades some coverage and processing time for lower overlap. Timings include selection, ranking and overlap checks on prepared metadata. They exclude provider requests, UI rendering and family string creation. A synthetic profile cannot establish user satisfaction, provider relevance or latency on other devices.

Reproduce from the repository root with PowerShell 7.4 or later and a working Rust linker.

~~~powershell
New-Item -ItemType Directory -Force target | Out-Null
git show d667e1a:prototypes/studio-slint/src/ranking.rs > target/baseline_ranking.rs
rustc --edition 2024 -O docs/tools/discovery_probe.rs -o target/discovery-probe.exe
./target/discovery-probe.exe
~~~

## Scope

The provider check uses playlist metadata only. No third-party accounts were connected for this validation. A third party may select another version or omit recordings before Sondle sees the destination. Google production verification and non-tester testing require the project owner. See [import limitations](IMPORTS.md) and [account review](PRIVACY-REVIEW.md).

The player retains the existing queue identity and repeat semantics. Repeated positions in a playlist are separate from a deduplicated upcoming queue. Removal of a repeated recording deletes one matching occurrence. Undo retains at most one cleared queue of 256 songs in memory. Saving a queue requires catalogue songs because signed URLs and private local paths must stay out of library exports.

Extended playback soaks and broad provider sampling are outside this check.

## Desktop tests

The [candidate workflow](https://github.com/anurag-05-cmd/sondle/actions/runs/49791683033) built [source d1123f8](https://github.com/anurag-05-cmd/sondle/tree/d1123f86926b96d45d87eba9190d00dfd37fcb621577c33d64a07dfdea6b3196). The SHA-256 of the Windows player is `5314b6566095306ba7309e4579bbdc0a7e6af26fac9489fe9e46393795385277`.

On Windows, a clean test profile loaded an existing library with a like, a playlist containing the same ID twice, and listening statistics. At 120% application zoom the Spotify link populated the transfer title. Closing and restarting the player restored the draft. Manual visual checks of the running app confirmed both the right-click song and local playlist menus and the transfer panel. The earlier build had overlapping controls at this zoom and was superseded.

A separate destination test used [T-Series Acoustics](https://music.youtube.com/playlist?list=PL9bw4S5ePsEEwX0ITkfoA6WGbuozRqJef) and [Bollywood acoustic songs](https://music.youtube.com/playlist?list=PL96k-NZRVlzsZgntz2jiAuDxsDYZbUHhB). Public catalogue reads returned 24 and 50 entries respectively. The merge UI showed artwork and 74 tracks. Reading the saved UTF-8 test profile confirmed all 74 IDs in the expected order, pre-existing data intact and the transfer draft removed. These two lists were independent test inputs. No songs were inferred from the Spotify title. Duplicate and partial inputs were tested separately with deterministic fixtures.

## Local memory

Decimal MB. The visible probe uses a silent WAV, a 1,000 by 700 window, three seconds of warm-up and 19 seconds of samples. The mixer clock reached 21.47 seconds on both candidate runs. Private resident memory is the final sample for visible playback and an average of 100 samples for idle. CPU is normalized across logical processors. Other checks overlapped these short measurements.

| Workload | Native working set mean / peak | Process tree working set mean / peak | Private commit mean / peak | Private resident | CPU |
|---|---:|---:|---:|---:|---:|
| 0.1.1 visible repeat | 28.42 / 28.47 | 28.42 / 28.47 | 8.47 / 8.52 | 6.96 | 0.083% |
| 0.1.2 visible first probe | 85.92 / 85.93 | 85.92 / 85.93 | 8.45 / 8.46 | 6.91 | 0.103% |
| 0.1.2 visible repeat | 29.99 / 30.00 | 29.99 / 30.00 | 8.45 / 8.45 | 6.87 | 0.098% |

Native and tree private commit were equal in each visible run. In a separate normal idle probe the native working set averaged 41.54 → 42.69 MB, private commit 12.04 → 12.15 MB and private resident memory 10.01 → 10.01 MB. Peak process working set at idle was 41.93 → 43.07 MB. The large initial visible reading remains unresolved. Private memory stayed similar between candidate probes. No manual trimming was used. A strict 30 MB maximum was not met.

The [visible workload probe](tools/measure_window.py) reports the end private resident sample and process peak. Native AAC and catalogue fixture checks passed. The [125-second live reference](https://www.youtube.com/watch?v=NPdgPZ0u3zQ) finished with 11,028,480 samples and the same PCM fingerprint 83d9ff6c9ad5a4a6 as 0.1.1. It used 9 requests, zero retries and 2,025,786 media bytes. Headless native and tree working set averaged 23.36 MB and peaked at 23.56 MB, compared with 18.07 / 18.51 MB in the earlier [0.1.1 run](VALIDATION-0.1.1.md). Candidate private commit was 5.12 / 5.32 MB. CPU was 0.029%. This check covers one connection, recording and time. Other recordings and network environments can still receive access denials.

## Verified Windows packages

All four jobs passed for source d1123f8. The Windows run passed 103 desktop and 78 engine tests, formatting and strict Clippy. Two opt-in tests were ignored. The checks included the range reader and simulated access denials, seek and rapid switching, queue changes, import fixtures, native UI input, installation, both legacy upgrade paths and uninstallation on disposable Windows runners. These are separate from the live audio check above.

The [installer and portable bundle](https://github.com/anurag-05-cmd/sondle/actions/runs/49791683033/artifacts/16997785696) and [standalone player](https://github.com/anurag-05-cmd/sondle/actions/runs/49791683033/artifacts/16996406421) require GitHub sign-in and have limited retention. Both downloaded artifacts matched GitHub's reported digests. The portable ZIP passed its internal file checks and its player matched the standalone binary byte for byte. The installer has no Authenticode signature.

| File | SHA-256 |
|---|---|
| Sondle-Setup-x64.exe | 7b51c3a63dba7ab912d935a24e981c7d6e9fa287d655795232a29e62f999b92d |
| Sondle-Portable-x64.zip | cc6d0ee93b76fb857592b065d5f4796c802a5dd0dfb735f6ca7933dbe252adff |
| Sondle.exe (uploaded as veloce.exe) | 5314b6566095306ba7309e4579bbdc0a7e6af26fac9489fe9e46393795385277 |
| Sondle-Windows artifact archive | f28850dbcadccfe5e4a1189cafeec79e8f317b57e011fdcfd331f158d207d0cd |

The Windows runner recorded five short process-tree probes for this exact binary with zero partial samples. These figures are decimal MB and depend on the host and workload.

| Fixture | Peak working set | Peak private commit |
|---|---:|---:|
| Idle | 46.65 | 12.68 |
| Library | 71.59 | 19.14 |
| Smoke | 20.20 | 4.20 |
| Combined | 16.09 | 4.68 |
| Import during playback, 2,500 entries | 30.42 | 9.38 |

## CI timing

GitHub Actions elapsed times in seconds. The interval before the desktop job includes runner scheduling and concurrency waits. The first upload makes a test player available before final qualification.

| Interval | [0.1.1](https://github.com/anurag-05-cmd/sondle/actions/runs/49769950032) | [0.1.2](https://github.com/anurag-05-cmd/sondle/actions/runs/49791683033) |
|---|---:|---:|
| Run start to desktop job start | 3 | 88 |
| Desktop job start to EXE upload | 284 | 266 |
| Run start to EXE upload | 287 | 354 |
| Packaging job | 191 | 128 |
| Desktop job start to workflow finish | 584 | 546 |
| Run start to workflow finish | 587 | 634 |

The [build tiers](WINDOWS.md) reuse the tested executable and run transport checks alongside packaging. Packaging missed the two-minute goal by eight seconds. The longer queue outweighed the 38 seconds saved after the desktop job started. This comparison covers one run each. Cache state, compile time, runner speed and queues vary. The development-only tier has no separate timing here.
