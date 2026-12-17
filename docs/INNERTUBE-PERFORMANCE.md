> Historical study. Commands refer to archived revisions. For the current experimental build, see [Audio V2](AUDIO-V2.md).

# Experimental InnerTube playback study

16 December 2026 · Windows x64 · `experimental/innertube`

> Historical experimental measurements. See [0.1.0](releases/v0.1.0.md) for the stable architecture.

## Decision

**Ready for a limited experimental trial.** In the controlled test the original decoder made a median 20.5 media requests before submitting audio. The new reader needed one. At 20 ms of injected server delay, p95 fell from 749 to 44 ms across the same 100 fragmented AAC files. On a real Windows output, the first mixer pull on the Blender reference moved from 1,912 to 571 ms at the median. These numbers answer different questions.

There is no evidence here that Sondle is faster than OpenTune on comparable hardware. The hosted provider check was challenged. One original device run encountered a media denial and two earlier baseline attempts failed during the initial read. Fewer startup requests remove avoidable opportunities for failure, but a response later in playback can still fail. Authorization, wider live coverage, long forward seeks and memory on real desktops remain release concerns.

### Source and build identity

| Role | Revision |
| --- | --- |
| Original Sondle, also the existing experimental prerelease | [c7ac23a1ab29ca2381316f23db67bc46df586ced8cc8b732918835fcf9aadcdd](https://github.com/anurag-05-cmd/sondle/commit/c7ac23a1ab29ca2381316f23db67bc46df586ced8cc8b732918835fcf9aadcdd) |
| Original playback with opt-in traces and queue harness | [80087b73c5fad61ca6f5b04f47ef7fe0a691d11c424c217d20e43d4e4425295e](https://github.com/anurag-05-cmd/sondle/commit/80087b73c5fad61ca6f5b04f47ef7fe0a691d11c424c217d20e43d4e4425295e) |
| Incremental probe, seek and device instrumentation | [e92eb1136859b82fc03f7ee2a935a7a51d5c961828101cb99f1e524c9f22e621](https://github.com/anurag-05-cmd/sondle/commit/e92eb1136859b82fc03f7ee2a935a7a51d5c961828101cb99f1e524c9f22e621) |
| Smaller initial range for pinned native streams | [a5a733e7ffdf843ed82ca7c72cfd160f29e035db3865327cd773c77ebf94cb83](https://github.com/anurag-05-cmd/sondle/commit/a5a733e7ffdf843ed82ca7c72cfd160f29e035db3865327cd773c77ebf94cb83) |
| Ticket retention | [5f987bcfcbc90e86236e5dfe944690f9e94fc3c3a8087c02996140d93e79fb23](https://github.com/anurag-05-cmd/sondle/commit/5f987bcfcbc90e86236e5dfe944690f9e94fc3c3a8087c02996140d93e79fb23) |
| Final player sources and tested CI build | [8fc97157ee3fa9dd5d81ed8508adefc7b89e55d15f4a4a58cc8e4c983019d9b9](https://github.com/anurag-05-cmd/sondle/commit/8fc97157ee3fa9dd5d81ed8508adefc7b89e55d15f4a4a58cc8e4c983019d9b9) |
| Final test tools | [050ca71e8ee81c1906043894790010db0919bf7a0533b5b3ed09494ff4eaeab7](https://github.com/anurag-05-cmd/sondle/commit/050ca71e8ee81c1906043894790010db0919bf7a0533b5b3ed09494ff4eaeab7) |
| OpenTune main | [af9ea0b06671903f01df0b51da3c4b432fc756fd](https://github.com/justshivv/Opentune/tree/af9ea0b06671903f01df0b51da3c4b432fc756fd) |

Both repository heads were checked before investigation. The [previous report](INNERTUBE-REPORT.md) describes an older provider comparison. Its failure times are excluded here. No production changes, release manifests, new player dependencies, runtime services, or copied OpenTune code.

## How the delay arose

The Slint [live callbacks and state](../prototypes/studio-slint/src/live.rs#L2523) dispatch selection through `select_visible`, `play_context` and `play_item`. An existing queue can be edited immediately. A new one starts a [GuiPlayback worker](../src/session.rs#L840). The selection and loading indicator can update before audio arrives. The roughly 125 ms display poll can affect visual feedback. It does not schedule the first fetch. The packaged application's scripted Play All callback dispatched in 0.23 ms, started its worker at 0.50 ms and opened the device by 201.6 ms. A quiet local WAV reached submission at 217.3 ms and the mixer at 220.3 ms. This is one invocation through the actual callback, excluding physical mouse and OS event latency.

The worker holds the queue lock for selection and state changes. A switch stops the old sink, cancels the stream and wakes the worker. Dropping a queue joins it synchronously. The worker keeps an output stream across tracks. [Output selection and loss handling](../prototypes/studio-slint/src/audio.rs#L121) can restart a session. [Provider UI operations](../prototypes/studio-slint/src/providers.rs) handle links and account work. Search, artwork and lyrics have their own asynchronous paths. The hot path for a known video ID uses the anonymous native player session. A library account grants no media access. [Legacy GUI](../src/gui.rs) and [standalone queue](../src/queue.rs) paths differ from Studio. CLI `engine-headless` paces the decoder and checks completion without GUI lookahead. `queue-probe` uses the live queue without a renderer. `queue-device-probe` connects that queue to the default device.

[Media opening](../src/media.rs#L160) resolves the recording behind one provider mutex. The [session](../src/providers/youtube/session.rs#L161) lazily obtains visitor data, then issues the player request. [Protocol checks](../src/providers/youtube/protocol.rs) limit replies and transient retries. [Selection](../src/providers/youtube/resolver.rs) validates a direct supported representation. No external player, separate metadata subprocess, alternative source, cipher handling or verification workaround was added. [Transport](../src/transport.rs#L361) uses asynchronous reqwest on a current-thread Tokio runtime, driven synchronously by the reader. It accepts a complete verified range before releasing bytes to a decoder.

### The decisive experiment

An original successful 272.788 s reference trace showed resolution at 569 ms, first media headers at 641 ms, body at 643 ms and a usable block at 651 ms. Submission occurred at 2,054 ms. The reader made 56 requests and delivered 3,656,144 verified bytes during startup. Going back with a cached ticket still took about 1,170 ms. The network activity was happening **inside decoder initialization**.

[Original play_track](https://github.com/anurag-05-cmd/sondle/blob/c7ac23a1ab29ca2381316f23db67bc46df586ced8cc8b732918835fcf9aadcdd/src/session.rs) treated a known byte length as a reason to probe a seekable MP4. In [Symphonia 0.5.5's ISO MP4 reader](https://docs.rs/crate/symphonia-format-isomp4/0.5.5/source/src/demuxer.rs), `try_new` walks top-level atoms for a seekable source and returns to the beginning. In a fragmented file, skips across media payloads and reads of later fragment headers can evict the first range many times. The elapsed time is mostly network wait during the scan. It is not AAC compute time.

The first isolated variant changed how the demuxer sees a verified fragmented stream. It kept the same range size and verification. The original 100 delayed streams took 451/710/749/777 ms at p50/p90/p95/max. The isolated variant took 30/32/34/52 ms. The number of requests collapsed to one across all lengths. In a second experiment, 50 ms delay and 256 KiB/s delivery exposed a further 222 ms between first body data and complete validation. A temporary 16 KiB first block reduced median startup from 312 to 121 ms. With delay alone it moved from 30 to 31 ms in a smaller 16-run series. Waiting for verified bytes explains this difference. PCM block sizes were unchanged. Only pinned native audio uses the smaller initial block in the final code.

### Relative costs

Median wall-clock stage durations in ms for the same remote reference, five fresh Windows processes per configuration. The original device comparison adds the same diagnostic callback to the instrumented baseline. Each row is computed per run. Do not add the columns. Device opening overlaps the network on the right.

| Stage | Original | Optimized |
| --- | ---: | ---: |
| Open default output | 210.0 | 198.6 |
| Resolver mutex wait | 0.09 | 0.09 |
| Visitor request to bootstrap ready | 212.1 | 231.2 |
| Bootstrap ready to resolution complete | 350.9 | 297.6 |
| Media client and runtime construction | 0.06 | 0.05 |
| Range dispatch to headers | 42.7 | 24.1 |
| Headers to first body chunk | 1.57 | 2.84 |
| First chunk to validated block | 9.54 | 0.10 |
| Decoder initialization including its reads | 1,090.1 | 0.71 |
| Decoder ready to first submission | 0.31 | 0.53 |
| Submission to first output pull | 8.28 | 7.88 |

These are separate live samples with variable host and network conditions. No DNS, proxy, TCP or TLS phase breakdown was available. Header time includes all of them when needed. System scheduling, antivirus, background artwork, JSON parsing, polling and thread allocation were considered. None explained the controlled dependence on fragment count. They were not individually profiled with ETW. The GNU probe omits Studio DSP. The Studio trace above includes it. Neither series times the physical speaker.

## What OpenTune actually prepares

This is an Android source comparison at the revision above. No Android device or emulator with a matching session and audio path was available. All timing improvements in this report compare Sondle with itself.

1. [UI candidates](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/app/src/main/java/com/opentune/ui/components/PreloadCandidates.kt#L30) register visible songs and release them when the screen goes away. A qualifying press can start preparation before selection. [PlayerConnection](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlayerConnection.kt#L413) sets media items, prepares and plays. Bulk play starts with a queue head. Navigation can seek within the existing player. The [service](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt#L330) wraps source selection by opening, so a selected track may already have an address, an audio prefix, a whole cached object or a preselected external source.
2. [StartupSelection](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/StartupSelection.kt#L35) accounts for lossless playback, quality settings and eligible external sources including JioSaavn. It can wait up to six seconds under its selection policy. Local/downloaded audio or a successful external match changes the request path and sometimes the codec. [Settings](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/settings/AppSettings.kt#L501) enable upcoming preparation by default, leave Wi-Fi boost off, default to mobile data saving and restrict lossless availability. Account, connectivity and quality settings must be controlled to compare YouTube startup.
3. [SongSources](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/SongSources.kt#L34) puts Media3 CacheDataSource outside the upstream resolver. [AudioCache](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/AudioCache.kt#L26) uses a disk SimpleCache and database, stable keys and LRU eviction. The [default song limit](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/settings/AppSettings.kt#L980) is 512 MiB. A complete known span can avoid even an address lookup. A partial prefix may start locally and later call upstream. On a miss the loading thread can block on coroutine resolution while the UI stays separate.
4. [StreamResolver](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/StreamResolver.kt#L314) remembers up to 32 recent URLs for 20 minutes, tracks certain negative results for ten minutes and [shares a per-ID deferred](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/StreamResolver.kt#L668) under independent supervision. Concurrent callers can await work begun by speculation. Canceling a waiter need not terminate that work. On a cold miss the [engine choice](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/StreamResolver.kt#L769) initially favors [InnerTubeX](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/InnerTubeXResolver.kt#L77), whose configuration and extractor prewarm are separate from the Music API in [Innertube](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/Innertube.kt#L484). The service can switch to its own player clients, an authenticated variant and a last-resort extractor. Success can change engine preference for ten minutes. These are observations of upstream code. Sondle keeps its existing single authorized direct-audio route.
5. The [attempt limits](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/StreamResolver.kt#L2546) allow three 15-second InnerTubeX attempts. The [probe](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/StreamResolver.kt#L2066) can request a 2 MiB range but read only 16 KiB with six-second timeouts. A successful uncached route may therefore involve setup, a player lookup, an availability probe and a media read. Warm resolution may need only media, and complete cache hits may require none. A single fixed round-trip count would misrepresent the delegated extractor, cached state, source choices and error paths.
6. [Shared OkHttp](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/Http.kt#L129) allows 16 idle connections for five minutes, 16 requests per host in the dispatcher and 20/30 s connection/read timeouts. Ktor and extractor clients have their own configuration. The [build](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/build.gradle.kts#L118) supplies the libraries. Socket reuse can avoid DNS, TCP and TLS work. Neither source inspection nor a configured pool proves actual reuse, a particular DNS duration or negotiated HTTP version on a listener's device.
7. The 2 MiB [chunk wrapper](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/ChunkedDataSource.kt#L124) applies specifically to external stream keys at [the call site](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/SongSources.kt#L51). It does **not** describe ordinary YouTube media reads. [Renewal](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/RenewingDataSource.kt) uses external-link refresh and finite busy retries. [FineLoadingSources](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/FineLoadingSources.kt#L33) adjusts loading decisions at 256 KiB intervals. Progressive Media3 reading, cached spans and an available URL can hide latency. None establishes the same validator guarantees as Sondle's pinned ranges.
8. [Queue planning](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PreloadPlan.kt#L140) uses play and skip history, confidence, connection type and optional boost. It can look for higher quality up to five positions ahead, warm addresses up to three ahead, choose 10 or 20 seconds of next audio and plan up to three off-queue candidates. The [service](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt#L3229) also considers previous tracks, avoids whole-cache lookups and protects the current buffer. [SourcePrefetch](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/SourcePrefetch.kt#L135) tracks pending lookups by item and tier, and cancels irrelevant work. The [off-queue planner](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PreloadPlanner.kt#L239) can run address, lyrics and external matches concurrently. It has a 600 ms settling interval, a 500 ms gate poll, and optional 100,000/200,000 byte YouTube/JioSaavn starts when the budget and network allow. Resolution and audio transfer have separate eligibility.
9. [Media3 control](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt#L490) configures streaming with 30 s minimum, 500 ms start and 2 s rebuffer thresholds. Local values are 5 s, 250 ms and 500 ms. The upper settings include a 15-minute window, 48 MiB target and 30 s of back buffer, subject to additional source and data-saving controls. Startup thresholds are buffered media time. An in-memory or cached source can fill them quickly. ExoPlayer renderers feed the configured processor/sink chain and Android AudioTrack. Preloading and optional overlapping transitions can reduce gaps. Decoder continuity, sample trimming and actual output still matter. [PipelineTelemetry](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PipelineTelemetry.kt#L28) and [playing state](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt#L1685) are software observations, insufficient to establish acoustic latency.

### History checked

[Likelihood planning](https://github.com/justshivv/Opentune/commit/2246747cd19f0347d93ac992caa251f8349360a5), [concurrent search readiness](https://github.com/justshivv/Opentune/commit/e651b888ba979df546c342dae88a07085ee94273), [press preparation](https://github.com/justshivv/Opentune/commit/5595c75a26e0868d2e458399ba0300f13e94e7cb) and [skipping redundant lookups](https://github.com/justshivv/Opentune/commit/92d6a2b553a9d4c7a544e755770be8c92b802e98) move work away from selection. [FLAC limits](https://github.com/justshivv/Opentune/commit/6dc2a197d32c7c77bd6a67ec5f69548b33ba907d), [hi-res stalls](https://github.com/justshivv/Opentune/commit/3ec51b681db35a059ab15dff8430b4e14804f864) and [data saving](https://github.com/justshivv/Opentune/commit/ca07644c9973418360ad8e3542f36ddab07a027d) document competing resource goals. The [playback tests](https://github.com/justshivv/Opentune/tree/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/test/java/com/opentune/playback) include planner, startup selection, chunking, renewal and whole-cache cases. I inspected these sources and history without running the Android suite. These changes identify design pressures, with no measured Android effect size here.

Sondle adopts the narrow ideas of incremental preparation, sharing one pending result and respecting expiry. A multi-source planner, large on-disk cache, speculative search traffic, additional engines and Android-sized read-ahead would require separate authorization, reliability and resource evidence.

## Implementation and resource limits

| Hypothesis | Finding and change |
| --- | --- |
| Metadata-only lookahead | Confirmed. A known long song previously waited until its last 15 s and the prepared item still needed media and probing. [Lookahead](../src/session.rs#L1099) now waits about 750 ms after first submission, checking every 250 ms. A song with at most 3 s left can start earlier. Only the actual next native entry qualifies. Repeat One, replacement, offline mode and poor transfer health suppress or retire preparation. |
| Runtime and HTTP setup | Construction was sub-millisecond. A temporary anonymous loopback comparison used two URLs on the same authority in 20 paired processes per variant with 20 ms delay. Sharing one client/runtime reduced accepted connections from 40 to 20. Median second start changed from 26.28 to 22.78 ms, p95 from 45.73 to 24.02 ms. This local experiment does not quantify Internet TLS gains. A process-wide media pool would need identity, proxy, host and cancellation isolation. The speculative reader already hands over its connection and runtime. The shared prototype was removed. |
| Range delivery | [Recognition](../src/transport.rs#L149) inspects only the validated first block, requires an initial ftyp and complete early moov with fragment and AAC indications. [RangeProbe](../src/indexed_audio.rs#L20) presents the real size with random access disabled during the format probe. It enables seeking after format and codec setup. Later fragments are indexed on demand. This uses the existing Symphonia decoder without a replay file. Other layouts, including tail moov, stay on the original path. |
| Ticket reuse | [The four-entry cache](../src/providers/youtube/mod.rs#L157) now promotes successful hits without resetting their age. It drops a record after 15 minutes at most, on visitor replacement/expiration, or within 30 s of signed expiry. No expiry means no cached ticket. A 125 s song necessarily exceeded the old 90 s limit. Tests simulate 300 s and 901 s, rotation, stale expiry and 100 insertions. The live Previous samples were short and would also fit the old time window. No measured long-term hit-rate claim. |
| Resolver lock | Network operations still own one provider mutex. Instrumented cold lock waits were under a millisecond at the median. [Preparation](../src/session.rs#L1013) transfers the pending task and its cancellation handle before waiting. The foreground no longer aborts and restarts the same operation. Dropping another candidate cancels and joins it outside the queue lock. There is one foreground playback worker, with at most one preparation job per active queue. No general request scheduler was added. A renewal or simultaneous queue replacement can still encounter the mutex. Caption reads remain opportunistic. |
| Audio replay cache | Ticket-only Previous still fetched the prefix. Added only a transient verified prefix owned by a single queued stream. No authorization basis was established for persistent provider audio caching. The old [DiskReplay](../src/seek_cache.rs) path for unknown-length input is separate. Ordinary signed range playback does not write it. |
| Output | [Opening the same device](../src/session.rs#L1197) now overlaps initial native preparation. The device remains queue-scoped. Rodio, CPAL, [DSP](../src/audio_dsp.rs), steady-state block sizes and the Slint output settings remain intact. No second output, silent standby player or crossfade was introduced. A seek reports opening until replacement samples are submitted. The foreground checks action and pending seeks before appending. |

### Explicit bounds

- One anonymous visitor session, normally one bootstrap per 30 minutes and one player request per miss. The resolver has one idle connection per host for 45 s, a 5 s connect limit and a 15 s request limit. One retry is permitted for eligible transient failures. A validated direct ticket carries its own media headers. The cache has one fixed audio selection policy and no account switching. A future authenticated or quality-selectable resolver would need separate keys or separate instances.
- Four recording entries. Each permits a media URL up to 8,192 bytes, at most 12 caption URLs of 8,192 bytes, two 200-character fields, short language keys, ID and artwork up to 768 bytes. That bounds the principal string payload to roughly 110 KiB per entry or 440 KiB total. It is not a heap limit. Caption trees are shared by Arc, and JSON nodes, allocation capacities, current and prepared recording copies, HTTP and TLS state add overhead. Bootstrap and player responses are capped at 128 KiB and 1 MiB respectively.
- One upcoming compressed block. For pinned native AAC this is at most 16 KiB, roughly one second at 128 kbps. Unpinned streams use up to 64 KiB. One active 64 KiB range follows the initial block. The existing Commons exception uses 512 KiB and its own pacing and does not participate in speculative media opening. The budget covers payload, with process measurements below accounting for extra memory. The worker prepares no PCM for the next song.
- At most one foreground and one speculative playback transfer per queue. One media client and current-thread runtime per open reader, one outstanding range apiece. No additional global idle pool. The media client uses reqwest's own idle policy within the reader lifetime. The single queued candidate can issue one normal initial GET plus bounded transient retries. There is no fixed bytes-per-second limiter. A transfer taking at least 500 ms or entering recovery marks the foreground stream constrained and suppresses subsequent speculation at the next update. No system metering detection was added. A request already started can overlap a newly slow read.
- [Transport](../src/transport.rs#L294) enforces 5 s per request, up to two transient retries per block and 16 total, with cancellation checked during the future and its backoff. It preserves the original HTTPS and loopback policy, no automatic redirects, identity encoding, exact Content-Range offsets, total length, strong validator or pinned date, and unchanged identity across requests. A near-expiry renewal checks the recording and representation. A prepared result is rejected if its ticket is stale or its preparation is 15 minutes old. Refusal and rate limits propagate to the queue. There is no retry of a denied transfer or fallback to another client.
- The audio callback only timestamps its first pull through an atomic when tracing is enabled. The worker emits the record. Playback copies decoded samples into one block, checks finiteness and fingerprints PCM, runs Studio DSP and appends to a single sink. First device submission targets 50 ms, followed by 250 ms blocks. The settings permit 2, 4 or 8 blocks, roughly 172/345/689 KiB of stereo f32 PCM at 44.1 kHz plus active and temporary buffers. Headless runs submit a 250 ms first block. Arbitrary jumps beyond the indexed fragments can still require many reads. Seeking does not make a prepared prefix into a whole-file cache.

### Observability

Set `SONDLE_PLAYBACK_TRACE=1` to enable [monotonic operation spans](../src/startup.rs). Normal playback creates no trace file. Events carry a process-local operation number, microseconds, a fixed stage and an optional number. No URLs, credentials, IDs, headers or response bodies are in the trace. Parent process creation, the OS mouse event and speaker acoustics are outside that clock. For selection the earliest instrumented instant is the Slint callback. A CLI dispatch starts inside the process. A separate prefetch operation records its own traffic and may overlap foreground work. A promotion waits only for work still outstanding. `output_pull` records the callback timestamp even if the worker prints it later. For the incremental AAC path decoder setup includes the first decoded packet. `decoded` means completion of the first output-sized PCM block. `submitted` follows sink append.

The [Windows meter](../ci/endpoint_meter.py) polls only the spawned process's render session about every 5 ms. It reads a scalar [Core Audio peak](https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudiometerinformation-getpeakvalue) with no microphone or content recording. The clock starts before launching the process. The first nonzero prototype was invalid because the device reported about 10⁻⁹ during silence. Five optimized and one original readings preceding playback were discarded, and an original pilot hit the harness's short wait timeout. The corrected method uses a fixed 10⁻⁴ peak (−80 dBFS). Three silent controls never crossed it. This includes application launch, the source's leading quiet section, Windows audio periods and meter sampling. It cannot determine whether a speaker is muted or when a listener hears a sound.

## Results

Windows 11 Home Single Language build 26300, Intel Core i5-13500H, local default Windows render endpoint. Optimized release builds, Windows GNU x64 for the matched instrumented engine pairs and Windows CI builds for Studio. All live tests used the same machine and normal Internet connection without network shaping. No fixed CDN or RTT was assumed. Some test sets ran while the paced local test was active. The setup was sequential across builds, with different live responses, file residency and scheduling. Use the loopback evidence to attribute causality.

### Before and after

Times in ms. The cold endpoint row measures the first mixer pull. The next three startup rows use headless submission. Warm means an already running resolver with an unresolved selection. Actual socket reuse is unknown.

| Metric | Original | Optimized | Difference or interpretation |
| --- | ---: | ---: | --- |
| Cold device p50, 5 each | 1,911.91 | 570.87 | 70% lower |
| Cold device p95, 5 each | 2,126.14 | 755.79 | 64% lower, small sample |
| Cold headless p50 / p95, 5 / 10 | 1,877 / 2,125 | 654 / 791 | Same first reference |
| Warm unprepared p50 | 1,159 (1 success) | 206 (6) | Descriptive only |
| Warm unprepared p95 | Insufficient successes | 286 | No robust original estimate |
| Ticket hit, uncached audio | 1,355 (1) | 36 (10) | One media request still needed |
| Prepared manual Next | No prefix path | 2.32 submitted, 12.26 device | Prefetch traffic occurs earlier |
| Manual skip, final of three, 10 each | 418 | 118 | 72% lower at 100 ms server delay |
| Automatic gap, ordinary small HTTP, 10 each | 29.25 | 28.82 | No meaningful change |
| Automatic gap, prepared native, 6 | Unmeasured | 1.24 | Headless track end to next submission |
| Cold / warm / cached resolver calls | 2 / 1 / 0 | 2 / 1 / 0 | No cold handshake removed |
| Media requests before cold submission | 56 | 1 | 55 fewer on this reference |
| Verified media bytes before submission | 3,656,144 | 16,384 | 99.55% fewer on this reference |
| Peak RAM, cold endpoint, median WS / private MiB | 19.20 / 4.88 | 19.26 / 5.27 | +0.06 / +0.39 |
| Steady local audio, WS / private MiB | 12.57 / 3.05 | 12.66 / 3.11 | Three runs, measured at 1 s |
| Idle Studio, WS / private MiB | 34.19 / 10.06 | 34.28 / 10.13 | +0.09 / +0.07 |
| CPU time per cold endpoint trial | 171.88 ms | 125.00 ms | Shorter trials, coarse CPU clock |
| Idle CPU, percent of system | 0.005% | 0.005% | 20 s sample after warmup |
| Windows Studio executable bytes | 32,041,984 | 32,023,552 | −18,432, builds can vary |
| GNU CLI bytes including new diagnostic probes | 9,428,992 | 9,531,392 | +102,400 |
| Live full-track completion | No matched fresh full baseline | 3/3, 100% | Different from startup success |
| Whole provider audio hit | Unmeasured | Unmeasured | No persistent provider cache |

### Successful latency distributions

Each row is a separate scenario. Values are median / nearest-rank p90 / p95 / worst. For fewer than 20 successes the p95 is effectively the maximum. These small live samples cannot characterize rare stalls. Zero harness timeouts in the listed series. Canceled operations are excluded from successful latency samples.

| Test and endpoint | Successes / attempts | p50 / p90 / p95 / worst, ms |
| --- | ---: | --- |
| Original delayed fMP4, submit | 100/100 | 451.44 / 709.72 / 748.61 / 776.69 |
| Final delayed fMP4, submit | 100/100 | 29.08 / 40.01 / 43.98 / 55.49 |
| Packaged Studio delayed fMP4, submit | 100/100 | 30.44 / 42.19 / 47.18 / 61.27 |
| Original slow HTTP, submit | 10/10 | 1098.74 / 1107.62 / 1117.49 / 1117.49 |
| Final slow HTTP, submit | 10/10 | 311.30 / 316.00 / 320.57 / 320.57 |
| Original rapid final selection, submit | 10/10 | 418.47 / 425.58 / 428.56 / 428.56 |
| Final rapid final selection, submit | 10/10 | 117.70 / 126.85 / 151.05 / 151.05 |
| Original short local AAC, submit | 10/10 | 3.84 / 5.38 / 5.43 / 5.43 |
| Final short local AAC, submit | 10/10 | 3.19 / 4.56 / 4.80 / 4.80 |
| Original automatic short HTTP gap | 10/10 | 29.25 / 42.08 / 43.09 / 43.09 |
| Final automatic short HTTP gap | 10/10 | 28.82 / 42.14 / 42.27 / 42.27 |
| Original native cold, submit | 5/5 | 1877.35 / 2124.84 / 2124.84 / 2124.84 |
| Final native cold, submit | 10/10 | 654.38 / 750.38 / 790.60 / 790.60 |
| Original native cold, output pull | 5/5 | 1911.91 / 2126.14 / 2126.14 / 2126.14 |
| Incremental only, native cold, output pull | 3/3 | 824.60 / 852.88 / 852.88 / 852.88 |
| Overlap enabled, native cold, output pull | 5/5 | 570.87 / 755.79 / 755.79 / 755.79 |
| Original launch to Windows session above −80 dBFS | 2/3 | 2441.89 / 2869.13 / 2869.13 / 2869.13 |
| Optimized launch to Windows session above −80 dBFS | 5/5 | 700.41 / 841.73 / 841.73 / 841.73 |
| Unprepared second ID, warm resolver, submit | 6/6 | 205.85 / 286.22 / 286.22 / 286.22 |
| Next while preparing, submit | 5/5 | 158.23 / 254.12 / 254.12 / 254.12 |
| Prepared Next, submit | 10/10 | 2.32 / 4.15 / 5.19 / 5.19 |
| Previous via ticket, submit | 10/10 | 36.08 / 46.01 / 59.01 / 59.01 |
| Prepared Next, output pull | 4/4 | 12.26 / 16.77 / 16.77 / 16.77 |
| Previous via ticket, output pull | 4/4 | 41.74 / 55.66 / 55.66 / 55.66 |
| Short local song to prepared native, automatic gap | 6/6 | 1.24 / 4.01 / 4.01 / 4.01 |
| Packaged Studio, last of 32 rapid selections | 10/10 | 137.07 / 143.92 / 146.55 / 146.55 |
| Seek to 400 ms, new submission | 10/10 | 0.52 / 0.78 / 1.04 / 1.04 |
| Seek to 94 s, new submission | 10/10 | 281.35 / 284.28 / 285.33 / 285.33 |
| Back to 800 ms, new submission | 10/10 | 22.35 / 23.18 / 23.20 / 23.20 |

The device overlap series used the first prepared build, before the final 750 ms wall-clock settling check and starvation marker. Those affect subsequent queue work. The calibrated meter, four-device-switch series, full live playback and 10-process Next series used the final player. Five short local tone processes on the incremental build reached the first device pull at a median 204 ms. This misses 100 ms for a cold output even with local data. No separate physical arbitrary-search click, unprepared resident application with no visitor, warm provider socket guarantee or acoustic gapless measurement was available. The warm second-ID series approximates an unrelated unprepared selection.

### Traffic, failure and resource accounting

- The first original queue trial submitted three times at 1,861, 1,159 and 1,355 ms. The next process failed before any submission on both its first selection and automatic alternative. Both had 13 complete blocks and an unsuccessful 14th request. Their statuses were not retained by the initial harness. A separate calibrated original trial did retain **HTTP 403** on range 14, before submission. The two successes in that series are shown separately. Testing stopped on refusal. There was no credential replay, rerouting or attempt to circumvent it.
- In the final 10-run Next series each cold reference used two resolver requests and one media GET. All 10 Next operations used a prepared prefix and all 10 Previous operations used cached tickets. Preparation itself took a median 234 ms, one player request and one verified 16,384-byte media GET. No new network start was needed before submission for a prefix hit. Ticket hits used one GET. In the five in-flight trials all five adopted the pending result. Counting only foreground starts would understate the shared cost. A separate six-process rotation across the three IDs had 6/6 prepared hits and 6/6 ticket returns. No arbitrary playlist or history hit rate is inferred.
- Across the live full-playback queue, [native AAC](../src/providers/youtube/resolver.rs#L86) decoded the following unchanged sample sequences. No discarded bytes or retries were reported. Each track used one initial media range. Headless pacing adds actual I/O and timer waits to decoded duration. It does not represent a measured hardware underrun rate.

| Open-licensed test reference | Decoded seconds | Interleaved samples | PCM fingerprint | Total GETs / media bytes |
| --- | ---: | ---: | --- | ---: |
| [Music reference 1](https://www.youtube.com/watch?v=NPdgPZ0u3zQ) | 125.039 | 11,028,480 | `83d9ff6c9ad5a4a6` | 32 / 2,025,786 |
| [Music reference 2](https://www.youtube.com/watch?v=MdzF0rFOC9Y) | 125.039 | 11,028,480 | `03d428410fcad806` | 32 / 2,025,774 |
| [Blender reference](https://www.youtube.com/watch?v=wuRe9VnV1js) | 272.788 | 24,059,904 | `6b648d34ad2f1541` | 69 / 4,415,603 |

Fingerprints are regression checks, not cryptographic proofs. They match earlier successful original reference decodes. The isolated progressive build also completed the Blender reference with the same fingerprint, 68 requests and a 611 ms first submission. The smaller block added one GET over the full reference. It does not reduce the total encoded size. The paced final run took about 552 s with 2.44 CPU seconds, approximately 0.44% of one core. Meanings of active and private memory follow Windows working set and committed private bytes.

| Local measurement | WS MiB | Private MiB |
| --- | ---: | ---: |
| Original cold endpoint, largest sampled peak | 22.51 | 5.23 |
| Overlapped cold endpoint, largest sampled peak | 22.69 | 5.31 |
| Live queue, 0.5 s after first submission, median | 19.21 | 4.23 |
| Same queue with prefix at 1.4 s, median | 19.56 | 4.47 |
| Device navigation, peak across 4 runs | 23.01 | 5.49 |
| Full live run, median after 10 s | 19.52 | 4.46 |
| Full live run, peak | 19.96 | 4.79 |
| Original / optimized local queue after completion at 3.5 s | 12.42 / 12.49 | 2.65 / 2.65 |
| Packaged queue after completion at 3.5 s | 13.59 | 2.92 |
| Packaged rapid 32-item test, largest sampled peak | 11.88 | 3.08 |
| Packaged 100 generated WAVs, largest sampled peak | 11.82 | 3.64 |

[Windows process sampling](../ci/windows_memory.py) includes child processes and distinguishes private bytes from resident working set. No extra playback-process memory was observed in these measurements. Summed working sets could double-count shared pages if children were present. These are sampled maxima, with short transients potentially missed. Sampling intervals were 10 ms for the synthetic startup matrix, 25–50 ms for short live tests and 1 s for complete live playback, plus sampler cost. CPU samples are quantized. The prepared measurements include process-level costs such as threads, stacks, TLS state and buffers. No allocator or per-stack attribution is inferred.

The additional active private memory was well below 3 MiB in matched trials. Working set varied more. The delayed GNU fixture median peak moved from 10.36 to 14.51 MiB while private bytes fell from 2.83 to 2.71 MiB. The isolated progressive variant measured 10.41/2.71 MiB. Studio on the same fixtures measured 11.55/3.03 MiB. File-backed residency may explain differences, but the cause is unconfirmed. The 20 MB objective is **not met consistently**, especially with the desktop open. Idle figures came from isolated Studio profiles with 3 s of warmup, 20 s of sampling and software rendering. The original idle window stayed resident on close. Both measurement processes were explicitly ended after collecting the comparison. Their shutdown codes are excluded from playback results.

## Validation and remaining risk

- [Windows build, tests and packaging](https://github.com/anurag-05-cmd/sondle/actions/runs/49741073434) passed at the player revision. This included release builds, strict engine and desktop Clippy, formatting, UI regressions, memory checks, packaging and engine/transport checks. The [Windows test bundle](https://github.com/anurag-05-cmd/sondle/actions/runs/49741073434/artifacts/16973221573) is a CI artifact subject to GitHub access and retention. The publication job was skipped. [The second Windows run](https://github.com/anurag-05-cmd/sondle/actions/runs/49743246827) passed again after changes confined to Python test tools. [Installer automation](../ci/package.ps1) covers fresh installation, upgrade from a placeholder build, version registration, portable and installed player checks and uninstall. The downloaded raw player SHA-256 matched the artifact digest `cecda807912d5c776310bdc438eb40b62fb4e6ff114c4d7e7440a0fc8e6117ff`. The outer test bundle matched GitHub's SHA-256. Its portable executable matched the tested raw player. Installer SHA-256 was `8fd31a5042d842bdd1442b3cb004ab5c0fedf69d351292165fe13e7a4a715521`. The earlier Studio executable measured for idle and transitions was `49be5292dab0ab9cf7fa59e349d17fd6f987021abaf6a76878dcdbabe4252b78`.
- CI peak process-tree WS / private in bytes was 41,472,000 / 11,186,176 idle, 45,309,952 / 12,427,264 with 1,000 likes, 21,733,376 / 4,804,608 smoke, and 16,240,640 / 4,792,320 combined. Zero partial samples. The [existing budget](../ci/check_budget.py) is 150,000,000 bytes per metric. Passing it is much less stringent than meeting the aspirational 20 MB goal.
- The [separate hosted reference](https://github.com/anurag-05-cmd/sondle/actions/runs/49741073435/job/153229644130) failed with `BotVerificationRequired` at resolution. The manual authorized job was skipped. The live workflow's diagnostic decoder also differs from the GUI reader. It never reached media during this run. No access workaround or test suppression was applied. The live full-playback measurements above used the local release engine. The packaged executable was tested on local sources, loopback and physical Windows output. Its end-to-end live provider path remains unqualified.
- Local GNU build tests passed 29 library, 36 binary and one integration test. Two network-gated tests were ignored in that offline suite. Local lean CLI lint allowed dead code from disabled features. CI checked full features with warnings denied. [Unit coverage](../src/session.rs) includes promotion with a pending denial, interruption during a join, repeat changes, pause and seek coalescing. [Playlist](../src/playlist.rs) tests cover ordering, shuffle, repeat and failures. [Provider tests](../src/providers/youtube/tests.rs) cover selection, visitor changes, expiration and representation identity. The [engine fixture](../ci/test_engine.py) checks five matching full PCM fingerprints across file, interrupted and ordinary range inputs, plus seek, cancellation, controls, handle/private-memory guards and terminal denial. The [range suite](../ci/test_resumable_transport.py) exercised reset, unavailable server, timeout, slow body, forbidden, rate limit, ignored/wrong range, changed validators, missing validator and retry exhaustion.
- The [extra stress run](../ci/stress_ranges.py) completed 100/100 original generated WAV signals, 22.05/32/44.1/48 kHz, mono/stereo, through Studio's headless engine. These 100 generated recordings and the 100 AAC lengths have different purposes. The latter repeat one encoded fixture. Neither is a corpus of 100 live songs. Ten queues of 32 selections with a 120 ms delayed server canceled 310 obsolete workers before submission. Ten final selections succeeded. All 30 seeks were within 30 ms of the requested timestamps. Median additional reads for the three positions were 0, 13 and 1. The final harness was rerun against the same artifact. No credential-bearing test data is checked in.
- No sink-empty-before-append events were detected in the four short final device navigation trials. That check cannot see every hardware glitch. The automatic figures measure worker end to next submission, excluding content silence and output-device latency. End-of-stream polling, sink replacement and codec priming can still leave gaps. Gapless operation was not established. Switching physical devices mid-song, arbitrary user library selections, genuine metered links, prolonged signed-URL renewal, Android runtime parity and absolute acoustic latency remain unmeasured.
- Next steps are a broader opt-in authorized corpus, hardware transitions and device disconnects, observation of range failures through natural expiration, and an index-aware long seek experiment. Consider shared connections only with representative same-host TLS data. Do not broaden speculative downloads until sustained contention and real skip behavior are known.

### Long recordings and queue lifetime

**Extended playback is unmeasured.** The paced loopback trial on the isolated progressive-reader build was stopped on request after about 41 minutes. It emitted no completion event and is excluded from completion rates. No two-hour result, long-run peak or sustained-memory conclusion is claimed. The tester will supply peak memory from normal use. The [optional paced harness](../ci/soak_ranges.py) remains separate from the commands below. The following shorter seek experiment had already completed.

A separate index test opened three distinct URLs serving the same 65,902,211-byte, 3,240-fragment fixture in one queue. Each was followed by a different short local anchor. The old path needed 1,007 GETs before submission on each long file. The new Studio build started each with one. A seek to 7,200,000 ms then needed 1,002 additional ranges, landing on the requested position three times. A long seek can still pay most of the original scan cost. This test used loopback without an injected delay. Scaling that request count to a wide-area connection is a risk.

Studio sampled private memory 200 ms after each long seek was 9.77, 10.11 and 10.25 MiB. At the same offset after the next local submission it fell to 3.28, 3.76 and 4.06 MiB. The GNU optimized sequence after the three switches was 3.91, 3.70 and 3.80 MiB. Symphonia's `try_read_more_segments` adds each fragment to the current demuxer's seek index. The worker releases most of this storage on a switch. This does not prove constant memory for a single arbitrarily long stream. To repeat, set up the same loopback server as `ci/soak_ranges.py` with zero delay and six distinct alternating paths. Run `ready,400,seek=7200000,ready,500,next,ready,700` three times separated by `,next,`. For the original startup comparison omit the seek and its wait.

## Reproduction

Use Windows x64, Python 3 for test orchestration only, the repository's locked toolchains and an ordinary output device for device cases. The local build used stable Rust GNU x64, MinGW-w64 GCC with rust-lld and a build directory without spaces. Studio CI used the pinned Windows workflow. No Python code ships in the player. Use a new results directory each time. The JSONL harnesses refuse to overwrite earlier runs.

```powershell
cargo fmt --check
cargo fmt --manifest-path prototypes/studio-slint/Cargo.toml --all -- --check
cargo clippy --locked --features catalog --all-targets -- -D warnings
cargo test --locked --features catalog --lib --bins --tests
cargo test --locked --no-default-features --features lean-provider --lib --bins --tests
cargo build --release --locked --no-default-features --features lean-provider
cargo build --manifest-path prototypes/studio-slint/Cargo.toml --release --locked --bins --features live,catalog
cargo clippy --manifest-path prototypes/studio-slint/Cargo.toml --release --locked --all-targets --features live,catalog -- -D warnings

$exe = 'target/release/veloce.exe'
$studio = 'prototypes/studio-slint/target/release/veloce.exe'
New-Item -ItemType Directory target/study
python ci/test_engine.py $exe
python ci/test_resumable_transport.py $exe
python ci/bench_ranges.py $exe target/study/fixtures.jsonl
python ci/stress_ranges.py $studio target/study/stress.jsonl
python ci/startup_stats.py target/study/fixtures.jsonl
python ci/check_budget.py $studio --combined
```

The fixture matrix uses a 20 ms delay and 12 through 111 fragments, 50 ms and 256 KiB/s in 8 KiB writes for slow delivery, 100 ms and two 30 ms skips for rapid switching, a 25 ms short-file automatic case and the local tone. A localhost server, Python scheduling and Windows timer granularity add noise. The final 16 KiB policy applies to pinned native media. Ordinary fixture requests still use 64 KiB. To reproduce the temporary small-first-block experiment in a throwaway source export, select 16 KiB when identity is absent in `fetch_block` for loopback only. For the separate pooling experiment, reuse a single client and current-thread runtime only in the single-thread, no-header, loopback test. Count accepted TCP connections in the handler's setup method and issue two distinct paths with `ready,next,ready,100`. Neither temporary variant is a runtime option.

To reconstruct the original baseline without moving the working branch, export `80087b7` with `git archive`, build it with the same release settings, and drive it with the final Python scripts. For the original **device** measurements only, backport the diagnostic CLI switch and callback hook. This Python snippet constructs the exact source overlay used in the comparison in an empty ignored directory.

```python
from pathlib import Path
import io, subprocess, zipfile
base = Path("target/original-probe")
base.mkdir(parents=True)
archive = subprocess.check_output(["git", "archive", "--format=zip", "80087b7",
    "Cargo.toml", "Cargo.lock", "src", "tests", "examples", "assets/open-music.json"])
with zipfile.ZipFile(io.BytesIO(archive)) as z:
    z.extractall(base)
def final(path):
    return subprocess.check_output(["git", "show", "8fc9715:"+path]).decode()
(base/"src/main.rs").write_text(final("src/main.rs"), encoding="utf8", newline="\n")
p = base/"src/session.rs"
s = p.read_text(encoding="utf8")
f = final("src/session.rs")
start = f.rindex("            #[cfg(not(studio_frontend))]", 0, f.index("if let Some(stamp) = consumed"))
end = f.index("            if let Some(trace) = seek_trace", start)
s = s.replace("    #[cfg(studio_frontend)]\n    let mut consumed", "    let mut consumed")
s = s.replace("        #[cfg(studio_frontend)]\n        if let Some(stamp)", "        if let Some(stamp)")
s = s.replace("            sink.append(buffer);\n", f[start:end], 1)
s = s.replace("queue_probe(entries: Vec<Entry>, script: &str)", "queue_probe(entries: Vec<Entry>, script: &str, headless:bool)")
s = s.replace("Playlist::from_entries(entries), 1., true, 0", "Playlist::from_entries(entries), 0.02, headless, 0")
p.write_text(s, encoding="utf8", newline="\n")
```

The local original device probe hashed to `116724f2293e36f59776cbdc6be065eecd4735f4c87831f418cbe1dc08f5d22d`. GNU optimized CLI SHA-256 was `dfc502d6f68176bd855670a10c6d438b2d4cafb7f7e87b553377ce801480874f`. Build paths, compiler and linker can change the binary hash.

### Live and device procedures

Use only recordings for which access and preparation are permitted. The measurements used the three IDs above. Confirm authorization in the current environment before testing. Stop on verification, authorization or rate-limit errors. No sign-in workaround is part of these steps. The device probe uses 2% application volume without changing the Windows volume. The Studio transition probe uses its normal playback volume, so generate a quiet input.

```powershell
$a = 'yt:wuRe9VnV1js'
$b = 'yt:NPdgPZ0u3zQ'
$c = 'yt:MdzF0rFOC9Y'
python ci/startup.py $exe target/study/cold.jsonl --count 5 --script 'ready,2000' --sources $a
python ci/startup.py $exe target/study/device.jsonl --device --count 5 --script 'ready,250' --sources $a
python ci/startup.py $exe target/study/warm.jsonl --count 6 --script 'ready,100,next,ready,350' --sources $a $b
python ci/startup.py $exe target/study/pending.jsonl --count 5 --script 'ready,830,next,ready,300' --sources $a $b
python ci/startup.py $exe target/study/next.jsonl --count 10 --interval .025 --script 'ready,1700,next,ready,500,prev,ready,250' --sources $a $b
python ci/startup.py $exe target/study/switch.jsonl --device --count 4 --interval .025 --script 'ready,1700,next,ready,400,prev,ready,250' --sources $a $b
python ci/startup.py $exe target/study/full.jsonl --engine --timeout 650 --interval 1 --sources $b $c $a
python ci/startup_stats.py target/study/next.jsonl target/study/switch.jsonl

python -c "import wave; f=wave.open('target/study/zero.wav','wb'); f.setparams((1,2,44100,0,'NONE','not compressed')); f.writeframes(bytes(44100*4)); f.close()"
python ci/endpoint_meter.py $exe target/study/silence.jsonl target/study/zero.wav --silence --count 3
python ci/endpoint_meter.py $exe target/study/signal.jsonl $a --count 5
python ci/startup_stats.py target/study/signal.jsonl
python -c "import sys; sys.path.insert(0,'ci'); from pathlib import Path; from fragmented_fixture import fragmented_aac; Path('target/study/two.m4a').write_bytes(fragmented_aac(Path('tests/fixtures/tone.m4a').read_bytes(),1))"
python ci/startup.py $exe target/study/auto.jsonl --count 6 --script 'ready,2450,ready,150' --sources target/study/two.m4a $a
python ci/startup.py $exe target/study/stop.jsonl --count 3 --interval .025 --device --script 'end,1800' --sources target/study/two.m4a
```

`ready` waits for actual submission and `end` requires queue completion without a skipped item. The scripts assume functioning media. Inspect each result's exit code, operation list, expected worker count and cache events before aggregating. Timing a skip at 830 ms cannot guarantee an in-flight promotion on every network. For the automatic gap subtract the prior track's absolute end time from the next absolute submission. To capture a real UI operation run Studio with `SONDLE_PLAYBACK_TRACE=1`, redirect stderr, select an authorized track and compare the Slint callback, dispatch, worker, range, decoder, submission and output timestamps within each operation. For repeatable local callback testing use `studio-transition-device` with a two-second 44.1 kHz mono WAV at peak 150/32768 and an isolated temporary profile. The built-in transition scenario intentionally includes an invalid middle file. For acoustic timing use an external calibrated click marker and speaker measurement. Do not label a callback or meter timestamp acoustic latency.
