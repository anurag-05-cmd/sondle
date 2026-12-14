# Windows candidate verification

Built from [bcb509b](https://github.com/anurag-05-cmd/sondle/commit/bcb509bf6cef332551021a23785171c17208650c3b7c8a96b08aa2beddca0164) on the sondle-upgrades branch. [Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49378772771) passed. No tag, public release or cloud deployment was created.

## Acceptance decision

Hold public rollout. Native idle exceeds 30 MB. The tests do not establish a 150 MB maximum under live concurrent workloads. The packaged build has no account origin or update verification key. The settings page explains these limitations.

## Local measurements

Both packages were extracted after checking the CI archive digest and both levels of SHA-256 manifests. The packaging-only baseline is from [the earlier run](https://github.com/anurag-05-cmd/sondle/actions/runs/49373348194). Both use the same pinned yt-dlp and QuickJS builds. All values use decimal MB.

| Workload | Native mean before → after | Tree peak before → after | Tree private peak before → after |
|---|---:|---:|---:|
| Idle window | 49.80 → 49.89 | 49.80 → 49.89 | 10.74 → 10.78 |
| Library with 1,000 likes | 39.53 → 39.67 | 39.56 → 39.71 | 12.38 → 12.33 |
| Offline smoke | 16.09 → 16.26 | 27.33 → 27.76 | 5.57 → 5.44 |
| Device playback transition | 17.68 → 18.02 | 18.92 → 19.74 | 4.49 → 4.46 |
| Resolver version | 9.71 → 9.71 | 85.84 → 86.21 | 51.56 → 51.28 |
| Combined offline probe | — → 15.54 | — → 23.50 | — → 6.21 |

Native and tree values in the first two columns are resident working sets. The last column reports private commit. All samples were complete. Both idle runs averaged 0.007% of system CPU. The packaged executable is 27,310,080 bytes. The unsigned setup is 33,621,007 bytes and the portable ZIP is 35,373,083 bytes.

To investigate the idle miss, two more alternating launches of each build were sampled after five seconds at scale 1. Windows QueryWorkingSet reported 36.45 MB of resident pages in both candidate launches, including 27.49–27.50 MB of shareable pages and 8.95–8.96 MB of private resident pages. Baseline resident pages were 35.94–36.11 MB. The smaller private portion does not satisfy the total working-set target. Both repeat runs still exceeded 30 MB.

The main table contains one Windows run per build and workload. The variation in repeat measurements exceeds several of the observed changes. The original user-provided binary separately measured 37.22 MB mean native idle with the system scale. Differences in mapped DLLs, graphics allocations, cache temperature and scale can affect working sets considerably. Private commit is reported separately. No working-set trimming or process-tree exclusions were applied.

The idle and library probes sample for 15 seconds after a three-second warm-up. Library uses 1,000 synthetic metadata records and one playlist. Smoke includes offline search, persistence, headless audio playback and transitions. The physical transition runs two short WAV files around a deliberately invalid file and does not establish sustained streaming performance. The resolver probe invokes yt-dlp via Sondle for version reporting only. It is not live playback. The combined probe adds a real mixer, local two-line timed LRC, catalogue fixture search, local ranking and construction of an upload batch. It does not send account data or run against a real streaming provider. CI recorded a 15.78 MB combined tree peak, a 41.05 MB idle mean and a 44.79 MB peak for the library workload.

## Tests and boundaries

- The Windows Studio job passed 48 Rust tests, release-target Clippy with warnings denied, formatting, rendering, window restore, keyboard, drag, queue and local playback probes. The candidate workflow does not rerun every legacy engine or live-provider workflow. Installer and offline replacement memory were not profiled.
- Packaging ran silent installation, same-version reinstall and silent uninstall, checking preservation of a sentinel library. Manual shortcut selection, optional purge, migration across distinct installed versions and clean Windows 10/11 VM tests remain outstanding.
- The signer tests cover valid signatures, tampering, key mismatch and invalid versions. Rust tests check file hashes, failed replacement, simulated launch failure, restoration and preference preservation. Real signed upgrades, power loss and post-launch crashes are unverified.
- Worker tests use real SQLite with a simulated OAuth provider. Two-account isolation, stale writes, retries, tombstones, pagination, logout, expiry and deletion pass. No live Cloudflare or GitHub account was created. Profile linking, full device recovery, large playlist support and live two-device sync still require testing.
- Local timestamp tests cover multiple tags, reverse seeks, offsets, malformed LRC, English, Bengali and Hindi. The multilingual screenshot uses original sample lines in the production component. The sample demonstrates rendering only. Local captures show both Bengali and Hindi glyphs. The bottom keyboard hint is partially obscured by the playback bar at 1488 × 840. Manual click-to-seek, endpoint latency, catalog coverage and provider licensing remain open.
- Synthetic ranking tests exercise relevance, suppression of hidden/skipped tracks, diversity, and the requirement for a positive signal. Live availability, regional/language coverage and long-horizon repetition have not been measured. There is no feature-by-feature causal memory breakdown.
- See [deployment and privacy](../cloud/README.md) and [packaging and updates](UPGRADES.md). Production requires a Cloudflare Free Worker and D1, a GitHub OAuth device client, a pinned public key and protected signing secret, and a redistribution review.