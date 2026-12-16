# Sondle 0.2.1 Windows validation

[Candidate run 49897791467](https://github.com/anurag-05-cmd/sondle/actions/runs/49897791467) passed all four jobs for 5c8703f. The portable player from artifact 17047381605 matches the separately uploaded executable, SHA-256 35cefa2a82afa737bc091e4516e0f2edf66e043c90cd55422d320e896fd2b0c4. Both packages matched SHA256SUMS.

## Home and desktop

- A Windows mouse press held through two forced refreshes on Home selected the expected previous track on release. Playback advanced with the test audio worker. The runner had no physical audio output.
- A simulated view with twice the 3 MiB thumbnail capacity settled with no more queued requests. Navigation made space for new covers. This test and the mouse test exercise separate parts of the reported failure. The private profile was never accessed.
- The initial angled fade ended abruptly in the native captures. The final vertical fade converges on the canvas, with pixel checks across the boundary. Orange and Midnight screenshots were inspected.
- Formatting, strict Clippy, 184 Rust tests, drag persistence, minimize and restore, keyboard input, queue navigation, indexed seeking, transport recovery, package and signature checks passed. Two network-dependent tests were ignored.

## Short hosted probes

| Process tree working set in decimal MB | 0.2.0 mean / peak | 0.2.1 mean / peak |
| --- | ---: | ---: |
| Idle | 43.55 / 43.56 | 43.45 / 43.47 |
| Library | 48.67 / 69.60 | 48.27 / 68.99 |
| Smoke | 17.12 / 25.71 | 17.04 / 25.87 |
| Combined | 15.62 / 15.87 | 15.52 / 15.83 |
| Import | 18.11 / 28.74 | 18.24 / 25.68 |

The [previous measurements](VALIDATION-0.2.0.md) came from a separate hosted run. Idle private memory averaged 10.79 MB on 0.2.1. No sample exceeded 150 MB. The probes do not establish sustained playback under 20 MB. Live search from Enter to visible card took 1476 ms cold and 532 ms warm on this runner.
