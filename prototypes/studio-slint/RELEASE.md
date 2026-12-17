# Sondle 0.2.2 for Windows x64

## Changelog

- Playback errors keep your recording, position and queue. Choose Retry or open the recording on YouTube. You can opt into skipping failed songs in Queue. Failed seeks never trigger that option.
- Seeking waits for the player to confirm the position. Repeated seeks reuse verified audio in memory and keep pause state.

- Right-click an eligible song or use Download in Now Playing. Downloads lists your transfers and saved music, with playback, progress, retry, cancellation and storage controls. Existing files stay in place. Browse open music to find eligible tracks. YouTube streaming links do not include download permission.
- Sondle now shows a notification when a signed update is available. Download it from the notice or use the link above Settings to review the release. Dismissing the notice keeps the link available. Restart and install when you are ready.
- The player can use a valid AAC stream even when another format in the same response is malformed.
- Temporary failures while preparing the next song no longer automatically stop the queue. Press Play after an interrupted network transfer to resume from the last played position.
- Playback now handles servers that return shorter verified byte ranges. Sondle discards unavailable and rate-limited audio links from its cache.

## Technical details

YouTube can still refuse audio or require verification, including after playback begins. A failed request does not mean the recording has ended.

Next-track preparation waits until the final 15 seconds when the duration is known. Authentication, DRM, rate limits and provider refusals are respected. A valid update signature is required before a release is offered. Manual-only and offline preferences remain in effect. Update notifications apply to releases after 0.2.2.
