# Sondle Sync

The player works without an account. Choose Settings → Sign in with GitHub only if you want a copy of your library metadata on the service. Check that the device page belongs to github.com and that the app is Sondle Sync. Never approve a code you didn't request yourself. GitHub handles login and account recovery. Sondle requests no repository permissions.

## What leaves the device

Signing in starts backup and restore. The service uses your numeric GitHub ID to identify your account, sends your GitHub username to the player and stores a digest of your Sondle session. Cloudflare hosts the Worker and D1 database. The Sondle operator can read synced metadata. There is no end-to-end encryption. IP addresses are used for request throttling.

Synced fields include liked tracks, playlist names and ordered online tracks, saved albums, followed artists, hidden tracks, volume and autoplay. History and listening counts are optional. Turning this option off stops future history sharing. Previously backed-up history stays until deleted. Search history, audio, local file paths, artwork files, lyrics and playback URLs stay out of backup. Catalogue searches, playback and lyric requests still contact the respective services. Imports send requested video IDs or track titles and artists to YouTube for matching. The export file itself stays local.

## Control your data

Select Sync now after a change on another device. Changes on this device are batched after edits. Sign in again after closing the app. The service limits accounts to eight sessions lasting up to 30 days. Sign out to revoke the current session. Use Export for a JSON copy. Account deletion removes current remote records and sessions and keeps the local library. Cloudflare recovery copies may remain for its retention period. You can separately revoke the OAuth app in GitHub settings.

Use the same GitHub identity on each device. When two devices edit the same record offline, the server version wins a conflict. This applies to a whole playlist. A playlist may contain at most 256 tracks and 16 KiB of encoded metadata. A larger playlist can stop sync of the library. The desktop sync document and the logical cloud account each have a 4 MiB limit. Free service quotas can interrupt backup. Keep an independent local copy of your library.

[Service code and API](../cloud/README.md) · [GitHub application settings](https://github.com/settings/applications)
