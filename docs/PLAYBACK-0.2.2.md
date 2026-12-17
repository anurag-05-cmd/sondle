# Playback reliability in 0.2.2

## Reproducing interruptions

Use the Windows candidate workflow. Its continuity, transport and packaging jobs check the desktop executable digest before use. The continuity job uses only generated loopback media and the committed AAC tone. The separate optional endurance workflow accepts a successful release candidate run ID.

For a permitted interactive reproduction, enable `SONDLE_PLAYBACK_TRACE=1` for a single session. Each `playback_trace` row carries a numeric operation, monotonic microseconds, stage and value. Compare the same recording from the start, after a pause, and after a direct seek past the interruption. Keep only these trace rows and the typed failure. Never share raw logs, IDs, cookies, tickets, request headers or signed URLs.

| Signal | Interpretation |
| --- | --- |
| `format_aac_lc`, `audio_bitrate` | Selected codec and nominal bits per second |
| `range_start`, `range_end`, `range_headers` | Requested inclusive byte range and HTTP status |
| `range_ready`, `received_bytes` | Verified span size and cumulative transfer count including retries |
| `ticket_remaining_s` | Remaining signed lifetime when known |
| `landed_ms`, `seek_mixer_pull` | Decoder landing and first headless mixer pull |
| `playback_position_ms` | Last decoded position, which can lead physical output |

At 128 kb/s, 1 MiB corresponds to about 65.5 seconds before container overhead. Compare across bitrates before attributing failure to a media timestamp. A failure at a fixed wall-clock interval after resolution suggests investigating ticket or session lifetime. A 403 is an access decision. Never replay a refused ticket, switch client identities after refusal, or assume that a different range makes it valid.

## Findings

The VISIONOS profile predates 0.2.1. The transport changes since 0.1.1 do not introduce a minute timer. A failed seek could end the playback worker and a subsequent queue operation could discard the track. An empty read after seeking could be evaluated using the target timestamp alone. Failures now retain the queue by default. A seek must submit actual PCM. The indexed path consumes all intervening frames and can roll back a failed seek. The existing range retry budget still applies.

[NewPipe](https://github.com/TeamNewPipe/NewPipe/issues/13824) describes delayed access refusals. [PipePipe](https://github.com/InfinityLoop1308/PipePipe/issues/2820) describes a related symptom on another protocol. Neither diagnoses a Sondle session. [OpenTune](https://github.com/justshivv/Opentune/blob/af9ea0b06671903f01df0b51da3c4b432fc756fd/core/src/main/java/com/opentune/playback/SongSources.kt) places a cache above its upstream data source. Here, the same reader retains up to 6 MiB or 128 previous verified spans plus its current block. It respects cache restrictions and retains the initialization segment where possible. Sequential disk replay cannot represent random holes and would persist media unnecessarily. The decoder, device and container index remain live during ordinary seeks.

Fixture coverage cannot establish live playback or physical device latency.
