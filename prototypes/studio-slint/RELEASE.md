# Sondle for Windows · 0.1.0-preview.7

## Backup and sign-in

- Open Settings and choose Sign in with GitHub. Sondle opens the device authorization page in your default browser. Enter the code shown in Sondle and approve the request. You can reopen the browser or cancel from Settings.
- Sondle waits for approval in the background and retries temporary failures. A linked library can reconnect after restart using Windows Credential Manager. The service session expires after 30 days or earlier if revoked.
- Use Sync now to request an immediate backup. Export reads the server's copy. Sign out revokes the Sondle session. Delete account removes the cloud library after confirmation.
- Cloudflare D1 stores library metadata. Listening history and statistics remain opt-in. Audio, local paths, search history and music account credentials stay out of backup.

## Bring your playlists

- Under Playlists, choose Import playlist. Paste a Spotify playlist URL or Spotify URI, or browse a connected account. Public YouTube and YouTube Music links still work without sign-in.
- Spotify and YouTube connections use read-only browser authorization and require registered provider clients. If no client is configured, the first connection opens setup with a shortcut to the developer dashboard. Spotify requires Premium for the personal app owner. YouTube uses a Google Desktop client with the YouTube Data API enabled. Private playlists depend on the permissions you grant. Use the close icon beside a connected provider to forget it on this PC.
- Choose a playlist and review the number of available tracks. Spotify matching sends titles and artist names to the playback catalogue. Uncertain matches and unavailable tracks are skipped. Save creates a separate playlist without editing the original.
- Account browsing and imports support up to 1,000 entries. Cloud backup still limits each playlist to 256 tracks and 16 KiB. Oversized playlists stay local. Sondle reports a partial backup and syncs the remaining records without deleting an existing cloud copy.

## Home

- Songs for you brings together tracks from your personal mixes, recent searches and saved music. Imported playlists contribute after you save them.
- Home looks for albums and public playlists related to artists you listen to or search for. Catalogue lookups wait for playback startup to finish and are limited to one pair per five minutes.
- Repeated recordings are filtered from the song cards. Hidden tracks stay out of recommendations. You can still open full listening history separately.

## Software updates

- Settings now opens a dedicated Software updates page. It shows the installed version, channel, check frequency and release notes.
- GitHub headings, lists, code markers and link labels are converted to readable text. Long notes scroll with the page. When offline, the installed notes are bundled with the player.
- The app verifies the signed update manifest and checks the downloaded player before offering Restart and install. Release text is informational and cannot trigger an installation.
