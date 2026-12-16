# Sondle 0.1.3 for Windows x64

## Changelog

- Search starts with local matches, reuses connections for songs and suggestions, and drops outdated requests. All combines tracks and music uploads. Open Music Videos, Albums, Artists or Playlists for dedicated searches. Podcasts opens shows and a first page of episodes with local resume support.
- Seeking keeps verified ranges in memory for the active recording, reuses the existing decoder, and skips obsolete work during rapid jumps. The player now distinguishes seeking from opening audio.

- Home now tries several recordings from your library to find unfamiliar songs and related artists. Refresh mixes rotates the selection. Right-click a song and choose Not interested to hide it from mixes.
- Smart Radio opens a related track list for a song. Smart Shuffle on a local playlist or mix adds discoveries to the play queue while leaving the original intact. It needs Home recommendations.
- Ctrl-click to toggle rows and Shift-click to select a range on the current page. Play, queue or save the selection together. Undo the last small queue edit. Back and forward remember playlist filtering, sorting and pagination.
- Imports now support YouTube links and local files only. Existing playlists are retained. Google library sign-in is held pending policy review. Cloudflare D1 remains a private pilot. Folder backup works without either connection.

## Technical details

The native Slint player requests up to four serial discovery pages per refresh and keeps up to 96 candidates in memory. Seed IDs and artist queries go to YouTube. Mix generation uses local listening, skips and saves. Coverage depends on provider availability. Queue undo retains one snapshot of at most 256 upcoming items.

Setup and portable downloads use the existing profile. The in-app update is Ed25519 signed. The installer has no Windows Authenticode signature.
