# Sondle 0.2.2 Windows validation

All five jobs in [candidate 50067259139](https://github.com/anurag-05-cmd/sondle/actions/runs/50067259139) passed on standard GitHub Windows runners for d998d32. The 36,812,288-byte player in artifact 17124571823 matched the early executable artifact 17123875881. SHA-256 was 0fb03074df3cdac9f1920f972604a4bee6391bba6c96b1bfb76b829b0c84df3d. Installer and ZIP matched SHA256SUMS.

## Playback

- The authorized YouTube reference returned BotVerificationRequired before issuing a media ticket. No live audio bytes, timestamps or post-seek HTTP status were available. The reported delayed refusal remains unconfirmed. See [diagnostics and analysis](PLAYBACK-0.2.2.md).
- The engine completed 191.704 seconds of fragmented AAC, 180 and 600 seconds of PCM, and 250 short PCM recordings with exact sample counts in accelerated runs. A separate paced run held the same AAC recording for 68 seconds with concurrent desktop rendering and checked that decoded position passed 61 seconds.
- All 1,000 randomized seeks landed within 30 ms. Median command to headless mixer pull was 0.275 ms and p95 was 0.759 ms on loopback. A repeated seek to 96 seconds took 0.227 ms without another HTTP request. The runner had no usable audio endpoint. These numbers exclude speaker latency and public network conditions.
- Paused seeking, 100 scrub commands followed by a final target, 510 rapid switches and delayed responses passed. Denials, interrupted bodies and early EOF preserved the queue. The simulated temporary 503 recovered. No unintended advances or stale submissions were observed in the stress assertions.
- 83 engine and 105 desktop Rust tests passed. Two opt-in network tests were ignored. Formatting, strict Clippy, desktop interactions, local audio, downloads, simultaneous search and recommendations, import, packaging and updater checks passed.

## Short process-tree measurements

| Working set in decimal MB | [0.2.1](VALIDATION-0.2.1.md) mean / peak | 0.2.2 mean / peak |
| --- | ---: | ---: |
| Idle | 43.45 / 43.47 | 43.35 / 43.36 |
| Library | 48.27 / 68.99 | 47.87 / 69.03 |
| Smoke | 17.04 / 25.87 | 17.21 / 30.02 |
| Combined | 15.52 / 15.83 | 15.58 / 15.88 |
| Import | 18.24 / 25.68 | 18.26 / 31.71 |

The stress job sampled up to 43.77 MB per process tree. Idle native private memory averaged 10.75 MB. The short probes stayed below 150 MB. Idle and library working sets exceed 30 MB. Sustained sub-20 MB playback has not been established. No private-PC tests or extended soak were run.
