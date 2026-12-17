# Sondle 0.2.3 Windows validation

[Candidate run 50080988038](https://github.com/anurag-05-cmd/sondle/actions/runs/50080988038) passed all five jobs on standard GitHub Windows runners. The EXE inside the portable archive matched the tested executable, SHA-256 `3457a40b9a15a70383d307bec3b16a78105577c65e213319b18cf2abde528910`. Rust formatting and strict Clippy passed. The engine ran 85 tests with two ignored, and the desktop ran 107.

## Playback and downloads

The previous selector excluded WebM/Opus and held a single resolver lock during network requests. Resolution now has two lanes and coalesces requests per recording. Eligible alternate tickets come from the same authorized player response. No alternate is tried after verification requirements or access denials.

- Full fixture durations were 191.704 s AAC, 180 and 600 s PCM and 4 s WebM/Opus. Paced AAC ran for 68 seconds alongside desktop rendering. 250 accelerated PCM completions, 510 rapid switches, scrub cancellation and fault injection passed. Simulated failures retained selection and queue, and a temporary 503 recovered.
- Injected failure to backup-reader handoff took 0.028 ms with a pre-opened fixture and 51.368 ms with a 50 ms delayed loopback response. The production player prepares alternate tickets and may still need a network read. These measurements exclude decoding and device latency.
- The slider formerly depended on a click after movement. Native Windows drags now commit once on release. Measured final move to visible progress was 20.08 and 33.23 ms. 1,000 separate backend seeks reached the headless mixer in 0.271 ms median and 0.742 ms p95. A cached 96 s seek took 0.177 ms with no new request. The runner lacked an audio endpoint, so physical release-to-sound timing remains unknown.
- A staged M4A with incorrect duration was rejected. Valid transfer, index reload, downloaded-only network isolation and two local seeks without media requests passed.
- The live YouTube reference returned BotVerificationRequired before a ticket was issued. No live playback, seek, format recovery or song download was verified. The tests cannot establish that provider-side interruptions have stopped.

## Search and rendering

Collection search formerly started a worker process per query. It now uses the same persistent interactive client, cancellation and result notification path as song search. Local category dispatch through software frame capture took the following times on a deterministic fixture.

| Category | First frame, ms | Repeat, ms |
| --- | ---: | ---: |
| Songs | 12.66 | 11.10 |
| Albums | 12.42 | 12.67 |
| Artists | 12.30 | 11.27 |
| Playlists | 12.23 | 11.54 |

The live song search probe measured Enter to visible result at 1257.6 ms cold, 410.6 ms warm and 45.8 ms repeated. The existing workflow compares against 0.1.2, not 0.2.2. No live per-category improvement is inferred from fixture timings. A DPI sizing test and existing screenshot checks passed. Covers are capped at 512 px and 5 MiB decoded cache.

## Resources

| Sampled tree working set, decimal MB | [0.2.2](VALIDATION-0.2.2.md) mean / peak | 0.2.3 mean / peak |
| --- | ---: | ---: |
| Idle | 43.35 / 43.36 | 43.61 / 43.63 |
| Library | 47.87 / 69.03 | 48.49 / 69.82 |
| Smoke | 17.21 / 30.02 | 17.27 / 22.39 |
| Combined | 15.58 / 15.88 | 15.73 / 16.00 |
| Import | 18.26 / 31.71 | 18.16 / 31.02 |

Idle private memory averaged 10.62 MB. The brief combined and import probes lasted about three seconds each. The highest sampled working set was below 150 MB, but idle and library exceeded 30 MB. Sustained sub-20 MB playback remains unverified. No private-PC or extended soak tests were run.
