# Reproduction and validation ledger

All times are measured on Windows x64. No new runtime dependency was added. No fixture audio, external media bytes, user traces, credentials, signed requests or account data are checked in.

## Run the diagnostic

From the repository root with a current Rust toolchain and Windows linker, or use the Windows executable in the investigation job.

```powershell
$env:GITHUB_SHA = git rev-parse HEAD
cargo test --locked --release --manifest-path tools/native-probe/Cargo.toml
cargo build --locked --release --manifest-path tools/native-probe/Cargo.toml
$probe = Resolve-Path tools/native-probe/target/release/sondle-native-probe.exe
& $probe matrix > matrix.jsonl
& $probe soak 500 0 > burst.jsonl
& $probe soak 720 21600 > six-hour.jsonl
```

The matrix and soak are **loopback only**. Exit code 0 and a final PASS record are both required. Each soak iteration opens a new reader, parses a synthetic player response with production code, verifies every returned byte, drains 1,192,138 bytes, checks EOF, then reads 16 KiB at four positions including a return to 1,064,960. The same local server and native pools stay alive. This models repeated reader lifetimes. It excludes the real resolver network hop, queue, decoder and physical endpoint. Wall duration spaces out opens and includes idle time. The last resource sample precedes the final timed sleep. A missing PASS is incomplete.

Optional online controls use fixed public speech only. The probe discards bytes after verification. Run only where access is permitted.

```powershell
& $probe speech > speech.jsonl
& $probe commons > commons.jsonl
```

The separate provider modes paced, drain and jump accept up to 20 authorized recording IDs only in a provider-approved environment. This project has no such native playback grant, so these modes were not run. Never enter a URL, cookie or credential. Each run stops at the first failure. The harness exercises LeanProvider, recording validation, open_playback and ResumableReader. The production desktop additionally owns the lane registry, track preparation and renewal closure. Probe modes do not emulate those desktop-only parts, audio seek accuracy or the user-selected queue. They cannot certify live acceptance.

For fuller numeric events opt into SONDLE_PLAYBACK_TRACE=1 for that diagnostic process and capture stderr separately. Ordinary desktop failure reports remain under %LOCALAPPDATA%\SondleAudioV2\diagnostics, with the existing diagnostic settings and no automatic upload. Share only reviewed numeric reports. The recorder uses a 60 s / 1,536-event detail ring plus 25 summary buckets, 192 KiB per file and at most ten files / 2 MiB. Reports are failure snapshots. Lack of a report provides no positive completion evidence.

Optional offline analysis uses Python as review tooling only. The Rust binaries do not launch these scripts.

```powershell
python ci/stream_reports.py "$env:LOCALAPPDATA\SondleAudioV2\diagnostics" > local-analysis.jsonl
python ci/summarize_transport.py burst.jsonl six-hour.jsonl speech.jsonl
```

Keep diagnostic filenames intact for grouping. The analyzer omits filenames and absolute times. The default output gives the selected summary fields retained for [the supplied Windows reports](evidence/windows-reports.jsonl). Sample events remain local. For V11 the decision matrix was checked against raw chronology, including separate operations inside one seek. Never infer a successful request from the absence of an error.

## Local test record

* The inspected base was 72bf7f7e1e01d7b6c945a7167b2b64d46e7007cc4195ed9184a480b6678e52ed. Original probe tests failed to build because an ignored decoder test imported Rodio. After isolating that test, the new conflicting-header test failed on the unguarded reader with Ok(8). It now passes. To reproduce the red test in a disposable checkout of c0c0dca, remove only the duplicate-field loop from fetch_block and run the probe tests filtered to conflicting_range_headers.
* The measured recovery pair used 10651faaa0ec9220dc2689438e9c1e7391156e99163609e8f50fa53fda930f6b, Rust 1.100.1 x86_64-pc-windows-gnu, release profile, native TLS and LLD. The [control](evidence/control.jsonl) was a disposable archive with only the new 0..=1199 scheduler guard changed to false. Its embedded revision identifies the parent and its build label records the intervention. It stopped at the expected assertion, four small responses versus one. The [unmodified build](evidence/matched.jsonl) passed the same assertion. No controller or HTTP behavior was changed on live YouTube.
* Local supplied binary 436aed835aa6c0475f72d43e7d1e4f468d6037e4f6d13348b77e3dac74f5471b has SHA-256 **7fc9beb34aae1d77f32344b32ca4b887f1653a9d2a1d5bd9745bb39317bc806a**. The subsequent commit 56b4fbf9f8d74fab7142b413359625b9292c474ba906079290af14d5d112a7a1 changes desktop acknowledgement attribution and adds the offline summary script. The probe does not compile the engine. Release probe tests 58 passed, 1 ignored (generated DASH supplied by Windows CI), Clippy with warnings denied passed. The local root suite at 56b4fbf passed 107, with 3 ignored (DASH and two live tests). No desktop GUI or real YouTube test was inferred from the root suite.
* [Final matrix](evidence/matrix-final.jsonl) passed. Two background jobs held permits, a third waited and foreground completed first. On 403 and 429 exactly two requests occurred including the good prefix. There were zero retries and no false EOF. Changed and malformed responses admitted only the prefix. Short body discarded 8,192 bytes, a connection closed before headers and a temporary 503 each recovered on one bounded retry. The reset case models early connection closure, without asserting a TCP RST flag. Cancellation rejected the pending body. All shaped tests checked complete byte patterns and cached backward and forward reads. Fixed header latency 190 ms, 45 ms per 8 KiB, and repeating 5/160/20/80 ms jitter ran independently. No sample is an audio underrun measurement.
* [Raw numeric summary](evidence/numeric-summary.json) uses nearest-rank percentiles, suppressing p95 below 20 and p99 below 100 samples. CPU includes the synthetic server, validation and reporting in the same process. The workloads overlap other build activity. Working set and private commit are distinct. No memory trimming was used.

| Workload | Prefix p50 / p95 / p99 ms | Full read p50 / p95 / p99 ms | Cached 16 KiB read with positioning p50 / p95 / p99 ms |
|---|---|---|---|
| 500 unpaced readers, 436aed8 | 0.820 / 1.332 / 2.351 | 11.579 / 14.054 / 17.023 | 0.042 / 0.065 / 0.113 |
| 3,000 readers in 150 s, 10651fa | 1.255 / 2.988 / 7.607 | 12.182 / 36.109 / 70.501 | 0.034 / 0.063 / 0.112 |

The longer burst used 21,000 requests, 3,576,414,000 verified bytes, one accepted connection, 97 handles and at most two sampled live Tokio tasks. At all 3,000 teardown samples there were zero counted pending and active transfers and zero reserved pages. Median private commit by fifth was 3,035,136 / 4,218,880 / 4,210,688 / 3,948,544 / 3,993,600 bytes. Median working set rose from 8,744,960 to 10,240,000 bytes. CPU was 60.719 process seconds over 150.300 wall seconds, about 40.4% of one core during accelerated test traffic. These are not player targets.

## Authorized online controls

[Speech run](evidence/speech.jsonl) at 10651fa, actual production HTTPS reader, anonymous, stop on the first error. One [public speech FLAC from Whisper](https://github.com/openai/whisper/blob/86098128c0b4f24f0e2aa2994de830614b474227/tests/jfk.flac) plus 20 short WAVs from [Free Spoken Digit Dataset, Z. Jackson et al., CC BY-SA 4.0](https://github.com/Jakobovski/free-spoken-digit-dataset/tree/26eb9aaf76e81b692f806f9140c2d2777410d7a1). All 21 reached validated byte EOF. 38 HTTP/1.1 206 responses, 1,317,541 bytes and zero retries. The first file received 1,152,693 bytes in 18 spans, 2,231 ms to prefix and 3,198 ms total. The WAVs each fit one request. Their p50/p95 to verified prefix was 389/428 ms. This is a persistent-client sample with different files, not a controlled cold/warm speedup or a 20-song test.

An independent [Windows HTTP control](../../ci/speech_protocol.ps1) requested the same initial FLAC span using exact protocol selection. [Both versions](evidence/protocol.jsonl) returned 206 and correct ranges. One sample each cannot rank performance. Locked production Reqwest has default features off and no h2 package, so HTTP/2 was not compared inside Sondle. A second authorized origin, [Wikimedia's public-domain farewell address](https://commons.wikimedia.org/wiki/File:Eisenhower_farewell_address.ogg), returned 206 without an acceptable strong ETag. The [diagnostic trace](evidence/commons-events.jsonl) and [incomplete result](evidence/public2.jsonl) show safe rejection. No validator was relaxed.

## Windows Actions and real-world scope

[First investigation run at 2fe29b9](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092) succeeded, including [probe artifact](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092/artifacts/17975268020), [desktop](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092/artifacts/17975109220), [memory](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092/job/161123074150), [instant](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092/job/161123074267) and [reliability](https://github.com/anurag-05-cmd/sondle/actions/runs/52107017092/job/161123074196) jobs. PR desktop SHA-256 17bfd7200da9fd64ff2cb67e5978973341c2ae54744dffd2bb70e840e9326853. Idle means for 279 samples were 36.76 MiB total working set, 7.27 MiB private working set, 9.13 MiB private commit and 0.105% of one core. Idle tree and process totals matched. Prepared synthetic first mixer pulls had medians of 0.693 ms (manual prefix) and 0.292 ms (decoder ready), six trials each. The 125 cancellation trials gave 7.895 / 15.591 / 19.4 ms. CI used fixtures. Artifact retention is limited.

**Actual new YouTube playback, sustained streaming, live seek and queue workloads, Windows endpoint output and physical latency are UNVERIFIED.** No approved native playback mechanism was provided. [Prior Windows work](../CI-V2-BUFFERING.md) measured a V11 cached PCM seek p95 of 9.78 ms in one matched workload. The supplied V11 logs yield six dispatch-to-callback pairs with a 593–2,438 ms range including early seeks. Several are therefore mixed operations. Never interpret the worker's later output_pull event as the time of first consumption. No candidate is certified against the requested latency, CPU or six-hour live targets.
