# Decision record and confirmation matrix

[Evidence and source audit](README.md) · [Upstream review](upstream.md) · [Raw tests and commands](reproduction.md)

**D. The project has no established supported YouTube interface meeting these requirements.** This decision is conditional on the present documentation and lack of an approved integration. The immediate HTTP refusal is established. Its policy trigger remains unknown. No V12 release, dependency migration or playback identity change.

### H1. Missing attestation or other authorization caused these 403s — INCONCLUSIVE

* Prediction and procedure. If resolution authorized every byte, an unexpired, successful player response and valid prefix would preclude a later refusal. Check [ticket selection](../../src/providers/youtube/resolver.rs), player status and later media statuses independently against the [documented contract](upstream.md).
* Result. Runs 5 and 7 contain new tickets, verified prefixes, then explicit 403s. The earlier server-clock trial had an empty refusal with no challenge. Sustained authorization from resolution alone is **REJECTED**. The selected private profile has no documented Windows audio-only contract. Supported live acceptance is **BLOCKED**.
* Alternatives and next step. A missing permission, session binding, intermediary, request-context mismatch or other service rule could explain the status. [HTTP 403](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.4) need not include a reason. Only an approved integration and provider-side correlation can identify the decision. Do not substitute credentials, rotate profiles or attempt token fabrication.

### H2. A stale session reaching two hours is necessary — REJECTED

* Prediction and procedure. An old-session-only failure should disappear on fresh visitor initialization. Compare the first observed refusal in each [run](evidence/windows-reports.jsonl). Age a fixture visitor to 1,801 s, cancel its owner, and verify the independent live-in-memory fixture visitor survives without contacting the network. Age tickets across the reuse boundary in [provider tests](../../src/providers/youtube/tests.rs).
* Result. Runs 6 and 7 begin near recorder zero, with fresh player work and denial after 3.355 and 1.164 seconds. Run 5 initialized a visitor late in the process and failed. [Session test](../../src/providers/youtube/session.rs) passed. A long-lived pooled client and an old ticket have different lifetimes.
* Alternatives and next step. A restart effect in other sessions is **INCONCLUSIVE**. A restart also changes connection, resolver, queue and network timing. The reports contain no matched before/after success sequence or OS creation time. Use the new age, worker and ticket counters for future authorized observations. Never automate cycling.

### H3. The transport incorrectly accepts conflicting Content-Range fields — CONFIRMED

* Prediction and procedure. A malformed 206 with two different ranges must publish zero new bytes. Run conflicting_range_headers_must_not_publish_a_block in [ticket tests](../../src/audio_engine/ticket_tests.rs) against the unguarded fetch_block and the [guarded code](../../src/transport.rs).
* Result. First-value lookup originally returned Ok(8). The identical test now returns InvalidData with one earlier verified block. Signed validity, interrupted bodies, ETag, date, redirect, 429 and 403 gates remain in place. Synthetic malformed or changed metadata never counted as completion.
* Alternatives and next step. This is an implementation defect independent of the denial. It concerns a 206 response parser downstream of the status check. A malformed client request causing the specific remote 403 remains **INCONCLUSIVE**. The [protocol control](evidence/protocol.jsonl) verifies both HTTP versions only for a separate public resource. Require an approved request specification before altering production request context.

### H4. Per-recording work accumulates until playback fails — INCONCLUSIVE

* Prediction and procedure. An unreleased permit, task or cache allocation should accumulate across repeated open, read, seek and drop. Exercise [the real scheduler](../../src/audio_engine/scheduler.rs) using 500 immediate reader lifetimes, 3,000 paced lifetimes and a separate six-hour wall-clock experiment. Check every quiescent point against zero for pending, active and reserved pages. Inspect the [numeric distributions](evidence/numeric-summary.json).
* Result. Both short cohorts passed with one observed origin connection per process and 97 handles throughout. The initial private commit increase did not continue monotonically in the longer cohort. The middle-to-last fifths had similar median working sets. These tests do not include live visitor rotation, TLS handshakes, UI or queue background work. See [soak status](soak.md).
* Alternatives and next step. Allocator high-water behavior, idle pool churn and a desktop-only issue remain possible. A missing resource was not observed before a refusal. Require long, approved full-desktop evidence before attributing a restart benefit to resource cleanup.

### H5. Small steps sustain starvation under fixed latency — CONFIRMED in a controlled reader

* Prediction and procedure. With a 2.2 s response delay and 2 s per short step, steady input waits should recur. Keep the same rate, simulated origin, body, consumption cadence, cache policy and response delay. Change only the recovery branch in the [scheduler](../../src/audio_engine/scheduler.rs). Separately change initial headroom while keeping recovery enabled.
* Result. [Control](evidence/control.jsonl) made four small requests, versus [one](evidence/matched.jsonl) with recovery. Blocking after the first two waits fell to zero whole milliseconds over the remaining reads. Increasing initial lead alone eliminated the measured wait in the second enabled trial. Run 3 shows successful slow responses and starvation without any 403. The controlled loop is sufficient for reader delay.
* Alternatives and next step. The field data also show large foreground stalls and seek timing. No V11 report establishes repeated small transfers as the cause of that particular underrun. Reproduce the near-prefix seek in paced desktop CI with fixed positions and per-epoch counters before proposing any change to seek commitment or consumer gating.

### H6. Session or representation context affects CDN delivery — SUPPORTED

* Prediction and procedure. A universal offset or timeout should fail at a consistent boundary across all contexts. Compare the nine V11 failures, V9 and V10 counterexamples, and [earlier matched ranges](../CI-V2-HTTP-403.md). Search for mandatory seek, overlap, redirect or expired-ticket precursors.
* Result. Nine of nine V11 refusals intersect 1 MiB. V9 reached 1,064,959. Different sessions received opposite statuses on the same Cosmos byte span. A refusal can occur on a foreground seek or sequential read, including without a redirect or visible overlap. A universal boundary, seek requirement and fixed 65-second timer are **REJECTED**. This cohort has no unbiased denominator.
* Alternatives and next step. Content, client, time of day, session binding, network path, request count and server state are confounded. Representation length is not proof of identity. The old reports do not expose connection reuse or an authorization decision ID. Preserve anonymized evidence and ask the provider for the approved playback flow and decision diagnostics.

## Architecture gate

| Option | Evidence | Decision |
|---|---|---|
| A. Keep current components | Correct validation, attribution and a repeatable reader stall locally. No contract resolves the remote refusal. | Retain the native engine for supported sources. These fixes alone cannot qualify YouTube. |
| B. Replace selected libraries | [Reviewed projects](upstream.md) require incompatible runtimes on relevant paths, leave delivery to another component, or lack an approved service contract. | No migration justified. |
| C. Different supported delivery | Native HTTP works for authorized speech. Official YouTube embedding does not fit the headless audio-only and zero-WebView constraints. | Reconsider with a supported native audio service or explicit provider agreement. |
| D. Current provider requirements unmet | No documented authority for the production profile and separate audio. Sustained playback has failed across independent sessions. | Selected for YouTube. Hold the release gate. |

## Priorities

1. Keep explicit denials terminal for that ticket. Preserve selected recording, cached-data rules and last confirmed position. Keep raw access data local. Have the integration owner establish a provider-supported contract or evaluate another licensed catalogue.
2. Review the narrowly scoped reader and attribution changes. Compare early-seek demand reads against controllable, authorized, paced AAC before any new optimization. Measure actual consumed PCM, startup stalls, retries and memory separately.
3. Only with approved access, perform 20 matched long recordings across independent sessions and a six-hour continuous packaged Windows test. Include entitled media, previous and new builds, held settings, manual and natural transitions, pause, scrubbing, paced links and endpoint measurements. Stop a ticket at denial. Capture the response decision through authorized provider diagnostics. No release claim until the live and endpoint gates pass.
