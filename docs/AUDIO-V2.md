# Sondle Audio Engine V2 Experimental

Based on main at `50aba5f5f751144caf7c8a246965febde3db5158ed2eab194f62e24172e2143c` (0.2.4).
The portable application uses %LOCALAPPDATA%\SondleAudioV2 and a separate
Windows Credential Manager namespace. Updates are manual via experimental
prereleases only. To import an existing stable library and settings on first
launch, set SONDLE_V2_IMPORT=1 in that process environment. The source file
is opened read-only. Download ownership, cloud associations, update state and
credentials are excluded. Reconnect services explicitly. Remote account changes
after reconnecting affect the same account.

## Ownership and latency

Slint retains the existing playlist interface. Queue edits take the playlist
lock before the command lock. The mailbox has a single action, pause bit,
seek slot, volume and DSP profile. A replacement interrupts the old source.
A deferred seek carries the recording identity. The engine thread owns
the active decoder, resampling phase, DSP, transport cursor and PCM producer.
The callback owns the consumer. The state machine maps opening, preparing,
buffering, seeking, playing, paused, recovery, end and failure to the existing
snapshot vocabulary. Snapshot position reads only the active epoch through
a sequence counter. Paused preparations expose an anchor until consumption.

The startup path races device creation with a bounded provider preparation.
Resolver sessions and HTTP jobs use a shared Tokio runtime (two workers,
four blocking threads). Three admitted transfers include at most two
background transfers. A source has one pending verified range and one
forward job. A separate speculative slot can warm a verified index, a
scrub anchor, or nearby audio. A matching read joins an existing job.
Private HTTP freshness uses Date, Age, response delay and the strictest
deadline. Stale bytes are refetched. Ticket expiry is checked independently. A distant seek can
take a foreground slot. TCP connect, stalled read and whole-request deadlines
are 3, 4 and 12 seconds. Retries are limited to transient errors. HTTP
status, full range length and a strong validator or provider-pinned revision
must match before admission. Cache ownership never crosses a representation.
The resolver checks format, ID, length, revision and ticket before renewal.

The engine uses 32 KiB pages with 160 global credits. Tracks up to 1 MiB use
a slab. Larger ordinary tracks grow lazily to the shared limit. Both retain
a bitmap and exact coverage within pages. Long recordings use at most
128 pages and preserves the first two pages and active neighborhood. A
speculative recording keeps only a prefix. Staging is separate (normally
16–64 KiB startup, 64 KiB seek and up to 256 KiB sequential, Commons up to
512 KiB, plus one 64 KiB speculative block). Download history is disabled. Index metadata and parser allocation,
allocator slack, TLS, stacks and the UI are additional process costs.
Cache restrictions disable replay. The active consumer can still request
one forward range for immediate playback. Watermarks account for bitrate,
recent elapsed transfer time and throughput, clamped to 64–256 KiB.
There is no new disk cache. An explicit refusal prevents new requests.
Playback can drain already verified active bytes without retrying a denial.

For fragmented AAC, validated sidx references permit binary search. Track,
timescale, bounds, tfdt, signed trun deltas and explicit or implicit tfhd
bases are checked. A sparse free box fills the skipped interval so absolute
sample coordinates remain valid. Within an anchor the demuxer is reused.
The validation scan is limited to 32 boxes and 64 KiB. A single unit-rate
edit can trim priming. Missing tfdt uses the indexed timeline. The reference
model follows [ISO/IEC 14496-12](https://www.iso.org/obp/ui/#iso:std:iso-iec:14496:-12:ed-8:v1:en)
and [MOV demuxer handling of tfhd](https://ffmpeg.org/doxygen/trunk/mov_8c_source.html).
[Media Source Extensions](https://www.w3.org/TR/mse-byte-stream-format-isobmff/)
uses a narrower relative-addressing profile. Provider ranges can extend
the index probe on demand. Symphonia handles conventional sample tables,
WebM Cues and progressive discovery. Its internal lookup complexity can
vary. When a full index is absent, new network reads stop after 32 urgent
ranges or four seconds between checks. No bitrate extrapolation. On a failed
seek the engine attempts the prior consumer anchor, retaining queue selection.
AAC has a 25 ms preroll target and Opus 80 ms. Verified positions are
reported separately from software pulls.

A 48-slot rtrb queue holds 512 stereo frames per block, about 194 KiB.
The producer resamples, applies speed, DSP and gain, and stamps each block.
CPAL consumes only eligible frames, retaining a partial block and emitting
silence on underrun. Only the consumer discards old blocks. Output persists
across seeks and natural queue changes. On healthy playback a single
lookahead can resolve, fetch a prefix and open a decoder. After validating
the previous recording, the producer can append up to six blocks from
the successor with a reserved epoch. Its decoder, DSP and resampler
continue from that exact position. A queue mutation can disarm the
transition until the consumer switches epochs at the first new block.
The engine or next snapshot commits playlist history exactly once.
If unprepared, the queue drains first. The diagnostic headless path
uses the same consumer.

The 147/160 input step for mono and stereo uses 160 phases of a
24-tap Lanczos-windowed sinc kernel. It needs 12 frames of lookahead
and flushes its remaining samples once. Other ratios use interpolation.
Single-rate DASH edits can trim both ends. WebM playback honors OpusHead
pre-skip and a bounded observer for positive DiscardPadding on a final
unlaced BlockGroup at a known cluster end. It never reads ahead itself.
Complex edits, unknown-size clusters, laced padding and unmarked encoder
silence do not have a sample-accurate guarantee.

The dispatch-to-output trace separates worker wake, index, request start,
response headers, verified body, decode, submission and first pull.
Connection setup is included in time to headers. The bounded batch reduces
worker delay, binary lookup avoids fragment enumeration, connection pooling
reduces setup, and a page hit eliminates transfer work. Output delivery is
still limited by the host callback period and endpoint buffering.

## Reproduction

The branch-only Windows workflow builds the Slint executable once, runs
desktop and Rust checks, compares it with the SHA-pinned stable release,
runs playback stress and packages the verified hash. The release job alone
has write permission. Its tag is outside the stable updater's accepted
version prefixes. Download comparison.json and codecs.txt with the build.
For local testing run cargo test --locked --features catalog --lib --bins
--tests. ci/opus-bench builds separate release binaries with features native
and rust. Run native with generate, then each binary with an output PCM file.
ci/audio_v2.py consumes packets.bin and the two executable paths.
