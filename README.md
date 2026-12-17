# <img src="prototypes/studio-slint/ui/assets/sondle.svg" width="32" alt=""> Sondle

A native Rust and Slint music player for Windows 10 and 11 x64.

**[Download the Windows installer](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Portable-x64.zip) · [Checksums](https://github.com/anurag-05-cmd/sondle/releases/latest/download/SHA256SUMS) · [Release notes](https://github.com/anurag-05-cmd/sondle/releases/latest)

## Installing and upgrading

Close both players. Run Setup from your Windows account or extract the ZIP into a new writable folder. Both distributions use the existing Sondle profile. The portable app still stores data in your Windows profile. No extra audio helper, Python installation, developer account or paid subscription is required.

* From Preview 5 and later, use **Settings → Software updates** or install over your existing copy. The updater verifies an Ed25519 signature before replacing the player. The installer has no Windows Authenticode signature.
* From Sondle InnerTube, run Setup once. Those builds disabled in-app updates. Start **Sondle**, check your music, then remove the separate **Sondle InnerTube** installation through Windows Settings. Keep the shared data folder. Use Setup for Preview 4 and older too.

## Listening and importing

Use Search, local audio, or **Settings → Connections and imports**. Paste a YouTube or YouTube Music playlist, recording or Music album link. Review the count and recordings, save a playlist, then play from its detail page. Public links need no account. Search results do not guarantee playback. Sondle uses unofficial InnerTube access and respects access denials. Use recordings you have permission to play.

Import YouTube and YouTube Music links, or paste one `Artist - Title` per line. Review the matches before saving. See [file formats](docs/IMPORTS.md) and [optional accounts](docs/ACCOUNTS.md).

Choose Songs for recordings, All for music tracks and uploads, or Music Videos for video results. Podcasts opens a show browser. Select a show to see its first page of episodes. Availability depends on YouTube Music.

Home uses local history, likes, playlists, skips and completions. Sondle also supports timed lyrics, per-track offsets, a ten-band equaliser, private folder backups and optional Discord Rich Presence. See [storage and privacy](docs/SYNC.md).

## Offline music

Right-click a song and choose **Download**, or use the down arrow beside Like in Now Playing. To save multiple songs, select them with Ctrl or Shift and use **Download selection**. For a saved playlist, open its context menu and select **Download songs**. The down arrow at the top of the app opens Downloads.

Sondle saves direct AAC in M4A or Opus in WebM. It uses completed copies first, even when online. **Downloaded only** limits playback to saved tracks and local files while keeping online search, artwork, recommendations and updates available. **Offline Mode** also turns off online services. Existing WAV files stay in place. Adjust the storage limit in Downloads if a playlist will not fit. Transferred audio stays on this device.

A recording may be unavailable, protected, or require verification. If the queue pauses after a failed request, retry the song or resume the remaining transfers. A restart keeps incomplete requests available for manual retry. Only download recordings you have permission to save.

## Building the desktop player

Use stable Rust for Windows x64 with the MSVC build tools and Windows SDK. From the repository root run the following commands.

~~~powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --target x86_64-pc-windows-msvc --release --locked --manifest-path prototypes/studio-slint/Cargo.toml --features live,catalog --bin veloce
.\prototypes\studio-slint\target\x86_64-pc-windows-msvc\release\veloce.exe
~~~

The production player shares the engine in `src`. The root Cargo package also contains a legacy GUI test target. [Windows verification](docs/WINDOWS.md) covers profiling, packaging and CI. See the [0.2.0 changelog](docs/releases/v0.2.0.md), [measured Windows results](docs/VALIDATION-0.2.0.md), [upgrade guide](docs/UPGRADES.md), [architecture history](docs/INNERTUBE-PERFORMANCE.md) and [license](LICENSE).

## Desktop appearance in 0.2.0

Use **Settings → Appearance** to customise the colours, motion, density, font and scale. The mini player shares your playback session. Press Escape to restore the full window. See the [desktop guide](prototypes/studio-slint/SIDECAR.md) and [0.2.0 changes](docs/releases/v0.2.0.md).

## Earlier Preview 8 screenshots

![Lyrics with timed sample lines](docs/screenshots/preview8/Lyrics.png)

![Audio settings and equaliser](docs/screenshots/preview8/Audio.png)

[View all captured screens](docs/screenshots/preview8)
