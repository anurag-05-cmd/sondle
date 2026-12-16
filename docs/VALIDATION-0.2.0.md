# Sondle 0.2.0 Windows validation

[Candidate run 49885323691](https://github.com/anurag-05-cmd/sondle/actions/runs/49885323691) validated commit 3325823 on Windows 2025. All four jobs passed. The portable player and independent executable share SHA-256 2b6eb4ee1b5992ce12f9e3e43ce019a2a42674d7e410781847de7d8a7c3d893c. The installer and ZIP are from artifact 17040009616.

The engine and desktop runs reported 183 Rust tests passed and two ignored. The checks included formatting, strict Clippy, indexed seeking, range recovery, retry cancellation, queue actions, keyboard focus, manual reorder, mini player restore and signed update verification. The hosted runner had no physical audio output. The UI review used an isolated sample profile with public recording thumbnails at 1280 × 720, 1366 × 768 and 1920 × 1080.

## Performance

The original UI candidate from [run 49876754819](https://github.com/anurag-05-cmd/sondle/actions/runs/49876754819) and this release ran sequentially on the same machine for software capture timings. Nine samples per view included readback and excluded PNG encoding at 1488 × 840, 120% zoom.

| Median software capture | Original | 0.2.0 |
| --- | ---: | ---: |
| Home | 12.92 ms | 11.15 ms |
| Queue | 12.52 ms | 11.76 ms |
| Lyrics | 13.00 ms | 11.81 ms |

| Process tree working set, decimal MB | Original mean / peak | 0.2.0 mean / peak |
| --- | ---: | ---: |
| Idle | 43.67 / 43.68 | 43.55 / 43.56 |
| Library | 48.05 / 72.50 | 48.67 / 69.60 |
| Smoke | 17.17 / 23.01 | 17.12 / 25.71 |
| Combined | 15.75 / 16.05 | 15.62 / 15.87 |
| Import | 18.53 / 31.04 | 18.11 / 28.74 |

The combined probe ran for three seconds. None of the short probes establishes sustained playback below 20 MB. No observed sample exceeded the 150 MB ceiling.

On the final runner, visible live search took 2078 ms cold, 555 ms warm and 49 ms repeated. The first two missed their targets. The 0.1.2 comparison on the same host took 2068, 1143 and 34 ms respectively. Results include provider and network latency. The local fixture measured 46, 57 and 65 ms for 0.2.0.

See [the desktop design system](../DESIGN.md) for layout, interaction and review criteria.
