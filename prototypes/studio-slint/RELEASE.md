### Changelog

- InnerTube experimental player. Native YouTube playback is automatic. No separate resolver or JavaScript runtime is installed.
- Fixed the playback request that made available recordings appear unavailable. The player now checks each audio range against the recording's version and length. Restricted or unsupported recordings can still fail.
- Close both players and run the new InnerTube installer to update in place. Your existing library stays in place.

- Preview Spotify links and transfer eligible saved music. Reconnect YouTube to switch accounts. Public playlist links still work without signing in.
- Lyrics follow playback automatically. Scroll freely, return to the active line, click timed lines to seek and save a timing correction for each recording. Local LRC files work offline.
- Shape sound in Settings → Audio with a ten-band equaliser, custom presets, device profiles, balance, mono, preamp, limiter, playback speed and a sleep timer.
- Save a versioned backup to a private folder and restore it on another PC. Existing Sync connections are preserved.
- Try Downloads with three CC0 recordings. Review listening time, export events or disable local history in Settings.

### Technical details

This preview uses local SQLite for listening events. Detailed events stay on this device. Folder backups are readable JSON and retain two versions. No audio is uploaded. Protect the folder and avoid sharing its contents.

Streaming lyrics are cached in memory. Enhanced LRC word highlighting requires actual timestamps. Playback speed changes pitch. YouTube sign-in is limited to Google test users. Personal Cloudflare access is private to the registering account. Spotify Web API access requires an eligible app owner. Enable optional Discord activity under Listening history and Discord to share catalogue titles with the running desktop client. Importing metadata does not grant download or playback rights.
