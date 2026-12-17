# Sondle 0.2.3 for Windows x64

## Changelog

- Playback now accepts compatible direct WebM/Opus audio as well as AAC. If opening fails, Sondle can try a compatible format for the same song before playback starts.
- Drag the timeline to preview a position. Release to seek once, even outside the bar. Paused tracks stay paused.
- Turn on Downloaded only in Downloads to keep search, recommendations, artwork and updates online while playing saved audio. Offline Mode remains available.
- Albums, artists and playlists now share the song search connection and show recent matches while fresh results load. Larger covers adapt to display scaling.

- Right-click a song and choose Download, or use the down arrow in Now Playing. Select multiple songs to queue them together. Saved collections with loaded tracks also have a Download songs action.
- Downloads shows progress and lets you pause, cancel, retry, play or remove copies. Sondle uses saved recordings automatically, including in playlists and while offline.
- Existing WAV downloads, storage preferences and library data stay in place. New installations start with 1 GiB for offline music. The limit can be changed in Downloads.

## Technical details

Sondle saves direct AAC in M4A or Opus in WebM. Concurrent requests for one recording share a resolution. One transfer runs at a time. The player verifies byte ranges, file integrity and decoded duration before making a song available. Signed playback addresses are never stored in the download index.

A song may still require verification or be unavailable. Sondle respects provider refusals, rate limits and protected streams. Retry after access is available. Download only music you have permission to save.
