# Windows validation for Sondle 0.1.3

[Windows candidate run 49809223158](https://github.com/anurag-05-cmd/sondle/actions/runs/49809223158) passed all four jobs on GitHub-hosted Windows. The tested EXE is 31,977,984 bytes with SHA-256 `fd2adb232a4a659394f7a4715face9c7d6588f5f8250cd8e1ceeb2422bc6ef44`. Both packages use the same binary.

The runner passed 78 active core tests (two ignored) and 100 desktop tests, including recommendation profiles with one and 35 likes, negative feedback, refresh rotation, import order, rollback and credential boundaries. Additional checks covered the keyboard, drag, narrow and wide renders, Ctrl/Shift selection callbacks, queue undo, installation, legacy upgrades, indexed seek, retry cancellation, terminal denials and audio integrity. There was no physical output endpoint. The tests do not certify Google or Cloudflare access, live availability, or subjective mix quality.

| Short fixture | Mean working set, MB | Peak working set, MB |
| --- | ---: | ---: |
| Idle | 46.51 | 46.53 |
| Library | 49.62 | 71.11 |
| Smoke | 16.78 | 17.58 |
| Combined | 15.92 | 16.20 |
| Import with playback | 18.11 | 31.26 |

Values cover the sampled process tree, including workers, in decimal MB. They describe these short workloads only. Candidate checks used the production native Rust and Slint application on the Windows software renderer.
