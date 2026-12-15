## Sondle for Windows · Preview 6

### Changelog

- Install this update from Preview 5 in Settings → Check for updates → Download update → Restart and install.
- Sondle now has its own Windows file and shortcut icon.
- Open Playlists → Import playlist for a public YouTube link, Spotify playlist JSON or YouTube Takeout CSV. Review the match count before saving.
- Home uses recent searches, listening and playlists to suggest mixes and catalogue albums.
- Optional cloud backup uses GitHub sign-in. History sharing starts off.

### Technical details

The player embeds ten icon sizes. A bounded importer matches recordings by title and artist. Search matches are local and count less than listening. Home reuses cached albums at startup. Ed25519 authenticates both the player and the cloud address. Sync sends metadata changes to a Cloudflare Worker and D1.

### Downloads and compatibility

**[Windows installer](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.6/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/download/windows-0.1.0-preview.6/Sondle-Portable-x64.zip)

Windows 10/11 x64. New users and Preview 4 or earlier need the full package. Close the player before running Setup. For portable use extract the complete ZIP including the **_internal** folder. The standalone sondle.exe is the update payload and needs the other package files. The installer has no Windows Authenticode signature. Keep security protections enabled.

### Limits

Playlist import is a one-time copy. Direct Spotify links and linked music accounts are unavailable. Private or unmatched tracks may be missing. Check the imported list before relying on it. Cloud backup is experimental and limited to 256 tracks or 16 KiB per playlist, whichever comes first. Keep a local backup. [Cloud privacy and limits](https://github.com/anurag-05-cmd/sondle/blob/main/docs/SYNC.md)

[Windows checks](https://github.com/anurag-05-cmd/sondle/actions/runs/49531299663) · [Player source](https://github.com/anurag-05-cmd/sondle/tree/c0821dbd068ce32f9a4757fda63d7835473e0e094cf7594f6785ef07fbaa19a8)

### Included tools and source

The installer includes the unmodified QuickJS-NG executable ([v0.18.0 source](https://github.com/quickjs-ng/quickjs/tree/v0.18.0), MIT) and the Windows executable of [yt-dlp 2026.12.12](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12) (GPLv3+). Download the [yt-dlp source archive](https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.tar.gz), [build scripts](https://github.com/yt-dlp/yt-dlp/tree/2026.12.12/.github/workflows) and [component licences and source locations](https://github.com/yt-dlp/yt-dlp/blob/2026.12.12/THIRD_PARTY_LICENSES.txt). The same notices accompany the binaries. [Report missing source](https://github.com/anurag-05-cmd/sondle/issues) to the distributor.
