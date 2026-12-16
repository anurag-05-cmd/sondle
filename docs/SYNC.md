# Sondle backups and privacy

Sondle works without an account. Open **Settings → Backup and restore** to choose storage. A previous GitHub backup remains on the old service until deleted. Sign out of that service before connecting a personal location. Existing local likes and playlists are retained. There is no silent migration.

## Personal storage

**Choose folder** writes `Sondle.backup.json` into the selected folder. Anyone with access to this file can read the backup. To use two PCs, choose the same private synced folder on each, let its storage provider finish syncing and choose **Back up now**. A local folder by itself will not sync across devices. Avoid simultaneous writes by multiple machines. Offline edits live in the local library until uploaded.

**Connect Cloudflare** is a private pilot restricted to members of the registering Cloudflare account. Use an account on Workers Free only. The app asks for account settings read, D1 write and offline access. D1 permission covers all databases in the selected account. Sondle connects to or creates the database `sondle-personal-v1` and operates on its own table. No R2 activation, Worker deployment or billing enrollment is requested. The application cannot enforce spending limits on existing paid accounts. Disconnect locally and revoke access at Cloudflare to withdraw authorization. Delete backup removes Sondle rows and leaves the database itself in place.

The maximum current snapshot is 1 MiB and 15,000 records. Two revisions are retained. Sondle compares per-record hashes with the prior sync, sends a JSON merge patch to D1 and guards against stale revisions. Folder saves write a complete replacement. When two devices change the same record, the remote record wins. An individual playlist is one record. Restoring the latest or previous revision keeps local-only items. Keep a separate copy before restoring. Deletion cannot remove earlier snapshots retained by the storage provider.

Personal backups include liked songs, online playlist tracks in order, playlist ordering, saved albums and artists, hidden recommendations, volume, autoplay, interface zoom and the active audio profile and custom presets. The detailed SQLite events, device names, audio files, search history, paths, lyrics, credentials and access tokens are excluded. Recent catalogue history and aggregate listening counts are opt-in. Disabling history sync stops future sharing and leaves existing remote copies in place.

## Local activity and provider access

Open **Settings → Listening history and Discord** to pause event logging, export JSON Lines to a new file, or clear local listening events, listening counters and recent plays. Local files are identified by a path digest. Playback resume state and search history are separate. Audio settings and downloads stay available when history is off.

The Google project remains unverified. Public v0.1.3 builds gate new sign-ins pending policy review. A Google tester listing alone does not enable the connection in this build. Imports create a one-time local copy. Review the match count before saving. Connection credentials are held in Windows Credential Manager. You can disconnect a provider locally from the import screen and revoke it separately in the provider’s account settings.

## Legacy GitHub sign-in and shared sync

The following details apply only to existing legacy connections. GitHub authenticates the user. The legacy Sondle Worker stores metadata in a shared Cloudflare D1 database. GitHub never stores the library file.

Signing in starts backup and restore. The service uses your numeric GitHub ID to identify your account, sends your GitHub username to the player and stores a digest of your Sondle session. Cloudflare hosts the Worker and D1 database. The Sondle operator can read synced metadata. There is no end-to-end encryption. IP addresses are used for request throttling.

Synced fields include liked tracks, playlist names and ordered online tracks, saved albums, followed artists, hidden tracks, volume and autoplay. History and listening counts are optional. Turning this option off stops future history sharing. Previously backed-up history stays until deleted. Search history, audio, local file paths, artwork files, lyrics and playback URLs stay out of backup. Catalogue searches, playback and lyric requests still contact the respective services. Imports send requested video IDs or track titles and artists to YouTube for matching. The export file itself stays local.

Use the legacy sync controls after a change on another device. Changes on this device are batched after edits. From Preview 7, Windows Credential Manager can restore your Sondle session after restart. If saving the session fails, the player will ask you to sign in again next time. The service limits accounts to eight sessions lasting up to 30 days. Sign out to revoke the current session. Account deletion removes current remote records and sessions and keeps the local library. Cloudflare recovery copies may remain for its retention period. You can separately revoke the OAuth app in GitHub settings.

Use the same GitHub identity on each device. When two devices edit the same record offline, the server version wins a conflict. This applies to a whole playlist. A playlist may contain at most 256 tracks and 16 KiB of encoded metadata. From Preview 7, larger playlists stay local and the app reports a partial backup. Other eligible records still sync. An existing cloud copy of an oversized playlist may be out of date. The desktop sync document and the logical cloud account each have a 4 MiB limit. Free service quotas can interrupt backup. Keep an independent local copy of your library.

[Service code and API](../cloud/README.md) · [GitHub application settings](https://github.com/settings/applications)

## Cloudflare owner checklist

In Manage Account → OAuth clients, inspect the Sondle client. Confirm PKCE without a secret, authorization code and refresh grants, exact redirect `http://127.0.0.1:45831/callback`, and only the two dashboard permissions `account-settings.read` and `d1.write`. Cloudflare [adds the offline_access protocol scope automatically](https://developers.cloudflare.com/api/iam/oauth-clients/methods/get/) when the refresh token grant is enabled. The account lookup selects a single account. D1 write supports creating and updating the backup. Offline access refreshes the connection.

Without DNS control, keep the client private and use folder backup for public installations. A repository URL cannot establish ownership of github.com. When a suitable domain is available, publish the app homepage, privacy and support information over HTTPS. Add the name, logo and production client URL on that domain. Enter the exact TXT record supplied by Cloudflare, including the cloudflare_oauth_client_publisher= prefix. Confirm that domain before verifying ownership, since it locks after verification. Test consent, restore, revocation and deletion with a dedicated free account. Only the owner should use Change Visibility after reviewing the scope disclosure. Public visibility is permanent. Verify an independent account before updating the pilot label. [Cloudflare instructions](https://developers.cloudflare.com/fundamentals/oauth/create-an-oauth-client/).
