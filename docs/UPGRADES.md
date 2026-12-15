# Windows upgrade candidate

Windows previews use GitHub Releases for distribution. The production
cloud endpoint remains unset. CI artifacts are only for testing and promotion.

## Distribution

The Studio release target uses the existing optimized, stripped native
profile. The installer is a per-user Inno Setup 6 build for Windows 10/11
x64. Inno provides built-in upgrade identity, uninstall registration,
shortcuts, Restart Manager integration and silent mode. NSIS offers a small
stub but needs more custom maintenance for this uninstall flow. MSIX would
change the portable update model and require a trusted package identity.
Review [Inno licensing](https://jrsoftware.org/isinfo.php) for commercial use.

The Windows candidate job consumes only the Studio executable. It downloads
the existing pinned resolver and JavaScript runtime, verifies both SHA-256
digests before packaging, adds third-party notices, and runs setup twice on a
disposable runner. The job checks library survival after silent uninstall.
Check both SHA256SUMS files, including the one inside the ZIP. A portable
installation needs all the files in one writable directory. Extract the ZIP
in full, including the _internal directory. The pinned Windows x64 yt-dlp
archive contains its Python runtime. The installer places these files once
so the helper can start without unpacking itself into TEMP on each track. Both variants
share the Windows profile at %LOCALAPPDATA%/Sondle. Audio files are never
removed. Removing the local profile on uninstall affects other copies.

Silent install accepts /VERYSILENT /SUPPRESSMSGBOXES /NORESTART.
Add /TASKS="desktop" for the desktop shortcut. Silent uninstall with the
same flags preserves the profile. The interactive prompt removes the
library and session documents. Cover cache and legacy Veloce files may
remain. This is not a secure erase.

Keep SONDLE_BUNDLES_APPROVED unset until corresponding source for the
[GPL-covered yt-dlp executable](https://github.com/yt-dlp/yt-dlp#licensing),
all licence notices, runtime dependencies and clean Windows VM tests have
been reviewed. The packaged CLI is a separate upstream program. Review
the exact pinned releases, including the [QuickJS license](https://github.com/quickjs-ng/quickjs/blob/v0.18.0/LICENSE).
The variable gates extra release assets. CI artifacts remain for testing.
No release should be tagged merely to try the installer.

## Updates

Preview 4 and earlier require a one-time manual upgrade. Starting with
Preview 5, open Settings and choose **Check for updates**. Preview builds
start on **Prereleases**. Select **Stable only** to wait for stable builds.
The mode control cycles between manual, daily checks and auto-download.
Automatic checks wait for an idle player and run at most daily within one
open session. Restarting can trigger another check. Use **Download update**
and **Restart and install** when ready. Both distributions need write access
to the player directory.

The Windows publisher uses an offline Ed25519 key on the maintainer's PC.
Only the public pin in `prototypes/studio-slint/publisher.hex` belongs in Git.
The signing tool uses Windows current-user DPAPI. Keep the encrypted key
and its Windows profile protected. Never attach a private key to a release
or paste one into a workflow. See the [promotion procedure](https://github.com/anurag-05-cmd/sondle/blob/main/docs/PREVIEW.md).
The preview tag must be `windows-` followed by the Studio package version.
For a stable tag beginning with `v`, the existing CI signer is separate.
It needs SONDLE_UPDATE_KEY and SONDLE_SIGNING_KEY in the protected release
environment. An unrelated signing key will fail verification on existing clients.
A change of pin needs an update signed by the previously trusted key or a
manual reinstall. Run `node ci/test-sign.mjs` with disposable keys.

The signed UTF-8 message is five newline-separated fields including the
final empty field. They are sondle-windows-x64, version without v, byte
count, lowercase SHA-256 and empty string. The player checks Ed25519 before
downloading the executable from the matching GitHub Release. The filename
and repository are fixed. Release notes are untrusted text only.
Downloads use a bounded streaming buffer and resume with HTTP Range.
A full response restarts a partial download. Restart verifies the file again,
preserves a version-specific copy of the old executable and restores it if
replacement, the version probe or process launch fails. This does not detect
a crash after successful process creation or guarantee power-loss recovery.
The current protocol updates the player only. Dependency refreshes require
the full installer or ZIP. These signatures do not supply Windows Authenticode.

## Player

Search checks the music catalogue first. A weak title and artist match or
a request for more songs can add up to 20 video candidates. Live streams,
shorts, upcoming videos, invalid IDs and recordings longer than an hour
are excluded from this supplement. Results share a bounded, deduplicated
list. A failed or denied music search does not trigger another endpoint.

A refused connection or HTTP 502, 503 or 504 before audio arrives can
retry once after 480 ms. This uses the existing transfer retry budget.
Authentication and verification errors, 403 and 429 stop the attempt.

The GUI starts yt-dlp with a direct HTTPS AAC-LC selection and skips HLS
and DASH manifests. If that attempt reports no compatible format before it
has sent any media or valid transfer metadata, the player closes that process
and tries the full QuickJS resolver once. Access denials, verification and
rate limits stop playback. Prefix recovery retains the chosen resolver mode.
The next queued track can start resolving 15 to 45 seconds before the current
track ends, based on observed startup time and only after the current transfer
finishes. Startup still allows 60 seconds and subsequent stalls allow 20.

The wave button opens lyrics. Put a UTF-8 .lrc beside a local file under the
same base name. On an online track, select **Look up** to send title, artist,
duration and album (if known) to [LRCLIB](https://lrclib.net/docs.txt).
Sondle checks the returned recording and prefers timed lyrics over plain
text. Missing album metadata no longer prevents a full-credit match.
For an unmatched YouTube duet with a known album, the player tries the
first credited artist once. The album, title and duration checks still apply.
A timeout, rate limit, cancellation or unavailable service skips this retry.

If LRCLIB has no usable match or is unavailable, Sondle asks the bundled
yt-dlp for captions by YouTube video ID. It only does this for YouTube
entries. The subprocess uses simulation mode without media or subtitle
file output. It waits for audio and yields to new playback. Sondle accepts
only HTTPS YouTube timedtext for the same video, checks duration when known,
and rejects redirects and translated caption URLs. It prefers captions in
the recording language and labels automatic captions separately. Captions
can contain transcription mistakes. Some recordings have neither lyrics nor
captions. Closing the panel or changing tracks cancels pending helper work
and discards late network responses. Each track requires its own lookup.

Paired lyrics sharing a timestamp or a repeated separator such as `^`
start on the first text. **Show English** or **Show alternate** switches
the view and **Show original** returns to the first text. With a single
view on a YouTube track, **Find English** requests authored English
captions on demand for that same recording. If none exist, the original
view stays available. Sondle neither generates translations nor infers
the language of every recording.

There is no disk lyrics cache. Timestamped lines use the mixer clock. Back,
More and Follow control the line window. Negative and positive adjustments
move the lyric clock in 100 ms steps. Hardware latency can vary by endpoint.
The lookup has no paid API dependency. Do not infer rights to redistribute
lyrics from API access. Check [provider terms](https://lrclib.net/terms) and
rights for each target market before enabling public use. Musixmatch is
deferred pending a suitable display licence and API plan.

The Home shelf ranks bounded samples of history, known recordings,
playlists and likes. Daylight, Side streets, Heavy rotation, Time capsule
and Artist thread appear only when candidates qualify. Daily and weekly
rotation breaks ties. Completion requires 90% listened, skipping early
depresses affinity, and hidden tracks are excluded. Results are limited to
two tracks per artist except artist radio. Matching real cached album
references open provider track listings. Open sessions uses the embedded
open catalogue. There is no collaborative collection of listener data.
Release alerts, genre, decade, mood, language and region models are not
implemented. An ID is not proof of current availability.

See [sync deployment and API](../cloud/README.md) for account configuration,
data scope, quotas, conflict handling and session limits.

## Reproduction

Use the existing [Windows verification](WINDOWS.md) steps plus the following
commands on the same machine with the same display scale and profile policy.

~~~powershell
python -m unittest discover -s ci -p "test_*desktop*.py"
python -m unittest discover -s ci -p "test_bundle.py"
python -m unittest discover -s ci -p "test_budget.py"
node --experimental-sqlite --test cloud/test.mjs
node ci/test-sign.mjs
python ci/check_budget.py path/to/sondle.exe --combined
python ci/profile_desktop.py path/to/sondle.exe transition
~~~

The budget test reports resident working set and private committed bytes
separately. It fails on any partial sample or either tree peak exceeding
150,000,000 bytes. Idle and library measurements exclude three seconds
of startup. Smoke includes startup. The combined probe exercises an actual headless mixer, local timed lyrics, fixture search, ranking and construction of a metadata upload batch together. It makes no production cloud calls. Omit --combined for versions before this probe. These samples are not an OS memory
limit. They cannot certify worst-case network playback, simultaneous
online operations or individual feature costs.
