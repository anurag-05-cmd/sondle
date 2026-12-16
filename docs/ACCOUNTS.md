# Connections and imports on Windows

Use **Settings → Connections and imports**. Public YouTube recordings, playlists and Music album URLs work without connecting an account. See [link handling](IMPORTS.md). Importing library information does not grant playback rights. The player never passes Google or Spotify tokens to its audio resolver.

See the [draft privacy disclosure](PRIVACY-REVIEW.md) for the owner verification process. A transfer completed in another service does not connect Sondle to either account.

## Spotify

Paste an HTTPS open.spotify.com link or a spotify URI for a track, album or playlist. Localized links and embed URLs are recognized. The resolver follows up to three HTTPS redirects from spotify.link, spotify.app.link or spoti.fi. If a link depends on an app deep link or JavaScript, copy the full link. For track and album URLs Sondle first checks for an exact public MusicBrainz relationship. For unresolved links and playlist URLs it requests a public [oEmbed](https://developer.spotify.com/personal/documentation/embeds/tutorials/using-the-oembed-api) title on a worker. Private items can lack a public title. The title alone cannot establish a track list. For shared playlists, the browser transfer workflow is available even without a configured Spotify client.

**Continue** requires an eligible registered application. The desktop app uses PKCE with exactly `http://127.0.0.1:8000/callback`. If port 8000 is occupied, close the conflicting listener and retry. The administrator must register that address and provide only the public client ID as the GitHub Actions variable `SONDLE_SPOTIFY_CLIENT_ID` before building. Existing local client registrations take precedence. No end user should supply a client secret. The current public builds lack an approved Spotify client.

Spotify [Personal](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers) requires Premium for the app owner and allows five additional listed users. Distribution to all users requires a verified business and an approved integration. Do not enroll in a subscription or ship a personal app ID as a public service.

Request playlist-read-private for library browsing and add user-library-read for saved tracks or albums. The importer checks the current user's ID against playlist ownership or checks saved items with [library membership](https://developer.spotify.com/personal/documentation/web-api/reference/check-library-contains). [Spotify policy](https://developer.spotify.com/policy) limits cross-service transfers even where a link is readable. Do not re-use transferred metadata for cross-service profiling.

Track order and repeated positions are retained while matching. Episodes, local-only entries, restricted recordings and uncertain matches can be skipped. Title and artist must agree and known durations must be within 3.5 seconds. When the source supplies an album or duration, the candidate must have matching metadata. Ambiguous recordings require review. Inspect the count before saving. Only the confirmed matches become a local playlist. Lists are limited to 200 pages of 50 entries and the local playlist size limit. Browsing is bounded to 20 pages. Transfers are one-time operations.

## YouTube

**Connect YouTube** opens the system browser. Choose the intended account and approve read-only YouTube library access. A loopback listener on an ephemeral IPv4 port waits for up to five minutes. Sondle requires a matching path, unique state, one authorization result and a PKCE verifier. The local credential vault stores refresh tokens by client ID. The player refreshes at the start of a library operation and retries an unauthorized read once. Invalid grants trigger sign-in again. A permission or rate-limit refusal is terminal. Use the disconnect icon to remove the local connection and reconnect to switch accounts. Disconnecting also clears a legacy client registration. To withdraw access at the provider, visit [Google connections](https://myaccount.google.com/connections) or [Spotify apps](https://www.spotify.com/account/apps/). Local playlists already saved are independent.

The registered Google Desktop client is in **External / Testing**. Only listed Google testers can sign in. The app has no embedded confidential client secret. Google documents the desktop client secret as optional. If Google rejects this client's public exchange, stop the rollout and investigate the client registration. Never copy confidential credentials into the build.

### Public release gates for the project owner

1. Keep YouTube Data API v3 enabled. Use a dedicated production Desktop client in Google Auth Platform. Set the public client ID through `SONDLE_GOOGLE_CLIENT_ID`. Verify External audience, support address and developer contact.
2. Verify domain ownership in Search Console. Publish an accessible app homepage, privacy policy and terms on authorized domains. Explain the YouTube data requested, matching, retention, deletion, sharing and revocation. Link the privacy policy from the homepage and consent screen.
3. Declare only `https://www.googleapis.com/auth/youtube.readonly`. Document why browsing private playlists and likes requires this scope. Demonstrate the entire browser grant and each resulting action in a review video. Complete a YouTube API policy review including the separation of metadata import and independent playback. Resolve any incompatible use before submission.
4. Move to production and submit brand and sensitive-scope verification through the Verification Center when the evidence is ready. Publishing alone does not remove Google's unverified-user cap. Check Data API quotas. Do not advertise unrestricted access before approval, a non-tester sign-in, refresh after restart, revocation, account switching, cancellation and denial checks.

See [Google desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app), [verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification) and [YouTube policies](https://developers.google.com/youtube/terms/developer-policies).
