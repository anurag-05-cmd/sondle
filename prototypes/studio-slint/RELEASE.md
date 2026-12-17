# Sondle 0.2.2 for Windows x64

## Changelog

- Sondle now shows a notification when a signed update is available. Download it from the notice or use the link above Settings to review the release. Dismissing the notice keeps the link available. Restart and install when you are ready.
- The player can use a valid AAC stream even when another format in the same response is malformed.
- Temporary failures while preparing the next song no longer automatically stop the queue. Press Play after an interrupted network transfer to resume from the last played position.
- Playback now handles servers that return shorter verified byte ranges. Sondle discards unavailable and rate-limited audio links from its cache.

## Technical details

Next-track preparation waits until the final 15 seconds when the duration is known. Authentication, DRM, rate limits and provider refusals are respected. A valid update signature is required before a release is offered. Manual-only and offline preferences remain in effect. Update notifications apply to releases after 0.2.2.
