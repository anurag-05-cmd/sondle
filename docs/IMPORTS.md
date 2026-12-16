# Music links in Sondle 0.1.1

Open **Settings → Connections and imports** and paste one link. Select **Read link**. For metadata sources, choose **Match tracks**. Use the arrows on the review screen to inspect the results. **Retry** checks unresolved rows. **Resolve** accepts a specific YouTube recording and retains the original row position. **Cancel** discards the pending import. **Save playlist** opens the saved playlist for playback. A duplicate playlist name gets a numeric suffix.

| Input | Without sign-in | Limit |
|---|---|---|
| YouTube or YouTube Music watch link, youtu.be | Individual public recording metadata through YouTube oEmbed | A valid list parameter selects the playlist |
| YouTube or Music playlist | Available public recordings in source order | Unavailable or withheld entries cannot be recovered. A failed continuation or count mismatch marks a partial list |
| YouTube Music album | Music browse link with an MPRE identifier or an OLAK playlist | Availability varies by region and catalogue |
| Spotify track or album | Exact public MusicBrainz URL relationship, then catalogue matching | Missing, conflicting or incomplete metadata falls back to a Spotify preview |
| Spotify playlist | Read the name, then paste the selected songs | Spotify's public link does not provide the complete track list |
| Spotify track links together | Look up exact MusicBrainz relationships in groups of 25 and match the results | Missing relationships need manual review |
| Artist and title lines | Match the songs in the order supplied | Two recordings with the same name and artist can require manual review |
| Private or saved library | Optional browser-based account access | Subject to the provider's audience, grants, ownership and quotas |

A displayed count describes available metadata. Playback can still be declined. The importer will not silently save a partial selection. If the source gives no total, the review screen says so. Track names, artist credits, album metadata and duration are used where available. When a duration is provided, a match needs a known duration within 3.5 seconds. A conflicting album, alternate title, multiple candidate IDs or absent evidence leaves a row for review. Matching is conservative and can still make mistakes. An unavailable source row cannot be identified automatically.

Public YouTube collections retain bounded names and descriptions. An eligible thumbnail supplies the playlist's first cover. Playlists allow up to 10,000 entries. Individual library, network and backup byte limits also apply. Repeated positions survive import. The playback queue retains its own deduplication rules. Matching runs one lookup at a time and gives opening, recovering, and interactive searches priority. The same recording can reuse an earlier result during the import. Cancel leaves any already-started bounded request to finish and discards its result.

## Paste songs without exporting files

If you already connected an eligible Spotify account, **Read link** first tries to read a playlist you own. For a shared playlist, the link fills in its name. To supply the songs, select a track in Spotify desktop and press **Ctrl+A**, then **Ctrl+C**. If your client copies track links, paste them into Sondle with **Ctrl+V** and choose **Read songs**. You can also paste multiple Spotify track links directly into the original link field. There is no automatic clipboard monitoring.

If you have a text list, choose **Paste songs** or use the song input shown after reading the playlist link. Use one `Artist - Title` per line. The parser also accepts a tab, en dash or em dash between the two fields. Uploads and export files are unnecessary. Each selection is limited to 1 MiB and 10,000 rows.

Check the pasted count against the source. Sondle cannot detect a client that copied only part of a list. **Match tracks** starts catalogue searches. **Retry** repeats identification for missing metadata and searches for unmatched tracks. **Resolve** lets you fill a missing position with a specific YouTube link. **Save playlist** saves only matched and resolved tracks. Saving with unresolved rows creates a partial playlist.

Only canonical track links go to [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API). Matching searches YouTube with titles and artists. A clipboard list and its originating playlist link are distinct inputs. Sondle does not assume that a similarly titled playlist on another service has the same tracks.

## Why Spotify access varies

The [official oEmbed response](https://developer.spotify.com/personal/documentation/embeds/reference/oembed) describes a player. The [iframe controls](https://developer.spotify.com/partner/documentation/embeds/references/iframe-api) do not expose a paginated track collection. A live public playlist check returned title, image and player fields only. Neither a rendered preview nor page metadata establishes a complete list. The [playlist items API](https://developer.spotify.com/personal/documentation/web-api/reference/get-playlists-items) requires authorization. Spotify's [terms](https://developer.spotify.com/personal/documentation/terms) restrict automated scraping, and its [policy](https://developer.spotify.com/policy) limits transfers. Sondle does not extract website state, use anonymous web-player tokens or scrape embeds.

[spotDL's playlist reader](https://github.com/spotDL/spotify-downloader/blob/master/spotdl/types/playlist.py) reads playlist items using an [authenticated Spotify client](https://github.com/spotDL/spotify-downloader/blob/master/spotdl/utils/spotify.py). [ListenBrainz](https://listenbrainz.readthedocs.io/en/latest/users/api/playlist.html) also requires a user token for Spotify playlist import. Other projects such as [SpotiGrab](https://github.com/mathinraj/SpotiGrab---Your-Spotify-Downloader) scrape Spotify's embeds. None gives Sondle a supported, anonymous list of an arbitrary playlist's songs.

The open-source [Sideload](https://github.com/marctorrelles/sideload) and [spotify-to-ytmusic](https://github.com/JoseVega792/spotify-to-ytmusic) projects illustrate the OAuth, hosted-worker or export trade-offs. A provider library cannot grant access to a protected endpoint. Connected Spotify import remains restricted to the user's own playlists or saved music. Legacy local exports remain optional. Sondle never requests Spotify audio.

For individual tracks and albums, Sondle submits a canonical Spotify URL with tracking parameters removed to the [MusicBrainz public API](https://musicbrainz.org/doc/MusicBrainz_API). It requires one active recording or release ID and checks track counts and positions on every returned disc. MusicBrainz coverage is community-maintained. A live lookup for Spotify album `6dVIqQ8qmQ5GBnJ9shOYGE` matched release `30702389-5c67-4438-9ea0-2351c8de0f1d` with 12 of 12 rows. Other links returned no relationship, and one request encountered a temporary service error. Requests share the importer HTTP client and respect [MusicBrainz rate limits](https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting).

## Google and YouTube

The existing [desktop authorization flow](https://developers.google.com/youtube/v3/guides/auth/installed-apps) uses the external browser, PKCE, state checking and a loopback callback. The only requested YouTube scope is `youtube.readonly` for private library reads. Basic Google identity alone cannot grant that access. Publishing the consent screen alone does not complete [Google verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification). No new Google Cloud configuration or non-tester approval is claimed.

The native resolver is unofficial. Google authorization for library data does not authorize independent audio extraction. Review [YouTube API policies](https://developers.google.com/youtube/terms/developer-policies) before extending the OAuth audience. See [account setup and review](ACCOUNTS.md). Public link handling, local imports and playback remain independent of the optional library login.
