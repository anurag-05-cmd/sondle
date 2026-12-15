"""Promote a reviewed Windows candidate without running downloaded code."""
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

REPO = "anurag-05-cmd/sondle"
ROOT = Path(__file__).resolve().parents[1]
NOTES = ROOT / ".github/windows-preview.md"
FILES = ("Sondle-Portable-x64.zip", "Sondle-Setup-x64.exe")


def require(valid, message):
    if not valid:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read_plan():
    plan = json.loads((ROOT / ".github/windows-preview.json").read_text("utf-8"))
    require(re.fullmatch(r"windows-\d+\.\d+\.\d+-preview\.[1-9]\d*", plan["tag"]), "Invalid tag")
    require(re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}", plan["commit"]), "Invalid source")
    require(all(type(plan[k]) is int and plan[k] > 0 for k in ("run", "artifact")), "Invalid IDs")
    require(sorted(plan["files"]) == list(FILES), "Unexpected release files")
    for digest in [plan["archive_sha256"], *plan["files"].values()]:
        require(re.fullmatch(r"[a-f0-9]{64}", digest), "Invalid digest")
    notes = NOTES.read_text("utf-8")
    require(all(x in notes for x in (plan["tag"], plan["commit"], str(plan["run"]))),
            "Release notes disagree with promotion record")
    return plan


def validate_origin(plan, run, artifact):
    require(run["id"] == plan["run"] and run["head_sha"] == plan["commit"]
            and run["head_branch"] == "sondle-upgrades" and run["event"] == "push"
            and run["path"] == ".github/workflows/candidate.yml"
            and run["head_repository"]["full_name"] == REPO
            and run["status"] == "completed" and run["conclusion"] == "success",
            "Expected a passing Sondle candidate push")
    require(artifact["id"] == plan["artifact"] and artifact["name"] == "Sondle-candidate"
            and artifact["workflow_run"]["id"] == plan["run"]
            and artifact["digest"] == "sha256:" + plan["archive_sha256"]
            and not artifact["expired"], "Unexpected candidate archive")


def stage(plan, archive, dest):
    require(sha(archive) == plan["archive_sha256"], "Archive digest mismatch")
    with zipfile.ZipFile(archive) as bundle:
        for name in (*FILES, "SHA256SUMS"):
            member = "dist/" + name
            require(bundle.namelist().count(member) == 1, "Missing or duplicate asset")
            require(bundle.getinfo(member).file_size < 128 * 1024 * 1024, "Oversized asset")
            with bundle.open(member) as src, (dest / name).open("xb") as out:
                shutil.copyfileobj(src, out)
    expected = []
    for name in FILES:
        digest = sha(dest / name)
        require(digest == plan["files"][name], "Release file digest mismatch")
        expected.append(f"{digest}  {name}")
    require((dest / "SHA256SUMS").read_text("ascii").splitlines() == expected, "Bad checksums")


def api(route):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}/{route}"]))


def promote():
    p = read_plan()
    endpoint = f"actions/artifacts/{p['artifact']}"
    validate_origin(p, api(f"actions/runs/{p['run']}"), api(endpoint))
    with tempfile.TemporaryDirectory() as tmp:
        dest = Path(tmp)
        archive = dest / "candidate.zip"
        with archive.open("xb") as stream:
            subprocess.run(["gh", "api", f"repos/{REPO}/{endpoint}/zip"], stdout=stream, check=True)
        stage(p, archive, dest)
        tag = p["tag"]
        require(not any(ref["ref"] == "refs/tags/" + tag for ref in api("git/matching-refs/tags/" + tag)),
                "Existing tag, refusing to overwrite")
        names = (*FILES, "SHA256SUMS")
        subprocess.run(["gh", "release", "create", tag, "--repo", REPO, "--target", p["commit"],
                        "--title", "Sondle for Windows · " + tag.removeprefix("windows-"),
                        "--prerelease", "--latest=false", "--notes-file", NOTES,
                        *(dest / name for name in names)], check=True)
        verify_public(p, dest)


def verify_public(plan, dest):
    tag = plan["tag"]
    release = api("releases/tags/" + tag)
    require(release["prerelease"] and not release["draft"], "Unexpected release visibility")
    require(api("git/ref/tags/" + tag)["object"]["sha"] == plan["commit"], "Wrong source tag")
    for name in (*FILES, "SHA256SUMS"):
        url = f"https://github.com/{REPO}/releases/download/{tag}/{name}"
        target = dest / ("public-" + name)
        subprocess.run(["curl", "-q", "--proto", "=https", "--fail", "--silent", "--show-error",
                        "--location", "--retry", "4", "--retry-all-errors", "--max-time", "90",
                        "--output", target, url], check=True)
        require(sha(target) == sha(dest / name), "Public download mismatch")
        print(f"Anonymous download verified  {url}  {sha(target)}", flush=True)


if __name__ == "__main__":
    promote()
