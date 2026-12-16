# Sondle 0.1.1 for Windows x64

## Changelog

* A refused audio link leaves the playback cache immediately. If YouTube refuses a media request, Sondle can move on to one different track already in your queue. Repeated denials, login requirements and rate limits still stop playback.
* Paste multiple Spotify track links together, or use **Paste songs** for a list of **Artist - Title** lines. Sondle keeps the original order and repeated tracks and shows how many entries need review.
* A Spotify playlist link opens a song input with the playlist name. If you already have an authorized Spotify connection, Sondle first checks for an owned playlist it can read directly. A shared playlist URL alone cannot supply a complete track list.

## Technical details

The native player starts with a small audio prefix. During steady playback it requests up to 256 KiB at once for versioned audio and goes back to 64 KiB after transient failures. It never retries a refused range. These changes reduce requests and the impact of a refusal. YouTube still controls access to each recording.

MusicBrainz checks groups of up to 25 canonical track links. Coverage varies. Unidentified tracks keep their original positions for manual resolution. The count reflects the pasted selection, which can differ from the number of tracks on Spotify. No new runtime or background service is required.

## Installation

Close Sondle and run Sondle-Setup-x64.exe, or extract the portable ZIP into a new directory. Keep your existing Sondle profile. The installer has no Windows Authenticode signature.
