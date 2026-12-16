# Music links in Sondle 0.1.2

Open **Settings → Connections and imports** and paste one link. Select **Read link**. For metadata sources, choose **Match tracks**. Use the arrows on the review screen to inspect the results. **Retry** checks unresolved rows. **Resolve** accepts a specific YouTube recording and retains the original row position. **Cancel** stops the current review. A transfer draft remains until you save or discard it. **Save playlist** opens the saved playlist for playback. A duplicate playlist name gets a numeric suffix.

| Input | Without sign-in | Limit |
|---|---|---|
| YouTube or YouTube Music watch link, youtu.be | Individual public recording metadata through YouTube oEmbed | A valid list parameter selects the playlist |
| YouTube or Music playlist | Available public recordings in source order | Unavailable or withheld entries cannot be recovered. A failed continuation or count mismatch marks a partial list |
| YouTube Music album | Music browse link with an MPRE identifier or an OLAK playlist | Availability varies by region and catalogue |
| Spotify track or album | Exact public MusicBrainz URL relationship, then catalogue matching | Missing, conflicting or incomplete metadata falls back to a Spotify preview |
| Spotify playlist | Read the name, then transfer in your browser or paste the selected songs | Spotify's public link does not provide the complete track list |
| Spotify track links together | Look up exact MusicBrainz relationships in groups of 25 and match the results | Missing relationships need manual review |
| Artist and title lines | Match the songs in the order supplied | Two recordings with the same name and artist can require manual review |
| Private or saved library | Optional browser-based account access | Subject to the provider's audience, grants, ownership and quotas |

A displayed count describes available metadata. Playback can still be declined. The importer will not silently save a partial selection. If the source gives no total, the review screen says so. Track names, artist credits, album metadata and duration are used where available. When a duration is provided, a match needs a known duration within 3.5 seconds. A conflicting album, alternate title, multiple candidate IDs or absent evidence leaves a row for review. Matching is conservative and can still make mistakes. An unavailable source row cannot be identified automatically.

Public YouTube collections retain bounded names and descriptions. An eligible thumbnail supplies the playlist's first cover. Playlists allow up to 10,000 entries. Individual library, network and backup byte limits also apply. Repeated positions survive import. The playback queue retains its own deduplication rules. Matching runs one lookup at a time and gives opening, recovering, and interactive searches priority. The same recording can reuse an earlier result during the import. Cancel leaves any already-started bounded request to finish and discards its result.

## Move from Spotify

1. Select **Read link** for the Spotify playlist. Sondle first attempts a permitted read of a playlist you own if you already have an eligible connection. Otherwise choose **Transfer to YouTube Music** to open [TuneMyMusic](https://www.tunemymusic.com/transfer/spotify-to-youtube-music), or select [Soundiiz](https://soundiiz.com/tutorial/spotify-to-youtube-music).
2. Sign in to the service in the browser. Choose Spotify as the source and YouTube Music as the destination. Select the playlist, check requested access and review any missing or substituted recordings at the end. The service gets its own permissions. Sondle receives no sign-in or grant from that browser tab.
3. Copy the destination playlist link from YouTube Music. Sondle needs a readable playlist. Choose [unlisted](https://support.google.com/youtube/answer/3127309) if suitable. Anyone with the link can view and reshare it. Private lists generally need authorized access. Sondle never changes visibility.
4. Return to **Connections and imports**. Use **Paste** to replace the field and read the clipboard selection once. To assemble several parts, paste one link per line in the desired order using Ctrl+V, then choose **Read & merge**. The input accepts up to 32 distinct playlist links and 10,000 combined tracks. A repeated playlist link is flagged. Repeated tracks within or between parts are retained. A failed part stops the merge.
5. Compare the count with the destination and the original service report. A complete destination can still omit Spotify tracks. Use the arrows to check individual recordings. **Save & play** saves the playlist and starts the first track.

A local transfer.json file in the Windows Sondle profile stores the draft name and the destination IDs submitted for reading. Links are normalized without tracking parameters. Closing the window leaves this draft for the next import, even across restarts. Reopen and read the links to refresh the preview. **Discard transfer** removes the draft. Text you have not submitted is transient. There is no clipboard watcher.

### Transfer service comparison

Checked 16 December 2026. [YouTube Music Help](https://support.google.com/youtubemusic/answer/14729358) lists both browser services and describes an in-app transfer where available. Check the current offer before transferring. The limits shown by Sondle are guidance and never enforced by the player. No subscription is purchased automatically.

| Service | Free allowance | Paid option advertised in USD |
|---|---|---|
| [TuneMyMusic](https://www.tunemymusic.com/help?fsource=spotify) | Up to 500 tracks, without assuming any quota reset | $4.50 monthly or $24 annually |
| [Soundiiz](https://soundiiz.com/pricing) | One playlist at a time, up to 200 selected songs per playlist | Premium $5 monthly or $39 annually |
| [SongShift](https://www.songshift.com/faq) | 200 songs per transfer on iPhone and iPad | Requires an additional mobile app for this workflow |

TuneMyMusic is the default for its larger published free allowance and dedicated browser flow. We found no free documented return callback for this workflow. Its [developer API](https://www.tunemymusic.com/developers/api) requires a Premium key kept on a server. Sondle opens the provider page without attaching the source URL or credentials. Provider access and available recordings vary by account and territory. [YouTube Music lists India](https://support.google.com/youtubemusic/answer/6313540) among supported markets. This does not establish transfer availability in every country. Use a local file for larger libraries when an online plan is unsuitable.

### Files and limits

Use **Other file imports** for Spotify account playlist JSON, YouTube Takeout CSV, [Exportify CSV](https://github.com/watsonbox/exportify/blob/master/README.md), Artist - Title text or UTF-8 extended M3U/M3U8 with one EXTINF artist and title per entry. Sondle reads the labels and ignores referenced paths and media URLs. CSV supports escaped quotes and commas with one record per line. Inputs are limited to 4 MiB, song text to 1 MiB and playlists to 10,000 entries each. Extract trusted files yourself first. Archives are never unpacked by Sondle. Library backups use the separate backup and restore screen.

## Paste songs without exporting files

If you already connected an eligible Spotify account, **Read link** first tries to read a playlist you own. For a shared playlist, the link fills in its name. Select **Use songs** to stay in Sondle. To supply the songs, select a track in Spotify desktop and press **Ctrl+A**, then **Ctrl+C**. If your client copies track links, paste them into Sondle with **Ctrl+V** and choose **Read songs**. You can also paste multiple Spotify track links directly into the original link field. There is no automatic clipboard monitoring.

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
