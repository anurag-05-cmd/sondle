# Sondle 0.1.0 for Windows x64

## Changelog

* Sondle now uses native InnerTube playback by default. The installer and portable ZIP include the native player and license notices. No Python, yt-dlp or QuickJS installation is required.
* Signed updates resume on the stable channel. Local playlists, likes, downloads, listening history, settings and saved connections stay in the same Windows profile.
* Encrypted LAN Sessions remain available on demand.

## Upgrading

Close both players before running Sondle-Setup-x64.exe. Preview users can also check for updates in Sondle. The experimental build disabled its updater, so run Setup once, launch **Sondle** and confirm the library, then remove **Sondle InnerTube** in Windows Settings. Portable users should extract the ZIP into a new folder. Keep your existing profile.

## Technical details

The x64 Slint application uses native range requests and the Rust audio pipeline. YouTube can decline access to individual recordings. Account sign-in remains optional. The executable delivered through the updater is authenticated with Ed25519. SHA256SUMS lists the downloadable files.
