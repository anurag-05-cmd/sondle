#!/usr/bin/env bash
# Run in the verified Windows artifact's dist directory. Only publish these three files.
set -euo pipefail
[[ "$GH_REPO" == anurag-05-cmd/sondle && "$GITHUB_REF" == refs/heads/experimental/innertube ]]
setup=Sondle-InnerTube-Setup-x64.exe
portable=Sondle-InnerTube-Portable-x64.zip
assets=("$setup" "$portable" SHA256SUMS)
sha256sum "$portable" "$setup" > "$RUNNER_TEMP/expected"
cmp "$RUNNER_TEMP/expected" SHA256SUMS
tag="innertube-${GITHUB_SHA:0:12}"
rolling=innertube-latest
base="https://github.com/$GH_REPO"
notes="$RUNNER_TEMP/notes.md"
cat > "$notes" <<EOF
[Download the Windows x64 installer]($base/releases/download/$tag/$setup) · [Portable ZIP]($base/releases/download/$tag/$portable) · [Checksums]($base/releases/download/$tag/SHA256SUMS)

Close both players. Run Setup to install **Sondle InnerTube** alongside stable Sondle or update your existing InnerTube installation in place. Both builds share your local library.

Experimental build from [${GITHUB_SHA:0:12}]($base/commit/$GITHUB_SHA). [Windows checks]($base/actions/runs/$GITHUB_RUN_ID) cover the engine, installer, upgrade, uninstall and local playback. YouTube availability varies by recording and network.
EOF
if [[ "${LIVE_CHECKED:-false}" == true ]]; then
    echo "This build also passed the native playback reference check." >> "$notes"
else
    echo "Live YouTube playback is unverified for this automatic build." >> "$notes"
fi

# Keep the per-build download usable if the rolling update fails.
if ! gh release view "$tag" >/dev/null 2>&1; then
    gh release create "$tag" "${assets[@]}" --target "$GITHUB_SHA" --prerelease --latest=false \
        --title "Sondle InnerTube · Windows x64 · ${GITHUB_SHA:0:7}" --notes-file "$notes"
fi

# Check the actual public route without GitHub credentials, including after a rerun.
verify_public() {
    local url="$base/releases/download/$1/$setup"
    curl --fail --silent --show-error --location --retry 5 --retry-all-errors \
        --max-time 60 --retry-max-time 120 "$url" -o "$RUNNER_TEMP/setup.exe"
    cmp "$setup" "$RUNNER_TEMP/setup.exe"
    echo "[$1 Windows installer]($url)" >> "$GITHUB_STEP_SUMMARY"
}
verify_public "$tag"

title="Sondle InnerTube · Latest experimental Windows installer"
if gh release view "$rolling" >/dev/null 2>&1; then
    # Advance a lightweight tag only by fast-forward. A delayed older build
    # must never replace the installer from a newer successful build.
    current=$(gh api "repos/$GH_REPO/git/ref/tags/$rolling" --jq '.object.sha')
    if [[ "$current" != "$GITHUB_SHA" ]]; then
        status=$(gh api "repos/$GH_REPO/compare/$current...$GITHUB_SHA" --jq '.status')
        if [[ "$status" == behind ]]; then
            echo "A newer installer is already public." >> "$GITHUB_STEP_SUMMARY"
            exit 0
        fi
        [[ "$status" == ahead ]]
        gh api --method PATCH "repos/$GH_REPO/git/refs/tags/$rolling" -f sha="$GITHUB_SHA" -F force=false >/dev/null
    fi
    gh release upload "$rolling" "${assets[@]}" --clobber
    gh release edit "$rolling" --prerelease --latest=false --title "$title" --notes-file "$notes"
else
    gh release create "$rolling" "${assets[@]}" --target "$GITHUB_SHA" --prerelease --latest=false \
        --title "$title" --notes-file "$notes"
fi
verify_public "$rolling"
