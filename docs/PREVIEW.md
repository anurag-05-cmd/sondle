# Publishing Windows previews

The public download comes from a GitHub prerelease. Ordinary code pushes only run checks. The existing stable tag workflow stays separate.

1. Push the reviewed player to `sondle-upgrades`. Wait for the candidate workflow and verify the installer, portable ZIP, required notices and linked dependency sources.
2. On `main`, edit `.github/windows-preview.json` to record a new unique `windows-X.Y.Z-preview.N` tag, full commit, successful run ID, artifact ID, archive SHA-256 from GitHub and both file hashes. Update `.github/windows-preview.md` with the matching source, run, links and limitations.
3. Review both files together. A push changing the JSON on main authorizes public distribution. The publisher checks origin, hashes, release notes and tag availability before sending the original bytes to GitHub Releases. It never runs a downloaded executable.
4. Check the anonymous download diagnostics and update the download links in the homepage. Keep previous versioned links intact. If a run fails, inspect the release and tag before retrying. Manual dispatch uses the same checks and refuses to replace existing tags.

The preview tag prefix keeps unsigned builds out of the signed player update feed. Publishing uses the temporary Actions token. No personal token or signing credential is needed for these previews.
