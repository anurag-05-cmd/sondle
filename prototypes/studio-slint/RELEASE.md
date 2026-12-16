# Sondle 0.1.2 for Windows x64

## Changelog

* Move Spotify playlists through TuneMyMusic or Soundiiz in your browser. Return to Connections and imports to review one or more YouTube Music links in order. Closing the dialog keeps a local transfer draft. Use Discard transfer to start over.
* Review Exportify CSV, extended M3U and M3U8 labels, and text song lists alongside Spotify account JSON and YouTube Takeout. Check source totals before saving. Save & play opens the playlist and starts playback.
* Home separates Jump back in from discovery. Daily mixes limit repeated recording families. Side streets favors unheard songs, Deep cuts explores less played material and Heavy rotation keeps familiar tracks.
* Right-click songs or collection covers for relevant actions. Not interested hides recommendations without deleting saved music. Right-click the saved song to restore it. Save upcoming catalogue songs as a playlist, duplicate local playlists and undo a queue clear of up to 256 tracks while the queue is empty.
* Removed LAN listening rooms. Playback state, private backups and account connections remain available.

## Technical details

The native InnerTube player retains the 0.1.1 stream ticket, denial handling and range reader. Home requests at most two artist searches per five-minute refresh, waits during foreground preparation and keeps at most 48 fresh candidates. Ranking uses local likes, playlist membership, completion, skips, explicit topics, time decay and version preferences. Explicit searches alone cannot create positive artist affinity.

Transfer services have separate accounts, privacy terms and limits. They may miss or substitute songs. Compare the service report and destination playlist with your source. Google library sign-in may be restricted to approved testers. A public or unlisted playlist link can work without Sondle sign-in. Availability depends on the provider.

## Performance and compatibility

In short Windows tests, repeat playback with the window visible averaged 29.99 MB of working set. The first visible run peaked at 85.93 MB and idle averaged 42.69 MB. This build exceeds the 30 MB target in some workloads. A 125-second live recording completed with no retries. Provider availability can still vary. See the [test results](https://github.com/anurag-05-cmd/sondle/blob/main/docs/VALIDATION-0.1.2.md).

## Installation

Use **Settings → Software updates** or close Sondle and run [Windows Setup](https://github.com/anurag-05-cmd/sondle/releases/download/v0.1.2/Sondle-Setup-x64.exe). For a [portable copy](https://github.com/anurag-05-cmd/sondle/releases/download/v0.1.2/Sondle-Portable-x64.zip), extract into a new folder. Both use the existing Windows profile. InnerTube experimental users need to run Setup once. The in-app updater checks an Ed25519 signature. The installer has no Windows Authenticode signature.
