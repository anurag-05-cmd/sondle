# Sondle account privacy and Google review draft

Sondle is a native Windows music player. You may search, play accessible recordings and import public or unlisted playlists without signing into Sondle. To browse your own private YouTube playlists or liked recordings, you may choose to connect Google in your browser.

## Data and permissions

The optional library reader requests youtube.readonly. It needs to list accessible playlists and liked videos and read the recordings you choose. Basic identity scopes cannot provide that information. Sondle does not request permission to create, modify or delete YouTube playlists. The browser returns an authorization result to an IPv4 loopback listener. Sondle checks state and uses PKCE. The Windows credential vault protects saved refresh tokens. Tokens are excluded from library exports, backups and the audio resolver.

Imported playlist entries can include identifiers, names, durations and cover references. Catalogue searches send requested metadata to the relevant music service. Opening a third-party transfer site is optional. Its sign-in and data practices are separate. Review permissions with that provider and revoke them there as needed. Sondle stores a pending playlist name and submitted destination IDs locally until save or discard.

## Retention and controls

Local playlist and listening data remain in the Windows profile. Removing a connection does not erase previously imported music. Delete playlists and clear listening history separately. If you enabled backup, review and remove independent backup copies at their destinations. Use the disconnect control to remove a local grant, and [Google account connections](https://myaccount.google.com/connections) to revoke access. See [backup and retention](SYNC.md) for optional services.

## Owner checklist before publication

Provide an active support and privacy contact, verify the home and policy domains and document data deletion and retention for Google API data. Confirm the production configuration and all backup and metadata flows comply with current Google and YouTube policies. Record the complete consent, playlist selection, read, save, revoke and disconnect sequence. Submit the scope justification and review evidence using the [developer setup guide](ACCOUNTS.md). The application remains in testing until the owner completes the required configuration and Google approves the applicable access. This draft is not a published privacy policy or verification decision.
