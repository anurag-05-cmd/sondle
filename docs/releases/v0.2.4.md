# Sondle 0.2.4 for Windows x64

## Changelog

- Jump directly to a distant part of an indexed AAC recording without loading every intervening fragment.
- Start WebM/Opus playback from the first playable data. A remote index at the end of the file is requested only when seeking.
- Foreground playback has a reserved resolution lane while downloads and queue preparation run. A new seek can interrupt a retry delay.

## Technical details

Sondle checks a bounded, single-track MP4 segment index and validates the destination fragment before rebasing the existing stream. Unsupported indexes use the ordinary demuxer. The player retains its output device, decoder, verified compressed range cache and representation checks. Native pinned streams use smaller transfers during seeking and keep larger sequential reads for playback.

Latency depends on available index metadata, network and output device. A provider refusal or verification requirement still stops playback and preserves the current selection by default.
