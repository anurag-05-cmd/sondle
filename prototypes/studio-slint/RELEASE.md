# Sondle 0.1.0 for Windows x64

## Changelog

* Sondle now uses native InnerTube playback by default. The installer and portable ZIP include the native player and license notices. No Python, yt-dlp or standalone JavaScript runtime installation is required.
* Signed updates resume on the stable channel. Local playlists, likes, downloads, listening history, settings and saved connections stay in the same Windows profile.
* Import YouTube and YouTube Music recordings, public playlists and Music albums. Review the reported count and browse the available recordings before saving. Repeated positions are preserved. Incomplete collections are marked.
* Spotify track and album links can be matched through an exact MusicBrainz relationship without signing in. When no unique release is available, the app offers a preview. Public Spotify playlist links provide a preview only. Spotify does not offer an anonymous playlist-items API.
* Retry unmatched metadata or select an individual YouTube link to resolve a row. Matching checks recording titles, artists, editions and known durations. Saving a partial selection keeps the original order.
* Home uses local listening, completions, skips, likes, playlists and explicit genre and language labels. Search and playback do not require a connected library.
* Encrypted LAN Sessions, local backups, synced lyrics, offline downloads and optional Discord presence remain available. Private YouTube library access is still restricted to the configured Google audience.

## Upgrading

Close both players before running Sondle-Setup-x64.exe. Preview users can also check for updates in Sondle. The experimental build disabled its updater, so run Setup once, launch **Sondle** and confirm the library, then remove **Sondle InnerTube** in Windows Settings. Portable users should extract the ZIP into a new folder. Keep your existing profile.

## Technical details

The x64 Slint application uses native range requests and the Rust audio pipeline. YouTube can decline access to individual recordings. Account sign-in remains optional. The executable delivered through the updater is authenticated with Ed25519. SHA256SUMS lists the downloadable files.
