# Music links in Sondle 0.1.0

Open **Settings → Connections and imports** and paste one link. Select **Read link**. For metadata sources, choose **Match tracks**. Use the arrows on the review screen to inspect the results. **Retry** checks unresolved rows. **Resolve** accepts a specific YouTube recording and retains the original row position. **Cancel** discards the pending import. **Save playlist** opens the saved playlist for playback. A duplicate playlist name gets a numeric suffix.

| Input | Without sign-in | Limit |
|---|---|---|
| YouTube or YouTube Music watch link, youtu.be | Individual public recording metadata through YouTube oEmbed | A valid list parameter selects the playlist |
| YouTube or Music playlist | Available public recordings in source order | Unavailable or withheld entries cannot be recovered. A failed continuation or count mismatch marks a partial list |
| YouTube Music album | Music browse link with an MPRE identifier or an OLAK playlist | Availability varies by region and catalogue |
| Spotify track or album | Exact public MusicBrainz URL relationship, then catalogue matching | Missing, conflicting or incomplete metadata falls back to a Spotify preview |
| Spotify playlist | Spotify title and link preview only | The public embed has no supported track enumeration method |
| Private or saved library | Optional browser-based account access | Subject to the provider's audience, grants, ownership and quotas |

A displayed count describes available metadata. Playback can still be declined. The importer will not silently save a partial selection. If the source gives no total, the review screen says so. Track names, artist credits, album metadata and duration are used where available. When a duration is provided, a match needs a known duration within 3.5 seconds. A conflicting album, alternate title, multiple candidate IDs or absent evidence leaves a row for review. Matching is conservative and can still make mistakes. An unavailable source row cannot be identified automatically.

Public YouTube collections retain bounded names and descriptions. An eligible thumbnail supplies the playlist's first cover. Playlists allow up to 10,000 entries. Individual library, network and backup byte limits also apply. Repeated positions survive import. The playback queue retains its own deduplication rules. Matching runs one lookup at a time and gives opening, recovering, and interactive searches priority. The same recording can reuse an earlier result during the import. Cancel leaves any already-started bounded request to finish and discards its result.

## Why Spotify access varies

The [official oEmbed response](https://developer.spotify.com/personal/documentation/embeds/reference/oembed) describes a player. The [iframe controls](https://developer.spotify.com/partner/documentation/embeds/references/iframe-api) do not expose a paginated track collection. A live public playlist check returned title, image and player fields only. Neither a rendered preview nor page metadata establishes a complete list. The [playlist items API](https://developer.spotify.com/personal/documentation/web-api/reference/get-playlists-items) requires authorization. Spotify's [terms](https://developer.spotify.com/personal/documentation/terms) restrict automated scraping, and its [policy](https://developer.spotify.com/policy) limits transfers. Sondle does not extract website state, use anonymous web-player tokens or scrape embeds.

The open-source [Sideload](https://github.com/marctorrelles/sideload) and [spotify-to-ytmusic](https://github.com/JoseVega792/spotify-to-ytmusic) projects illustrate the OAuth, hosted-worker or export trade-offs. A provider library cannot grant access to a protected endpoint. Connected Spotify import remains restricted to the user's own playlists or saved music. Legacy local exports remain optional. Sondle never requests Spotify audio.

For individual tracks and albums, Sondle submits a canonical Spotify URL with tracking parameters removed to the [MusicBrainz public API](https://musicbrainz.org/doc/MusicBrainz_API). It requires one active recording or release ID and checks track counts and positions on every returned disc. MusicBrainz coverage is community-maintained. A live lookup for Spotify album `6dVIqQ8qmQ5GBnJ9shOYGE` matched release `30702389-5c67-4438-9ea0-2351c8de0f1d` with 12 of 12 rows. Other links returned no relationship, and one request encountered a temporary service error. Requests share the importer HTTP client and respect [MusicBrainz rate limits](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting).

## Google and YouTube

The existing [desktop authorization flow](https://developers.google.com/youtube/v3/guides/auth/installed-apps) uses the external browser, PKCE, state checking and a loopback callback. The only requested YouTube scope is `youtube.readonly` for private library reads. Basic Google identity alone cannot grant that access. Publishing the consent screen alone does not complete [Google verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification). No new Google Cloud configuration or non-tester approval is claimed.

The native resolver is unofficial. Google authorization for library data does not authorize independent audio extraction. Review [YouTube API policies](https://developers.google.com/youtube/terms/developer-policies) before extending the OAuth audience. See [account setup and review](ACCOUNTS.md). Public link handling, local imports and playback remain independent of the optional library login.
