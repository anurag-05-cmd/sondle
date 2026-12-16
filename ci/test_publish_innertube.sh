#!/usr/bin/env bash
# Offline release checks. All API and public download calls are simulated.
set -euo pipefail
publisher="$(cd "$(dirname "$0")" && pwd)/publish_innertube.sh"
export RUNNER_TEMP
RUNNER_TEMP=$(mktemp -d)
cd "$RUNNER_TEMP"
export GH_REPO=anurag-05-cmd/sondle GITHUB_REF=refs/heads/experimental/innertube
export GITHUB_SHA=0123456789abcdef0123456789abcdef01234567 GITHUB_RUN_ID=12
export GITHUB_STEP_SUMMARY="$RUNNER_TEMP/summary"
setup=Sondle-InnerTube-Setup-x64.exe
zip=Sondle-InnerTube-Portable-x64.zip
printf 'windows test' > "$setup"
printf 'portable test' > "$zip"
sha256sum "$zip" "$setup" > SHA256SUMS
gh() {
    echo "$*" >> calls
    case "$*" in
        'release view innertube-latest') [[ "${STATE:-}" != new ]] ;;
        'release view '*) return 1 ;;
        'api '*'/git/ref/tags/'*) echo previous ;;
        'api '*'/compare/'*) echo "$STATE" ;;
        'api --method PATCH '*|release\ create\ *|release\ upload\ *|release\ edit\ *) ;;
        *) return 1 ;;
    esac
}
curl() {
    [[ "$*" == *"https://github.com/$GH_REPO/releases/download/"*"/Sondle-InnerTube-Setup-x64.exe"* ]]
    if [[ "${BAD_DOWNLOAD:-}" == yes ]]; then
        printf 'wrong' > "${!#}"
    else
        cp Sondle-InnerTube-Setup-x64.exe "${!#}"
    fi
}
export -f gh curl
STATE=new bash "$publisher"
grep -q '^release create innertube-latest .*--prerelease --latest=false' calls
grep -q '^release create innertube-0123456789ab .*--prerelease --latest=false' calls
grep -q '/innertube-latest/Sondle-InnerTube-Setup-x64.exe' summary
: > calls
STATE=ahead bash "$publisher"
grep -q '^api --method PATCH .*force=false' calls
grep -q '^release upload innertube-latest .*--clobber' calls
: > calls
STATE=behind bash "$publisher"
if grep -Eq 'PATCH|release upload|release edit' calls; then exit 1; fi
if BAD_DOWNLOAD=yes STATE=new bash "$publisher" >/dev/null 2>&1; then exit 1; fi
: > calls
if GITHUB_REF=refs/heads/main bash "$publisher"; then exit 1; fi
printf 'bad' > "$setup"
if STATE=new bash "$publisher" >/dev/null 2>&1; then exit 1; fi
[[ ! -s calls ]]
echo 'Experimental installer publishing checks passed.'
