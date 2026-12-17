# Sondle 0.2.3 for Windows x64

## Changelog

- Right-click a song and choose Download, or use the down arrow in Now Playing. Select multiple songs to queue them together. Saved collections with loaded tracks also have a Download songs action.
- Downloads shows progress and lets you pause, cancel, retry, play or remove copies. Sondle uses saved recordings automatically, including in playlists and while offline.
- Existing WAV downloads, storage preferences and library data stay in place. New installations start with 1 GiB for offline music. The limit can be changed in Downloads.

## Technical details

Sondle saves the original direct AAC stream in an M4A file. One transfer runs at a time. The player verifies byte ranges, file integrity and decoded duration before making a song available. Signed playback addresses are never stored in the download index.

A song may still require verification or be unavailable. Sondle respects provider refusals, rate limits and protected streams. Retry after access is available. Download only music you have permission to save.
