## Sondle for Windows · Preview 8

### Changelog

- Lyrics load as playback begins. Scroll through the song, return to the current line, seek by selecting a timed line and save a timing adjustment per recording.
- Open Settings → Audio for a ten-band EQ, custom presets, device profiles, a sleep timer and finer playback controls.
- Start a Session on a trusted local network. Share the code to invite up to seven friends.
- Back up to a private folder, try Downloads with three CC0 recordings, and review or clear your local listening activity.
- Google sign-in is in restricted testing. Personal Cloudflare sign-in is private. Public YouTube playlist links work independently.

### Technical details

The native Rust player processes audio on the decoding worker, batches listening events in SQLite and verifies each completed download. The signed updater checks the player digest before replacing the binary.

### Downloads and compatibility

**[Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.8/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.8/Sondle-Portable-x64.zip)

Windows 10/11 x64. New users and Preview 4 or earlier need the full package. Close the player before running Setup. For portable use extract the complete ZIP including the **_internal** folder. The standalone sondle.exe is the update payload and needs the other package files. The installer has no Windows Authenticode signature. Keep security protections enabled.

On Preview 7 open **Settings → Software updates**, select **Prereleases**, check for updates and install the download. From Previews 5 or 6, use the update controls in Settings. Keep the complete installation together.

[View nine screenshots from the Windows build](https://github.com/anurag-05-cmd/sondle/tree/main/docs/screenshots/preview8)

### Listening

- **Lyrics** — Matching checks artist, title, album when available, recording version and duration. The player keeps a bounded memory cache and can prefetch the next queue item. For local music put a UTF-8 file named `Track.lrc` or `Track.lyrics.txt` beside `Track.wav`. Enhanced LRC uses supplied word timings. Plain text remains untimed. Network lyrics are not written to disk.
- **Audio** — Flat, Bass Boost, Vocal, Classical, Rock, Jazz and Electronic plus three custom slots. Adjust preamp, channel balance, mono output, RMS leveling, limiting, buffering and speed. Speed changes pitch. ReplayGain, crossfade, gapless playback and stream-quality selection are still pending.
- **Sessions** — Same-subnet IPv4 discovery uses UDP 43718 and an encrypted 16-character invitation. The creator must remain connected after a host transfer. Rooms expire in four hours. Queue updates share up to 12 upcoming IDs. Playback and seeking depend on each listener’s available source. LAN discovery can fail on isolated guest networks. Never share a code publicly.
- **Downloads** — Queue, pause, resume, retry, verify, play and remove the three eligible original-quality WAVs. Use a private local NTFS folder. Resume applies within the running application. Playlist and album downloads and provider streams are excluded.

### Accounts and privacy

- **YouTube** — The Sondle desktop application requests read-only access for Google test users. Browse playlists or liked videos. Check the match count before saving. An unverified or unlisted account may be refused.
- **Spotify** — Existing authorized connections can browse owned playlists, likes and saved albums subject to Spotify access. A new public Spotify client is unavailable in this build. Import transfers metadata once, with up to 100 pages of 50 items. Unavailable and duplicate tracks may be skipped. Matching can send song titles and artists or video identifiers to YouTube. Imports grant no streaming or download rights.
- **Backup** — Choose a private folder shared by your devices. The readable JSON file retains two revisions. A personal Cloudflare D1 client is restricted to the registering account. Use Workers Free only. D1 write consent covers the selected account’s databases. Existing legacy sessions remain supported. Read [storage, limits and conflict rules](https://github.com/anurag-05-cmd/sondle/blob/main/docs/SYNC.md).
- **Listening history** — Settings → Listening history and Discord shows totals and controls for tracking, JSON Lines export and deletion. The detailed event log remains local. Recent catalogue history and aggregate listening counts are optional in backups. Discord activity is opt-in and limited to public catalogue tracks.

### Windows checks

| Workload | Preview 7 tree peak | Preview 8 player peak | Preview 8 tree peak | Preview 8 tree private peak |
| --- | ---: | ---: | ---: | ---: |
| Idle | 46.47 MB | 46.80 MB | 46.80 MB | 12.61 MB |
| 1,000 likes | 45.15 MB | 45.37 MB | 45.37 MB | 12.41 MB |
| Playback smoke test | 20.83 MB | 17.62 MB | 19.84 MB | 4.14 MB |
| Combined fixture | 15.87 MB | 16.63 MB | 16.63 MB | 5.06 MB |

Mean idle working set changed from 46.46 MB to 46.79 MB. These are Windows CI samples. The combined fixture adds EQ processing, encrypted loopback traffic and test WAV staging to playback, timed lyrics, search, ranking and a simulated backup. It does not measure the full live streaming, Discord and cloud workload or physical output latency.

On a second Windows PC the isolated idle run averaged 53.38 MB over eight seconds. The player and tree both peaked at 53.38 MB. With 1,000 likes the tree peaked at 42.55 MB. Playback peaked at 19.59 MB for the player and 33.82 MB for the tree. The 30 MB idle goal remains open. The local audio device opened and playback advanced past an invalid track using silent test audio. The combined probe failed locally in an environment that denies hard-link creation, which Downloads needs for atomic file completion. The same build passed the combined probe on Windows CI. Use a local NTFS location that permits hard links.

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49573149710) · [Player source](https://github.com/anurag-05-cmd/sondle/tree/b69b418a946b524eedddf78ecefeb0941d41328b280461b696f0744994c492bd)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
