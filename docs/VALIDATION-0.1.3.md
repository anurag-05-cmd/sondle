# Windows validation for Sondle 0.1.3

[Hosted Windows candidate 49816438310](https://github.com/anurag-05-cmd/sondle/actions/runs/49816438310) passed all four jobs. The player is 32,094,208 bytes with SHA-256 595927255dabe6f3aaf1c7aadf2423619af2b75f5fe539899eed038bb0816b34.

80 active engine tests and 101 desktop tests passed. Two opt-in engine checks were ignored. The workflow covered formatting, strict Clippy, rendering, keyboard and drag, local audio, typed catalogue fixtures, podcast parsing, sparse and established recommendation profiles, queue edits, selection, import order, authorization boundaries, installation, migration, uninstallation and interrupted ranges. No physical output endpoint was available. Tests do not establish production Google or Cloudflare access.

## Measurements

The runner sent Enter and sampled the first painted result panel and title. These are single observations for each version on the same Windows runner. A cold search used Adele, a second query used ABBA, and a repeat used Adele again. Times include UI delivery. They exclude typing time. A fixture repeat was slower in the new version. The network measurements depend on location, provider load and rendering.

| Workload in ms | 0.1.2 | 0.1.3 |
|---|---:|---:|
| Live first query | 1797.9 | 694.0 |
| Live second query | 1053.5 | 332.4 |
| Live repeated query | 62.0 | 36.5 |
| Offline first query | 50.2 | 23.7 |
| Offline second query | 80.0 | 50.3 |
| Offline repeated query | 35.0 | 74.3 |

Three short AAC jumps to 5.6, 0.4 and 1.8 seconds reached the headless mixer in 0.288, 0.174 and 0.205 ms. No network requests were needed on either version, and the new retained range cache was not needed. Accuracy was within 30 ms. Timings exclude physical audio output.

| Short fixture | Mean tree working set, MB | Peak tree working set, MB | Peak tree private commit, MB |
| --- | ---: | ---: | ---: |
| Idle | 46.80 | 46.82 | 12.70 |
| Library | 50.08 | 73.88 | 21.40 |
| Smoke | 16.95 | 27.20 | 5.53 |
| Combined | 15.74 | 16.02 | 5.02 |
| Import with playback | 18.20 | 27.58 | 6.67 |

Decimal MB including workers. Idle and library exceeded 30 MB. These are short fixtures without extended soak testing.

The [multi-range comparison](https://github.com/anurag-05-cmd/sondle/actions/runs/49818148699) used the exact two releases, a fragmented AAC fixture, a 15 ms loopback delay per range, and alternating 42 s and 0.5 s seeks. The first 42 s jump took five reads in both builds. The following three jumps each hit retained data in 0.1.3 with zero HTTP reads. Total requests fell from nine to six, and transferred bytes from 589,824 to 393,216.

| Seek time in ms | 0.1.2 submit | 0.1.3 submit | 0.1.3 first mixer sample |
|---|---:|---:|---:|
| First 42 s | 79.217 | 78.979 | 78.993 |
| First 0.5 s | 16.125 | 0.145 | 0.155 |
| Repeat 42 s | 16.165 | 0.144 | 0.156 |
| Repeat 0.5 s | 16.574 | 0.151 | 0.163 |

The 0.1.2 player only reports submission. [Probe source](tools/seek_ranges.py).

## Public provider results

The video seed returned no radio tracks. In a [separate check](https://github.com/anurag-05-cmd/sondle/actions/runs/49818733773), searches for Adele Hello and Arijit Singh Tum Hi Ho returned 20 songs apiece. Seeding radio with their top song produced 24 tracks each across 20 and 21 distinct artist labels. The [live audio check](https://github.com/anurag-05-cmd/sondle/actions/runs/49818148617) failed at provider resolution with BotVerificationRequired. No live audio was verified on that runner. The challenge was terminal. Podcast browsing has fixture coverage only.

## Search, discovery and seeking

The [older metadata search](https://github.com/anurag-05-cmd/sondle/commit/cd3a617) launched yt-dlp in flat playlist mode for 20 items. Version 0.1.2 launched a Windows worker, built a runtime and catalogue client for each miss, sometimes waited for a second general-video query, and polled for results every 125 ms. Its 350 ms debounce applied to suggestions. Pressing Enter had no such debounce. The media resolver was separate. Artwork was already asynchronous.

[OpenTune search](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/app/src/main/java/com/opentune/ui/search/SearchViewModel.kt) uses cancellation, a recent-results map, 220 ms suggestion and 380 ms live-search delays. Its [client](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/Innertube.kt) shares OkHttp and submits separate Music search and suggestion requests. Its [parser](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/data/innertube/InnertubeParser.kt) distinguishes video results, and its repository can retry an empty song search as videos.

Sondle keeps one lazy runtime and client for interactive tracks, music videos and suggestions. It cancels obsolete futures, signals the UI on completion and retains eight successful result pages for five minutes. Suggestions start after a nominal 170 ms quiet period plus scheduling. All displays playable music rows from the mixed search. The dedicated collections, shows and library tabs load separately. Songs and radio use typed track rows. A public podcast show uses the MPSP identifier and an episode page bounded by 80 entries and 2 MiB of JSON. Provider schemas can change. [ytmusicapi search filters](https://github.com/sigma67/ytmusicapi/blob/main/ytmusicapi/parsers/search.py) informed this implementation.

[Spotify Mixes](https://support.spotify.com/uk/article/spotify-mixes/) group music by interests and [YouTube Music](https://support.google.com/youtubemusic/answer/15165061) distinguishes artist variety from familiarity. Sondle rotates up to three recording seeds and can supplement them with an artist query. Candidate retrieval needs no connected account. Provider failures can leave a small library with few recommendations.

[OpenTune playback](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/PlaybackService.kt) uses Media3 seeking, a back buffer and a cache data source. Sondle's ranged AAC path already retained the output device, index and decoder. It bypassed the sequential DiskReplay path and kept one compressed range. The new reader keeps up to 24 additional verified ranges totaling at most 2 MiB per reader. It honors no-store and no-cache, requests holes only, and retains revision and length checks. A seek flushes queued audio if necessary. No audio data is added to permanent storage.
