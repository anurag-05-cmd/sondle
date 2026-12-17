> Historical study. Commands refer to archived revisions. For the current experimental build, see [Audio V2](AUDIO-V2.md).

# Sondle engineering report · 15 December 2026

> For the subsequent experimental branch, see the [16 December startup investigation and measured results](INNERTUBE-PERFORMANCE.md).

> Historical comparison at commit 0a7e72a. Later native-only builds removed the reference resolver, provider switch and comparison script. Check out 0a7e72a for the comparison instructions below.

**Decision — retain yt-dlp in production.** Keep the native provider on [experimental/innertube](https://github.com/anurag-05-cmd/sondle/tree/d667e1adfa61). Reliable resolution, playback and measurable latency gains on representative authorized recordings remain release gates.

## What changed in production

The shipped Preview 8 source is [b69b418](https://github.com/anurag-05-cmd/sondle/tree/b69b418a946b524eedddf78ecefeb0941d41328b280461b696f0744994c492bd). The production player lives on [sondle-upgrades](https://github.com/anurag-05-cmd/sondle/tree/sondle-upgrades), with packaging and publication kept separate. The latest source changes are candidates. No release tag, updater manifest, installed application or public downloads changed during this investigation.

| Commit | Scope | Result |
| --- | --- | --- |
| 7ad3445 | Spotify | Track, album and playlist URLs and URIs, localized and embed links, bounded short-link handling, credential-free title preview and canonical link. PKCE uses the configured loopback port 8000. |
| 3360fc6 | OAuth | Reject ambiguous callbacks and slow or incomplete requests. Request the account picker, distinguish provider registration failures, retry one rejected authorized read per transfer and recover from expired refresh grants. |
| c022f30 | Desktop | Removed listening rooms and playback interception. Kept playback restoration and browser callbacks. |
| ab49821 | Windows callback | Use a blocking accepted socket with bounded timeouts. Read the complete header block before replying and closing. The regression test splits headers across writes. |
| f330b74 | Access guide | Documented administrator setup, data limits and public verification gates in [ACCOUNTS.md](https://github.com/anurag-05-cmd/sondle/blob/sondle-upgrades/docs/ACCOUNTS.md). |

### Identity and transfers

Three public Spotify oEmbed endpoint checks returned HTTP 200 with a title, one per content type. These checks used sample links outside the player. Parser tests cover invalid hosts, URL credentials, invalid IDs and redirects. No live shortened link, private list or OAuth grant was verified. oEmbed supplies a preview. It cannot enumerate a playlist or identify a recording reliably from the title alone. Authenticated metadata transfer checks ownership for playlists and saved-library membership for tracks and albums. Readability and permission to transfer are separate decisions. An album is read in provider order. The sequential matcher preserves repeated positions, checks artist, recording title and duration, prefers the matching album, and lets the user accept partial results before saving.

[Spotify access tiers](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers) require a Premium app owner for Personal access. Personal is restricted to the owner plus five listed users. Public use needs a registered and verified business and Spotify approval. The current build lacks an eligible public client. The read-only flow remains available for eligible configured clients. No Spotify playback, subscription or access workaround was added. See [policy](https://developer.spotify.com/policy), [December endpoint changes](https://developer.spotify.com/personal/documentation/web-api/references/changes/december-2026) and [library membership](https://developer.spotify.com/personal/documentation/web-api/reference/check-library-contains).

The Google Desktop client remains in External Testing. Only listed users can grant YouTube read-only access. A verified domain, public app and privacy pages, consent screen, scope justification, a review video demonstrating each use, production audience and successful sensitive-scope review are still required for unrestricted distribution. Review YouTube policy compliance before submitting. Live sign-in, switch, refresh after restart, revocation and non-tester access remain unverified. The test suite exercised loopback state and path validation, rejection and cancellation, and Windows credential storage. Credentials stay out of the music library and renderer. Disconnect locally, then reconnect to switch. Revoke separately in the provider's account settings. See [desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app) and [verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification).

### Sessions removal

Removed the room panel, settings row, callbacks, participant and code state, invitation handling, LAN discovery, UDP port 43718, encrypted packets, shared playback and queue controls, speculative room work, screenshots in the current capture list, room tests, probe and direct chacha20poly1305 dependency. The original code is preserved in Preview 8 history. Historical release documentation and screenshots still describe that release. The ordinary playback engine in src/session.rs, session.json, OAuth loopback, backup credentials and playback queue remain. No replacement networking was added. The new combined memory fixture excludes LAN activity.

## Branch audit

Compared commit reachability with the released source, the default branch and the active development line. Inspected unique file changes and the open pull request. GitHub now has seven branches including the new experiment.

| Branch | Decision |
| --- | --- |
| main | Retained. Default branch and release publication history. |
| sondle-upgrades | Retained. Validated player source. |
| sondle-desktop | Retained. Draft [PR #1](https://github.com/anurag-05-cmd/sondle/pull/1) uses this head. |
| sondle-windows-validation | Removed locally and remotely. Head ec37f8d was identical to sondle-desktop, had zero unique commits against production and had no open PR. The connector confirmed its absence after deletion. |
| releases/windows-preview-5 | Retained as a historical release reference. Zero unique commits against Preview 8. |
| playback-checks | Review before deletion. Seven unique commits with a comparison workflow, despite later packaged tests. |
| sondle-preview8-integration | Review before deletion. One unique commit containing the integration workflow, early history implementation and manifest changes. |
| experimental/innertube | New. Based directly on f330b74. Incorporated the production callback fix ab49821 in 0a7e72a. No reverse merge. |

The original checkout's local/profiler has a distinct profiling commit. Keep it for review. The local/windows-preview-publisher and local/windows-preview-2 through -5 release references were protected. All 14 patches at the tip of that local series have equivalents on main. The archived local source branch archive/preview8-local preserves the old workstation history and the previously uncommitted Preview 8 files. Its final tree is identical to b69b418. The separate staging checkout contains local equivalents of the connector-created commits. Git patch comparison found all four production patches and seven experimental patches already present upstream. No force push or history rewrite was used.

## Provider audit and design

The Slint desktop uses the shared Rust entry point and persistent queue. Studio runs catalogue operations in a separate copy of the executable. RustyPipe handles song search, artist and collection metadata. yt-dlp handles desktop audio selection and streaming, an explicit caption lookup, and legacy diagnostics including metadata search, ticket resolution, staging and version queries. A generic reference to “YouTube” in the UI does not imply a yt-dlp call.

* The earlier [innertube-rs spike](https://github.com/anurag-05-cmd/sondle/blob/v0.2.4/spikes/innertube/README.md) was retired from automatic adoption in 4de560b. It embedded QuickJS, and its 65 MB provider gate reserved only 25 MB for the rest of the then-target app. The historical notes record successful fixed-video resolution with a RustyPipe sidecar and failures on search-selected music. They require HTTP 206 beyond the first MiB plus 4,096 non-silent finite PCM samples. The separate spike compared full Music parsing with lighter search. Its historic peak values could not be recovered from this repository’s push checks. No new measurements are attributed to that spike.
* [dfbdd97](https://github.com/anurag-05-cmd/sondle/commit/dfbdd97) reproduces HTTP 206 followed by mid-stream 403. An initially valid URL cannot establish full playback. Expired authorization, unavailable signatures and an access refusal cannot be distinguished reliably by a 403 alone. Renew known expirations proactively. Treat denials as terminal. The [earlier transport](https://github.com/anurag-05-cmd/sondle/commit/0a5a9c5) already provided bounded reads and cancellation. Keeping it avoids a second decoder or an unbounded media cache.
* [OpenTune](https://github.com/justshivv/Opentune) is a GPL-3.0 Android project. Its architecture and runtime are unsuitable for direct adoption here. [RustyPipe](https://docs.rs/crate/rustypipe/0.11.4) is already a GPL-3.0 catalogue dependency. Review the existing distributed binary's license obligations separately from the MIT root license. No new code was copied from either.
* [r-dlp](https://docs.glyph.my/components/r-dlp) is a focused resolver. Its [0.3.3 manifest](https://github.com/glyphmusic/r-dlp/blob/HEAD/Cargo.toml) declares MIT and Rustls, Tokio, reqwest and serde. Its warm server mode and fallback illustrate why a cache hit, network resolution and playback must be measured separately. Sondle reuses native TLS and needs no additional resolver service.
* [YouTube's API policies](https://developers.google.com/youtube/terms/developer-policies) and private endpoint instability are material risks. This experiment is limited to authorized inputs. A YouTube Data API grant confers no audio permission. No Google token, extracted browser cookie, alternate client impersonation, signature deciphering, DRM workaround, verification bypass or retry on HTTP 403 was added.

### Parity with the deployed path

| Capability | yt-dlp reference | Native branch |
| --- | --- | --- |
| Input | Explicit video ID or yt: reference | Also recognizes ordinary YouTube, Music watch URLs and youtu.be in media input. Invalid IDs rejected. |
| Catalogue, albums and playlists | Studio uses existing RustyPipe worker | Same worker retained. It can start a separate Sondle process. No new catalogue runtime. |
| Metadata | CLI metadata plus existing catalogue | Bounded player JSON, validated video ID, title, author, duration and trusted thumbnail hosts. No album inferred from video text. |
| Format selection | Prefer HTTPS 140 then compatible AAC-LC M4A. Full resolver can use QuickJS. | Prefer direct 140 then highest compatible direct AAC-LC up to 512 kbps. Ciphered-only, protected and unsupported media fail explicitly. |
| Playback | Bounded pipe, decoder and recovery | Explicit native mode resolves a ticket inside the player, uses the existing seekable range reader and decoder. No automatic provider fallback. |
| Signed URLs | Resolver owns signatures and transfer | Never logs a ticket. A four-entry memory cache keeps tickets with explicit expiry for at most 90 seconds of reuse, with a 30-second margin. Stale entries are evicted on lookup. |
| Resume and interruption | Verified prefix recovery and indexed seek | 64 KiB range blocks, timeouts, bounded transient retry and pre-expiry renewal. Exact length, matching strong ETag and bitrate/duration continuity required. Missing validators or an expired ticket returning 403 stop playback. Live CDN compatibility is unproven. |
| Cancellation and prefetch | Managed process and one speculative transfer | Abortable bootstrap, player and range requests. One speculative metadata request at a time. No speculative media download. Cancellation also applies when queue choice changes. |
| Captions | Explicit subtitle manifest via yt-dlp | Only already supplied JSON3 caption URLs in the fresh native cache, subject to existing language, origin, ID and duration checks. No silent helper launch. LRCLIB and local LRC remain separate. |
| Restricted and authenticated media | No connected-account audio OAuth grant | Same separation. No authenticated playback added. Private, login-required, rate-limited, protected and unavailable content cannot be treated as successes. |
| Legacy tools | Separate CLI search, staging, update checks, pipe diagnostics | Reference commands preserved and still invoke the original helper when explicitly selected. No claim of complete CLI parity. |

The existing lean Rust session now reuses an HTTPS client and a current-thread runtime for bounded bootstrap and player requests. It permits one idle connection per host and no automatic redirects. Limits are 2 MiB for bootstrap and 1 MiB per player response. Cancellation shares the transport guard. The release manifest and dependency lists are unchanged between production and experiment. The shared backend is lazy. The range reader still uses its own existing runtime per active source.

## Validation and resource measurements

The Windows 2025 release jobs are the primary evidence. See [Preview 8](https://github.com/anurag-05-cmd/sondle/actions/runs/49573149710), [initial production f330b74](https://github.com/anurag-05-cmd/sondle/actions/runs/49587966572), [production ab49821](https://github.com/anurag-05-cmd/sondle/actions/runs/49598490940) and [experimental 0a7e72a](https://github.com/anurag-05-cmd/sondle/actions/runs/49598560947). Each comparison uses one job per revision. The hosts are separate GitHub runners, so small differences do not establish causation.

| Windows release workload | Preview 8 | Production | Experiment |
| --- | ---: | ---: | ---: |
| Player bytes | 32,525,824 | 32,230,912 | 32,303,616 |
| Idle mean working set, MB | 46.79 | 46.60 | 46.54 |
| Idle peak private bytes, MB | 12.61 | 12.43 | 12.15 |
| Idle peak player / tree, MB | 46.80 / 46.80 | 46.62 / 46.62 | 46.55 / 46.55 |
| 1,000 likes peak player / tree, MB | 45.37 / 45.37 | 45.29 / 45.29 | 45.33 / 45.33 |
| Local playback smoke peak player / tree, MB | 17.62 / 19.84 | 17.54 / 22.06 | 17.57 / 26.57 |
| Combined fixture peak player / tree, MB | 16.63 / 16.63 | 16.33 / 16.33 | 15.82 / 15.82 |
| Playback smoke mean player / tree, MB | 16.80 / 16.81 | 16.74 / 16.77 | 16.76 / 16.78 |
| Playback smoke peak tree private, MB | 4.14 | 5.00 | 5.53 |
| Playback smoke native CPU, % | 0.131 | 0.13 | 0.174 |
| Idle native CPU, % | 0 | 0.026 | 0.026 |

Working sets and private memory use decimal MB. The profiler samples the player and its descendants approximately every 50 ms. Shared pages can count in multiple processes and short peaks can be missed. CPU is process time of the native parent normalized by elapsed time and logical processors. Idle and library each use a three-second warm-up and 15-second observation. The local WAV smoke test lasts about 27 seconds and the combined fixture about three seconds. The latter changed when room traffic was removed. None of these workloads includes live remote audio resolution. The local playback mean cannot be used as a sustained streaming measurement.

The first production candidate f330b74 measured 32,226,816 bytes, 46.89 MB idle mean and 22.46 MB peak smoke tree memory. An [experimental rerun](https://github.com/anurag-05-cmd/sondle/actions/runs/49593450328) revealed an intermittent Windows socket reset in its shared OAuth callback. The final production revision ab49821 handles fragmented browser headers and passed a split-write test. Its binary was 294,912 bytes smaller than Preview 8. Its idle mean fell 0.19 MB. The smoke peak tree increased by 2.22 MB while the parent peak fell 0.08 MB and the tree mean fell 0.04 MB. This suggests a brief child contribution. Equivalent repeated runs with per-child attribution are needed to isolate it. The GUI was above the 30 MB goal. The 20 MB steady-state streaming target, absence of idle regression and the 150 MB limit under combined real-world use remain unproven.

A separate five-second local Preview 8 idle sample averaged 38.64 MB and peaked at 38.68 MB across 98 samples. Local library peak was 42.79 MB. Automatic approval review interrupted the local playback benchmark due to a possible external telemetry connection. Excluded that sample. This does not establish that the player sent telemetry. The workstation lacked the MSVC linker. Use Windows CI for the comparable builds.

Production passed all three jobs, including formatting, strict Clippy, 88 engine and 88 Studio Rust tests, Windows UI snapshots, restoration, keyboard and dragging checks, Worker tests, updater signature and tamper checks, and installed and portable fixture playback. The ordinary live YouTube test was ignored. No hardware output was available for audible verification. These regressions cover local playback, the queue, library, matching, lyrics, history and backup behavior in fixtures. No real cloud write, provider sign-in or public update was required or performed. The installed and portable tests use controlled media and resolver responses.

The experiment passed all three Windows jobs, including 93 engine and 88 Studio Rust tests, one ignored live test and strict Clippy. The local Python suites passed 25 CI tests and four historical measurement checks. The desktop artifact grew by 72,704 bytes (0.23%) over production without changing Cargo dependencies. The experimental local smoke peak rose another 4.51 MB across the tree with little change in the parent peak. Investigate child lifetimes and repeat on the same physical host. No sampled standard fixture exceeded 150 MB. The packaged resolver remained yt-dlp 2026.12.12.

| Final Windows player | SHA-256 |
| --- | --- |
| Production | `6c3a5d910452125f016e3b65d96c242d86dd8e9767592121471f12d6256e9217` |
| Experiment | `7e2028be01b189d43c96226ca79d6f43f68d54b7d6a534f8e2207836babaa35d` |

### Live comparison on the same Windows runner

[Job 152744953691](https://github.com/anurag-05-cmd/sondle/actions/runs/49598560947/job/152744953691) ran the complete experimental portable binary twice with the same Blender Foundation Big Buck Bunny reference, native first. The benchmark ran to completion. **Neither resolver obtained a playable ticket.** Its output records the failures even when the diagnostic command exits normally. A passing job means the test harness ran successfully.

| Result from failed attempts only | yt-dlp | Native InnerTube |
| --- | ---: | ---: |
| Cold resolution successes / attempts | 0 / 1 | 0 / 1 |
| Terminal result | BotVerificationRequired | BootstrapMissing |
| Sampled process interval, seconds | 1.875 | 0.375 |
| Samples / incomplete | 36 / 0 | 8 / 0 |
| Player peak working set, MB | 9.11 | 14.44 |
| Whole tree peak working set, MB | 101.92 | 14.44 |
| Whole tree peak private memory, MB | 74.72 | 3.34 |
| Parent CPU, normalized % | 0.208 | 4.167 |
| Counted resolver requests / response body bytes | No subprocess counters | 1 / 2,013 |

The native HTML bootstrap did not supply a recognized Music client version. It stopped before sending a player request. The specific cause is unknown. The reference received a verification challenge. Neither was retried with different credentials or a disguised client. The sampled intervals cover failed processes, exclude the tail after the final sample and cannot be interpreted as successful startup or speedup. CPU excludes helper processes. The native resolver counted application body bytes, excluding headers, TLS overhead and media. No valid cross-provider bandwidth comparison is available. No helper was observed in the failed native attempt. Process counts during successful playback remain unverified.

| Qualification target | Evidence and disposition |
| --- | --- |
| Cold under 1,000 ms, warm under 500 ms | Zero valid latency samples. No p50 or p95. Warm tests were skipped on failure. |
| Click to audible audio | No successful live playback or physical Windows audio endpoint. No first-PCM sample either. |
| Prefetched transition under 150 ms | Ticket-only prefetch implemented. Live transition timing unavailable. |
| 100 diverse recordings | One licensed reference attempted. No authorized 100-track manifest was available. The 100 synthetic metadata/cache cases only exercise parsing and limits. |
| Full-track completion and long-duration stability | Zero headless live decodes attempted after failed resolution. No full-track rate, sustained RAM figure or growth slope. A six-hour synthetic duration exercises metadata only. |
| Seeking, expiration, rapid switching and network recovery | Tests exercised range seeks, repeated seek coalescing, in-flight cancellation, cache expiration, malformed expiration and denial paths. Real CDN renewal, rapid live skips and recovery after a genuine interruption remain unverified. |
| Authenticated playback and playlist behavior | Library permissions are separate. No authenticated media route. Ordering, repeated queue positions and playlist drag passed fixture tests. No authenticated live playlist transfer. |

### Interruption replay

The Windows executable passed all 12 controlled loopback transport scenarios. Reset, temporary unavailability, timeout and slow transfer each reproduced the exact 8,388,627-byte payload in 132, 130, 130 and 129 requests respectively. Denial, rate limit, ignored range, wrong range and changed identity each stopped after the first valid 65,536 bytes. A missing ETag yielded no bytes. Exhausted retries stopped after four requests. The clean AAC decode matched the on-disk sample count, rate, channels and peak. These checks establish behavior against a controlled server. They cannot establish how often a live CDN supplies the required validators.

## Reproduce on Windows x64

Use the same MSVC toolchain, power plan, network, output device and quality settings. Follow the repository build instructions for installed prerequisites. Use the experimental checkout for comparisons and the corresponding checkouts for historical size and memory. Keep the Studio lockfile from the studio-live-lockfile CI artifact for repeatability. If unavailable, generate it once and record its hash. A new resolution can introduce version differences.

```powershell
cargo fmt --check
cargo clippy --locked --features catalog --all-targets -- -D warnings
cargo test --locked --features catalog --lib --bins --tests
python -m unittest discover -s ci -p 'test_*.py'
python -m unittest discover -s spikes/innertube
Push-Location prototypes/studio-slint
if (!(Test-Path Cargo.lock)) { cargo generate-lockfile }
Get-FileHash Cargo.lock
cargo fmt --all -- --check
cargo build --release --locked --bins --features live,catalog
cargo test --release --locked --bins --features live,catalog
cargo clippy --release --locked --all-targets --features live,catalog -- -D warnings
Pop-Location
$player = Resolve-Path 'prototypes/studio-slint/target/release/veloce.exe'
python ci/check_budget.py $player --combined --seconds 15
python ci/test_resumable_transport.py $player
```

Use the complete extracted portable candidate from the experimental run for the next steps. Its helpers must be present. Run from the repository root, replacing the example paths. Use a clean test account and an approved test corpus. Do not pass cookies, passwords, secrets or private library exports.

```powershell
$player = Resolve-Path 'C:\bench\Portable Sondle\sondle.exe'
Get-FileHash $player
python ci/compare_resolvers.py $player --blender --full
python ci/compare_resolvers.py $player --authorized-ids 'C:\bench\approved.txt' --full --timeout 7200
$env:SONDLE_RESOLVER = 'innertube'
& $player
# Close the first instance before switching.
$env:SONDLE_RESOLVER = 'yt-dlp'
& $player
Remove-Item Env:SONDLE_RESOLVER
```

The default remains yt-dlp. The [comparison script](../ci/compare_resolvers.py) accepts 1–500 distinct authorized IDs, one ASCII ID per line. Use at least 100 distinct recordings for qualification. It alternates order and runs each provider in an isolated profile. Cold means the first resolution in a fresh process, excluding process launch. Warm repeats the same ID in the same process. The reference ticket command selects format 140. Native can choose compatible AAC when 140 is unavailable. Check bitrate and format before including a pair. A native warm hit can be a memory lookup. The script prints median and nearest-rank p95 on successful rows only. Keep denominators, failure classes and skipped items alongside timing. A non-item failure stops further tests for that provider. An access denial is a stop condition.

The full flag starts a fresh headless engine only for successful pairs of cold and warm calls within that provider. The runner checks the provider label and duration-verified completion. First PCM measures decoded samples. An audible click-to-sound test needs simultaneous UI input timestamps and audio capture on an actual endpoint. For gap measurements use two adjacent known waveforms, compare sample boundaries, and test cache misses separately. Repeat rapid skips, pause, seek near start and end, interrupt the network and let tickets expire during long recordings. Capture process-tree memory over multiple hours. For network totals use a controlled test network with request counters and per-process byte accounting. Never publish signed URLs or raw authorization data.

## Recommendation

Keep the reference resolver and avoid a production merge. Require provider policy clearance, successful live playback on the agreed corpus, comparable quality, direct validation of seek and renewal on the real CDN, an extended stability run and measured audible startup and transitions before reconsideration. Resolve any GPL distribution obligations for the existing catalogue separately. Neither account connection grants additional playback rights. Public authentication approval and resolver qualification are independent release decisions.
