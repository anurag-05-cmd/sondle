## Sondle for Windows · Preview 7

### Changelog

- In Preview 5 or 6, select Prereleases in Settings, then Check for updates → Download update → Restart and install.
- GitHub backup opens in your browser. Enter the code shown in Sondle. The player waits for approval and can reconnect after a restart.
- Paste a Spotify playlist link or browse Spotify and YouTube playlists. Account connections require a registered provider app. Public YouTube links still work without signing in.
- Home recommends songs, mixes, playlists and albums from saved music, listening and search matches.
- Settings → Software updates now has its own page with scrollable release notes.

### Technical details

Windows Credential Manager stores sessions on this PC. Music accounts use read-only access with PKCE and a local browser callback. A playlist over the backup limit stays local while other changes sync. The updater verifies an Ed25519 signature and checks the player’s SHA-256 before installation.

### Downloads and compatibility

**[Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.7/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.7/Sondle-Portable-x64.zip)

Windows 10/11 x64. New users and Preview 4 or earlier need the full package. Close the player before running Setup. For portable use extract the complete ZIP including the **_internal** folder. The standalone sondle.exe is the update payload and needs the other package files. The installer has no Windows Authenticode signature. Keep security protections enabled.

### Account setup and limits

- Under Playlists → Import playlist, choose Connect Spotify or Connect YouTube. If prompted, use Dashboard to register a client. Spotify requires Premium for the personal app owner. Register http://127.0.0.1:8000/callback and enter the client ID. For YouTube, enable YouTube Data API v3, configure consent and create a Google Desktop client. Enter its credentials only in Sondle.
- Import copies the playlist once. Spotify matching sends song titles and artists to YouTube. Review the match count before saving. Unavailable recordings can be skipped. Connected imports support up to 1,000 entries.
- Cloudflare D1 backup is experimental. History and statistics stay off by default. Playlists over 256 tracks or 16 KiB show a partial backup warning. Keep a local copy. [Cloud privacy and limits](https://github.com/anurag-05-cmd/sondle/blob/main/docs/SYNC.md)

### Verification

Windows installer and portable playback checks passed. Tests covered local browser callbacks, Windows credential storage, backup with simulated authentication, and changelog formatting. Live account authorization and cloud recovery still need end-to-end verification.

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49543375079) · [Player source](https://github.com/anurag-05-cmd/sondle/tree/0911801fa590fa96c6609e9c18f1afb248db9e56226c4edcd551733be5fc33f4)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
