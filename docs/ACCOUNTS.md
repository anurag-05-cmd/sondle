# Connections and imports on Windows

Use **Settings → Connections and imports**. Public YouTube recordings, playlists and Music album URLs work without connecting an account. See [link handling](IMPORTS.md). Importing library information does not grant playback rights. The player never passes Google tokens to its audio resolver.

See the [privacy disclosure](PRIVACY-REVIEW.md).

## YouTube

In a reviewed build, **Connect YouTube** opens the system browser. Choose the intended account and approve read-only YouTube library access. A loopback listener on an ephemeral IPv4 port waits for up to five minutes. Sondle requires a matching path, unique state, one authorization result and a PKCE verifier. The local credential vault stores refresh tokens by client ID. The player refreshes at the start of a library operation and retries an unauthorized read once. Invalid grants trigger sign-in again. A permission or rate-limit refusal is terminal. Use the disconnect icon to remove the local connection and reconnect to switch accounts. Disconnecting also clears a legacy client registration. To withdraw access at the provider, visit [Google connections](https://myaccount.google.com/connections). Local playlists already saved are independent.

The Windows build defaults to disconnected. Existing users can still remove a saved grant. Keep SONDLE_GOOGLE_REVIEWED unset. A 403 before redirect can reflect External / Testing audience restrictions or organization policy. A 403 during a read may reflect access, API enablement or quota. Neither should be retried automatically.

**Policy blocker.** YouTube Developer Policies III.E prohibit separate audio, background playback and access outside authorized APIs. Sondle currently uses an unofficial audio resolver. Keeping tokens separate is insufficient. Obtain explicit written clearance or bring the product into compliance before enabling Google API access or representing it as approved. Only after review set the Actions variable SONDLE_GOOGLE_REVIEWED=true alongside the reviewed Desktop client ID. No secret belongs in repository variables or binaries.

### Public release gates for the project owner

1. Keep YouTube Data API v3 enabled. Use a dedicated production Desktop client in Google Auth Platform. Set the public client ID through `SONDLE_GOOGLE_CLIENT_ID`. Verify External audience, support address and developer contact.
2. Verify domain ownership in Search Console. Publish an accessible app homepage, privacy policy and terms on authorized domains. Explain the YouTube data requested, matching, retention, deletion, sharing and revocation. Link the privacy policy from the homepage and consent screen.
3. Declare only `https://www.googleapis.com/auth/youtube.readonly`. Document why browsing private playlists and likes requires this scope. Demonstrate the entire browser grant and each resulting action in a review video. Complete a YouTube API policy review including the separation of metadata import and independent playback. Resolve any incompatible use before submission.
4. Move to production and submit brand and sensitive-scope verification through the Verification Center when the evidence is ready. Publishing alone does not remove Google's unverified-user cap. Check Data API quotas. Do not advertise unrestricted access before approval, a non-tester sign-in, refresh after restart, revocation, account switching, cancellation and denial checks.

See [Google desktop OAuth](https://developers.google.com/identity/protocols/oauth2/native-app), [verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification) and [YouTube policies](https://developers.google.com/youtube/terms/developer-policies).
