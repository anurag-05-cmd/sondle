# Sondle Audio Engine V2 Experimental

This unsigned Windows x64 experiment uses a separate profile. Run the EXE
directly or extract the portable ZIP. The optional per-user installer has a separate application ID.
There is no automatic update. See AUDIO-V2.md for opt-in import. Keep the stable installation.

## Experimental 12 · streaming diagnostics

**YouTube HTTP 403 failures remain unresolved.** This diagnostic prerelease
includes the changes from the [V11 investigation](https://github.com/anurag-05-cmd/sondle/tree/audio-v2-experimental-12/docs/stream-lab).
It rejects conflicting response metadata, corrects the first consumer event
when a seek overlaps startup and adjusts read-ahead after a measured latency
bottleneck. Explicit access refusals remain terminal for the affected ticket.

Failure reports include bounded session history, process age and resource
samples. Use the experimental diagnostics controls to copy a report or open
%LOCALAPPDATA%\SondleAudioV2\diagnostics. Reports stay local unless you share them.

Windows tests use controlled fixtures. Live YouTube streaming and physical
audio output are unverified for this build. The six-hour local transport
test was stopped after 45 minutes and 91 reader lifetimes. Keep your working
installation available. Earlier sections describe historical experiments.

## Experimental 9 · playback reliability

This is a diagnostic prerelease. **Live reliability remains unverified.** Keep your working E6 build available. Native signed playback uses demand reads and one forward transfer. E7 drag, metadata and automatic fill requests are disabled for those tickets. On other sources, malformed optional replies and obsolete read-ahead no longer fail unrelated reads. Changed representations and access refusals still fail closed. Expiry clears old history. A newly validated fresh range can restart history. Explicit no-store remains transient.

The supplied E7 reports show startup 302 responses and later 403s, with no recorded prediction failure. Only tightly validated same-recording HTTPS media redirects are now eligible. The original Location headers were not logged, so those exact redirects remain unverified. The E8 Windows GUI reproduced a 403 during automatic fill after 1,064,960 verified bytes. E6 reached 62.5 seconds before a seek failed. This does not prove a universal byte limit. No tickets, personal data or URLs were retained.

The candidate gates include signed-ticket-equivalent DASH, malformed prediction and obsolete read-ahead, repeated consumer-verified seeks, rollback, refusal and queue tests. Passing generated fixtures cannot establish provider availability. To report another failure, open the experimental diagnostics controls, copy the most recent JSON report and share it manually. Reports stay local.

## Experimental 8

Prepared natural transitions use the existing CPAL stream. Queue history advances at the consumer boundary. Explicit changes can revoke an unconsumed transition. Validation compares a continuous waveform with the same 96,017 frames split across three WAVs. The fingerprint is calculated after the software consumer reads each frame. Tests also check pause, rate changes, single-edit fragmented AAC and WebM with Opus pre-skip and final padding. There is no crossfade. Unknown padding, insufficient preparation, unavailable successors and unsupported layouts can still produce a gap. Edge samples are extended separately for each resampled track.

At 44.1 to 48 kHz the new 24-tap filter produced exactly 48,000 frames for 44,100 input frames. On a local optimized Rust probe, linear and sinc took 0.39 and 1.25 ms per second respectively for a stereo 10 kHz sine. Signal-to-error ratio against the analytical sine rose from 15.03 to 59.86 dB, excluding 32 frames at each edge. The shared bank uses 15 KiB. See ci/resample_probe.rs for reproduction. No global timer or scheduling policy changed.

Run `python ci/loopback_trials.py <exe> results.json --count 10` on a quiet Windows render device to measure dispatch, worker, available bytes, decode, submission, CPAL pull and WASAPI marker detection. The local synthetic probe uses QueryPerformanceCounter aligned to the monotonic playback clock. It reports invalid signals and capture discontinuities separately. It stores numerical results only. Command dispatch excludes pointer processing, and the endpoint excludes physical speaker delay.

See installed.jsonl for isolated profiles on the installed candidate after upgrade. See budget.jsonl for the standalone binary. The UI retains artwork quality and existing bounds on decoded images, pending requests and searches.

## Experimental 7

Scrub movement now offers an uncommitted target after 100 ms of dwell. The engine caches one verified target range at a time, using the original AAC segment coordinates or WebM cue offsets. It continues to play until release. The engine warms missing small indexes, keeps one urgent forward transfer and can gradually fill ordinary tracks up to about 90 seconds ahead after two seconds of healthy playback. Paused seeks keep their separate prepared position. Consumer acknowledgement requires a matching epoch while running. No-store and expired representations are excluded from predictions.

See instant.json for 112 s jumps with zero or 420 ms of preparation on absolute and relative AAC plus front and tail WebM indexes. Movement, network transfer and release time are distinct. A short drag or unsupported index can still require a network request. A 64 KiB transfer at 256 KiB/s alone costs 250 ms before RTT.

On a local optimized Windows cache probe, the original 154-page slab committed 5.91 MB after two pages versus 0.91 MB for lazy storage. Total working set was similar at 4.74 and 4.73 MB. The lazy track eventually held all 154 pages with 4,000/4,000 hits, compared with 3,324 for a 128-page window. At full occupancy it cost 5.97 MB commit versus 5.92 MB and 8.45 vs 5.64 ms per 4,000 page reads in single runs. Slabs remain for tracks up to 1 MiB. Long media retain the rolling window. Process numbers include the harness. Allocator fragmentation was not measured independently. The shared 160-page limit excludes transport staging, including one additional speculative block up to 64 KiB and up to 4,096 cue hints.

## Experimental 6

One anonymous playback visitor is initialized on relevant online search, with a shared connection pool, single-flight initialization and bounded failure backoff. Catalogue identity and credentials stay separate. The existing two resolver lanes, four tickets per lane and recording single-flight are retained. An eligible queue gets one predicted prefix after about a second of stable playback. Near the end the engine can open the indexed decoder against that prefix without further network reads. Promotion checks identity, restrictions and freshness. Local files participate. Direct third-party URLs and page-wide prediction are excluded. Repeat-one uses the normal path. See [Media3 preload prioritization](https://developer.android.com/media/media3/exoplayer/preloading-media/preloadmanager) for a related approach.

The instant.json supplement measures manual skips, a near-end skip and a deliberately abandoned prediction. The 20/60/150 ms by 256/1024/5120 KiB/s network grid uses two exploratory samples per cell in addition to the primary 100-trial matrix. Connection counts come from distinct local client ports. The resolved native-TLS client has HTTP/1.1 and no HTTP/2 feature. No protocol speedup, live session or precise DNS/TLS breakdown is claimed.

## Experimental 5

Positive private freshness now permits reuse within one validated reader. A conservative earliest deadline covers all ranges. Expiry disables historical replay for that reader. Explicit no-store and no-cache permit only forward playback buffering. Ticket renewal requires matching representation, scope headers and pinned format metadata. Cancellation no longer joins a discarded blocking preparation. Run `python ci/loopback_v2.py --measure path/to/player.exe` on Windows with other output quiet for an optional render-loopback check. It plays generated codes and briefly processes the default endpoint mix in memory. No capture is saved. This is a command probe, excluding UI, provider and physical speaker latency. Stages run from dispatch through worker, source, decode, submission, CPAL and loopback. QPC maps WASAPI packet timestamps to the engine monotonic clock. See [Microsoft loopback capture](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording) and [HTTP freshness](https://www.rfc-editor.org/rfc/rfc9111.html#section-4.2).

## Experimental 4 playback reliability

This build keeps the native player and the 5 MiB encoded page limit. It
uses the original file coordinates for indexed AAC seeks. The reader checks
fragment metadata before handing the target to Symphonia. A rejected
fragment keeps its own reason and leaves the index available for later seeks.
A rollback has a separate result. A failure after playback starts keeps the
recording selected with its last confirmed consumer position.

On a generated 240.74 s AAC recording with absolute fragment offsets, the
published Experimental 2 binary needed 13, 17 and 29 requests for fresh
seeks to 91, 120 and 209 s. The development build needed one 64 KiB request
each. The old validator also rejected our prefixed and long-header variants.
These are confirmed fixture failures. The original live traces did not
record enough metadata to identify the specific rejected field.

The old read-ahead decision required reusable history. The new player can
prepare one transient forward range even when reuse is forbidden. In a
paced development run, all 2,199,963 bytes arrived in 10 verified transfers
under no-store. The packaged build must also have every subsequent transfer
ready before decoder demand. See reliability.json for that check, a
three-binary comparison, and per-layout rows of request count, verified
bytes and milliseconds to the software consumer. Counts cover new requests
through submission. Joining a pending transfer can still cost time.

The intermittent one-minute stop remains unexplained. The supplied traces
showed 204 successful 206 responses. There is no evidence in those sessions
of a 1 MiB cutoff or 403 cause. Simulated refusal was terminal with tracing
off or on and with stderr discarded or redirected. Tracing adds stderr I/O.
A different test closed the stderr reader before launch. Experimental 2
timed out with tracing off and exited with code 101 with tracing on. The
patched build completed both. Progress and trace writes now tolerate a
closed pipe. This reproduces a launch-specific failure. It does not explain
the original stop or establish whether tracing helped in a normal shell.

With a local 75–95 ms delay and 512 KiB/s limit, Experimental 2 requested
its second range 0.29 s after launch with ordinary caching and 7.14 s with
no-store. The patched development build under no-store requested it after
0.246 s with tracing and 0.247 s without. All four runs passed 61 s.

## How to share a failure report

1. Launch the experimental EXE normally. Automatic reports start enabled.
2. After an unexpected stop, failed seek or repeated starvation, open
   **Settings → Playback diagnostics → Export latest report**. Choose a new
   JSON filename. Review it before sharing. Nothing is uploaded automatically.
3. **Open diagnostics folder** shows `%LOCALAPPDATA%\SondleAudioV2\diagnostics`.
   **Automatic reports** toggles recording. **Clear diagnostic reports**
   asks for confirmation and removes saved reports in the profile.

The recorder retains up to 60 seconds or 1,536 events. A failure starts one
background writer with a short post-event interval. Nearby failures can
share a report. Reports are limited to 192 KiB each, 10 files and 2 MiB
total. A crash, full disk or force-quit can prevent saving. Operation and
recording numbers are process-local. Events contain numeric timing, playback,
buffer, network and container fields. URLs, library identities, credentials,
queries and audio are excluded.

## Comparison

The stable reference is the 0.2.4 executable published as veloce.exe,
SHA-256 `2ad2f0ac7d03e10333982ae352bb6637676120c7b7ebad88d8b8e37b090ab92b`.
Its digest matches the locally archived candidate. The base main commit is
`50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c`.
The release job attaches comparison.json with hashes in stable, candidate and Experimental 4 order,
100 samples per layout and operation, p50/p95/p99 latency, range counts,
verified payload bytes, cumulative phase timings, accelerated process CPU,
and short active memory samples. The stable and V2 consumer paths differ.
A missing metric is unknown. Software consumption excludes WASAPI and hardware.

### Historical engine and decoder measurements

Windows GNU release decoder microbenchmark, 1,500 identical in-memory
stereo packets repeated six times, 48 kHz, 20 ms. CPU includes checking the
decoded floats. Seek trials reset the decoder and decode five packets, 200
times. The machine also compiled software during the test.

| Decoder | CPU ms/audio s | One core | Private commit B | Peak WS B | Test EXE B | Reset + 100 ms p50/p95/p99 µs |
|---|---:|---:|---:|---:|---:|---:|
| opus-decoder 0.1.1 | 1753.30 | 175.33% | 1335296 | 6078464 | 1532416 | 187220 / 277676 / 320178 |
| libopus via opus 0.3.1 | 3.99 | 0.40% | 1429504 | 5832704 | 1791488 | 317 / 2258 / 8327 |

The first uninterrupted 30 seconds yielded 1,440,000 frames per decoder.
RMS difference was 0.0000100, 89.18 dB relative to native output. Both
peaked near 0.631. Repeating the encoded corpus without resetting the codec
produced over-range native floats at the artificial loop seam. Output is
clamped after DSP. The native decoder's CPU and seek advantage justified
the extra 259,072 bytes in the test binary. These numbers are workload and
machine specific. They establish neither subjective fidelity nor an inherent
difference between Opus and AAC. See codecs.txt for the independent MSVC run.

A local debug build decoded 191.704 s AAC and 180 s stereo Opus over
loopback in 8 and 10 verified transfers respectively. Single delayed probes
at 155 s took 1 / 1 / 2 requests for AAC / front cues / tail cues.
After seeking back to 2 s, the same jumps took zero requests and 1.74 /
3.93 / 3.23 ms to the software consumer. These are individual observations.

The first hosted Windows MSVC run (50124921461, decoder job 154556605620)
measured 6.16 versus 389.41 CPU ms/audio s (0.62% versus 38.94% of a core)
for native versus Rust. Peak working sets were 4,435,968 and 4,489,216 bytes,
private commits 1,236,992 and 1,200,128 bytes, binaries 710,144 and 464,384
bytes. Reset and decode took 612/651/679 and 38,837/40,906/46,628 microseconds
at p50/p95/p99. Relative difference measured 89.18 dB.

## Known limitations

- No live-provider latency, audible gapless transition, physical device
  timing or complete UI parity claim. Verification and rate limits still apply.
- Hierarchical references, complex edits, nonzero composition offsets and
  unusual channel layouts need additional corpus testing. Unindexed remote
  jumps have a transfer ceiling. Unsupported seeks can roll back or stop
  with the item selected. Uncommon ratios retain linear interpolation.
- Cached bytes are private to one open representation. Reopening a queue
  can require new HTTP requests. Download ownership and credentials are
  deliberately excluded from stable profile import.
- The resource targets remain objectives. A cache cap does not cap the whole
  process. The 5-second active sample does not establish long-term stability
  or idle memory. Device changes can require reopening the output.
