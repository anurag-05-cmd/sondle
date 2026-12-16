# Sondle 0.1.2 candidate validation

The candidate uses native Rust, Slint and InnerTube. Release 0.1.1 remains the public stable channel. No update has been signed or promoted for 0.1.2.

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
| Mean time per six-lens ranking pass, 200 iterations | 177 µs | 464 µs |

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

Extended playback soaks, broad provider sampling and a stable channel rollout are outside this candidate check.
