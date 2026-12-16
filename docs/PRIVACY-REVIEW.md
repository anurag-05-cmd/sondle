# Sondle account privacy and Google review draft

Sondle is a native Windows music player. You may search, play accessible recordings and import public or unlisted playlists without signing into Sondle. Private YouTube library access is disabled in the public build pending policy review.

## Data and permissions

The optional library reader requests youtube.readonly. It needs to list accessible playlists and liked videos and read the recordings you choose. Basic identity scopes cannot provide that information. Sondle does not request permission to create, modify or delete YouTube playlists. The browser returns an authorization result to an IPv4 loopback listener. Sondle checks state and uses PKCE. The Windows credential vault protects saved refresh tokens. Tokens are excluded from library exports, backups and the audio resolver.

Connected results are transient. After confirmation Sondle checks selected video IDs against the public catalogue. Saved matches use catalogue metadata. Matching sends queries and identifiers to YouTube. Home can send a few seed recordings or artist names to YouTube for related results. No account is required. No listening log is sent as a batch. See [Google privacy](https://policies.google.com/privacy), [YouTube terms](https://www.youtube.com/t/terms) and [Google connections](https://myaccount.google.com/connections).

Sondle uses YouTube API Services when the optional library connection is enabled. Use and transfer of Google API information must comply with the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including Limited Use. Public builds currently withhold Google sign-in pending policy review.

## Retention and controls

Local playlist data, the last 20 search terms and listening data remain in the Windows profile. Podcast browsing can store episode IDs and playback positions. Clear search history to remove search terms and clear listening history to reset episode progress. The current queue and its resume position are stored separately. Removing a connection does not erase previously imported music. Delete playlists and clear listening history separately. If you enabled backup, review and remove independent backup copies at their destinations. Use the disconnect control to remove a local grant, and [Google account connections](https://myaccount.google.com/connections) to revoke access. See [backup and retention](SYNC.md) for optional services.

## Owner checklist before publication

Provide an active support and privacy contact, verify the home and policy domains and document data deletion and retention for Google API data. Confirm the production configuration and all backup and metadata flows comply with current Google and YouTube policies. Record the complete consent, playlist selection, read, save, revoke and disconnect sequence. Submit the scope justification and review evidence using the [developer setup guide](ACCOUNTS.md). The application remains in testing until the owner completes the required configuration and Google approves the applicable access. This draft is not a published privacy policy or verification decision.
