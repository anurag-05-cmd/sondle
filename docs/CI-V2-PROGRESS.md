# Next Audio V2 builds

Base 683bfab differs from Experimental 4 (51103de) only by its results report. Stable reference b59845e. No AGENTS.md found. Ship only isolated prereleases after Windows validation.

- 5 implemented. Windows run 50286525150. RFC 9111 private freshness, nonblocking cancellation, telemetry, loopback, targeted failure matrix.
- 6 implemented. Offline probe in 50288385602 caught token attachment before mode validation. Corrected in 852e8d3, run 50289370214. Local 86 tests, both Clippy targets, nine network profiles per codec. Visitor and ticket reuse, staged queue preparation, transport comparisons.
- 7 implemented. Index warming, 100 ms scrub dwell, adaptive fill and lazy page allocation. 87 local tests. Four synthetic layouts each required one cold request and no requests on prepared release.
- 8 pending. Prepared transitions, resampling, desktop measurements and endurance.

Launch initializes Slint and the experimental profile. Selection edits an existing queue or starts GuiPlayback. Device startup overlaps the first native preparation. Manual replacements cancel the cursor. Natural advance follows drain and completion validation. Pause gates the consumer. A seek supersedes pending media reads, selects a verified anchor, resets decoder and DSP and publishes a new epoch. Device loss and failed transport terminate with the selection retained. Downloads use background slots. Renewal validates the same recording. The catalogue and media provider are separate, with existing recording single-flight and two resolver lanes.

Confirmed defects include unconditional max-age rejection (Exp 4 repeated seek 92.66 ms versus 0.30 ms for unqualified loopback bytes), synchronous preparation drop, and delayed lookahead for manual skips. Transfer delay dominates controlled uncached latency. Live policy, the intermittent stop and endpoint timing remain unverified. HTTP/2 and scheduling changes require evidence. Resolved reqwest 0.12.28 has native TLS and no HTTP/2 feature.
