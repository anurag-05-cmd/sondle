# Sondle

A native Rust and Slint music player for Windows 10 and 11 x64.

**[Download the Windows installer](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Setup-x64.exe)** · [Portable ZIP](https://github.com/anurag-05-cmd/sondle/releases/latest/download/Sondle-Portable-x64.zip) · [Checksums](https://github.com/anurag-05-cmd/sondle/releases/latest/download/SHA256SUMS) · [Release notes](https://github.com/anurag-05-cmd/sondle/releases/latest)

## Installing and upgrading

Close both players. Run Setup from your Windows account or extract the ZIP into a new writable folder. Both distributions use the existing Sondle profile. The portable app still stores data in your Windows profile. No extra audio helper, Python installation, developer account or paid subscription is required.

* From Preview 5 and later, use **Settings → Software updates** or install over your existing copy. The updater verifies an Ed25519 signature before replacing the player. The installer has no Windows Authenticode signature.
* From Sondle InnerTube, run Setup once. Those builds disabled in-app updates. Start **Sondle**, check your music, then remove the separate **Sondle InnerTube** installation through Windows Settings. Keep the shared data folder. Use Setup for Preview 4 and older too.

## Listening and importing

Use Search, local audio, or **Settings → Connections and imports**. Paste a YouTube or YouTube Music playlist, recording or Music album link. Review the count and recordings, save a playlist, then play from its detail page. Public links need no account. Search results do not guarantee playback. Sondle uses unofficial InnerTube access and respects access denials. Use recordings you have permission to play.

Paste a Spotify playlist link to load its name. Choose **Transfer to YouTube Music**, complete the transfer in your browser and paste the resulting unlisted or public playlist link. You can merge multiple links in order. The transfer service has separate account and plan requirements. You can also use **Paste songs** for one `Artist - Title` per line. Public MusicBrainz relationships identify some track and album links. Check the count and review missing tracks before saving. Spotify's public preview does not supply the whole list. Direct playlist retrieval requires an eligible connected account and a playlist you own. See [import coverage and provider limits](docs/IMPORTS.md) and [optional accounts](docs/ACCOUNTS.md).

Home uses local history, likes, playlists, skips and completions. Sondle also supports timed lyrics, per-track offsets, a ten-band equaliser, private folder backups and optional Discord Rich Presence. Downloads are limited to eligible open recordings. See [storage and privacy](docs/SYNC.md).

## Building the desktop player

Use stable Rust for Windows x64 with the MSVC build tools and Windows SDK. From the repository root run the following commands.

~~~powershell
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --target x86_64-pc-windows-msvc --release --locked --manifest-path prototypes/studio-slint/Cargo.toml --features live,catalog --bin veloce
.\prototypes\studio-slint\target\x86_64-pc-windows-msvc\release\veloce.exe
~~~

The production player shares the engine in `src`. The root Cargo package also contains a legacy GUI test target. [Windows verification](docs/WINDOWS.md) covers profiling, packaging and CI. See the [0.1.2 candidate changes](docs/releases/v0.1.2.md). Read the [0.1.1 changelog](docs/releases/v0.1.1.md), [measured Windows results](docs/VALIDATION-0.1.1.md), [upgrade guide](docs/UPGRADES.md), [architecture history](docs/INNERTUBE-PERFORMANCE.md) and [license](LICENSE).

## Preview 8 screenshots

![Lyrics with timed sample lines](docs/screenshots/preview8/Lyrics.png)

![Audio settings and equaliser](docs/screenshots/preview8/Audio.png)

[View all captured screens](docs/screenshots/preview8)
