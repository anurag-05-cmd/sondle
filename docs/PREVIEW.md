# Publishing Windows previews

The public download comes from a GitHub prerelease. Ordinary code pushes only run checks. The existing stable tag workflow stays separate.

1. Push the reviewed player to `sondle-upgrades`. Wait for the candidate workflow and verify the installer, portable ZIP, required notices and linked dependency sources.
2. On `main`, edit `.github/windows-preview.json` to record a new unique `windows-X.Y.Z-preview.N` tag, full commit, successful run ID, artifact ID, archive SHA-256 from GitHub and both file hashes. Update `.github/windows-preview.md` with the matching source, run, links and limitations.
3. Review both files together. A push changing the JSON on main authorizes public distribution. The publisher checks origin, hashes, release notes and tag availability before sending the original bytes to GitHub Releases. It never runs a downloaded executable.
4. Check the anonymous download diagnostics and update the download links in the homepage. Keep previous versioned links intact. If a run fails, inspect the release and tag before retrying. Manual dispatch uses the same checks and refuses to replace existing tags.

## Signed player updates

Starting with Preview 5 the player checks both Windows preview and stable tags. A signed player update requires a compatible installed yt-dlp and QuickJS runtime. Use the full installer or ZIP for runtime changes. Windows Authenticode signing of installers is separate.

Before pushing the plan in step 3, check out the reviewed candidate on the publisher's Windows machine. Confirm the version in the Studio manifest. Compare the verified player digest and size from the successful package log with the raw veloce.exe artifact from that same run. Use PowerShell 7 and Node.js to run `./ci/publisher.ps1 -Digest <sha256> -Size <bytes>` and place the returned public object under the plan's `update` field. Never sign a digest supplied by an issue, PR or unverified build. Keep the DPAPI-protected key outside Git. The original Windows account and machine are required for signing. Losing the key requires a new manually verified install to rotate the trust anchor.

The publishing job checks the signature against its pinned Ed25519 key, verifies the player extracted from the verified ZIP, and checks all five public downloads. The release signing key never enters GitHub Actions. The player rechecks the signature and binary digest before installation. The raw player asset is for the updater only. New users need the installer or the complete ZIP.

## Release notes

Every new preview needs exactly one Changelog and one Technical details heading in the promotion Markdown. Explain the user-visible change and summarize how it works in the first 1,000 characters for older clients. State migration requirements and service limitations. Run the promotion tests before changing the JSON. For a version tag such as v1.2.3, add docs/releases/v1.2.3.md with the same two sections before tagging. Run python ci/release_notes.py v1.2.3 to preview the text. Automated commit notes follow the reviewed summary.
