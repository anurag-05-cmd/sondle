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


def stable(plan):
    return plan.get("tag", "").startswith("v")


def player(plan):
    return "veloce.exe" if stable(plan) else "sondle.exe"


def validate_update(plan):
    manifest = plan["update"]
    require(set(manifest) == {"version","size","sha256","signature"}, "Unexpected manifest fields")
    require(manifest["version"] == plan["tag"].removeprefix("windows-").removeprefix("v"), "Update version mismatch")
    require(type(manifest["size"]) is int and 0 < manifest["size"] <= 96 * 1024 * 1024,
            "Bad player size")
    require(re.fullmatch("[0-9a-f]{64}", manifest["sha256"])
            and re.fullmatch("[0-9a-f]{128}", manifest["signature"]), "Malformed update")
    verified = subprocess.run(["node", ROOT / "ci/verify-update.mjs"],
                              input=json.dumps(manifest).encode("ascii"), check=False)
    require(verified.returncode == 0, "Player signature rejected")


def stage_update(plan, dest):
    # Never execute the candidate in the publishing job.
    validate_update(plan)
    doc = plan["update"]
    with zipfile.ZipFile(dest / FILES[0]) as package:
        require(package.namelist().count("sondle.exe") == 1, "Missing or duplicate player")
        require(package.getinfo("sondle.exe").file_size == doc["size"], "Player size mismatch")
        with package.open("sondle.exe") as src, (dest / player(plan)).open("xb") as out:
            shutil.copyfileobj(src, out)
    require(sha(dest / player(plan)) == doc["sha256"], "Signed player mismatch")
    (dest / "sondle-update.json").write_text(json.dumps(doc), "ascii")
    with (dest / "SHA256SUMS").open("a", encoding="ascii") as sums:
        for name in (player(plan), "sondle-update.json"):
            sums.write(f"{sha(dest / name)}  {name}\n")


def assets(plan):
    extra = (player(plan), "sondle-update.json") if "update" in plan else ()
    return (*FILES, "SHA256SUMS", *extra)


def read_plan(production=False):
    from release_notes import validate, load
    path = ".github/windows-stable.json" if production else ".github/windows-preview.json"
    plan = json.loads((ROOT / path).read_text("utf-8"))
    pattern = r"v\d+\.\d+\.\d+" if production else r"windows-\d+\.\d+\.\d+-preview\.[1-9]\d*"
    require(re.fullmatch(pattern, plan["tag"]), "Invalid tag")
    require(re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}", plan["commit"]), "Invalid source")
    require(all(type(plan[k]) is int and plan[k] > 0 for k in ("run", "artifact")), "Invalid IDs")
    require(sorted(plan["files"]) == list(FILES), "Unexpected release files")
    for digest in [plan["archive_sha256"], *plan["files"].values()]:
        require(re.fullmatch(r"[a-f0-9]{64}", digest), "Invalid digest")
    if "update" in plan:
        validate_update(plan)
    else:
        require(re.fullmatch(r"windows-0\.1\.0-preview\.[1-4]",plan["tag"]), "Missing signed update")
    if production:
        load(plan["tag"])
        return plan
    notes = NOTES.read_text("utf-8")
    if not re.fullmatch(r"windows-0\.1\.0-preview\.[1-5]", plan["tag"]):
        validate(notes)
    require(all(x in notes for x in (plan["tag"], plan["commit"], str(plan["run"]))),
            "Release notes disagree with promotion record")
    return plan


def validate_origin(plan, run, artifact):
    branch = "release/" + plan["tag"][1:] if stable(plan) else "sondle-upgrades"
    artifact_name = "Sondle-Windows" if stable(plan) else "Sondle-candidate"
    require(run["id"] == plan["run"] and run["head_sha"] == plan["commit"]
            and run["head_branch"] == branch and run["event"] == "push"
            and run["path"] == ".github/workflows/candidate.yml"
            and run["head_repository"]["full_name"] == REPO
            and run["status"] == "completed" and run["conclusion"] == "success",
            "Expected a passing Sondle candidate push")
    require(artifact["id"] == plan["artifact"] and artifact["name"] == artifact_name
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


def promote(production=False):
    p = read_plan(production)
    endpoint = f"actions/artifacts/{p['artifact']}"
    validate_origin(p, api(f"actions/runs/{p['run']}"), api(endpoint))
    with tempfile.TemporaryDirectory() as tmp:
        dest = Path(tmp)
        archive = dest / "candidate.zip"
        with archive.open("xb") as stream:
            subprocess.run(["gh", "api", f"repos/{REPO}/{endpoint}/zip"], stdout=stream, check=True)
        stage(p, archive, dest)
        if "update" in p:
            stage_update(p, dest)
        tag = p["tag"]
        require(not any(ref["ref"] == "refs/tags/" + tag for ref in api("git/matching-refs/tags/" + tag)),
                "Existing tag, refusing to overwrite")
        names = assets(p)
        flags = ["--prerelease", "--latest=false"]
        notes = NOTES
        if production:
            from release_notes import load
            notes = dest / "stable-notes.md"
            notes.write_text(load(tag) + f"\n[Validated source](https://github.com/{REPO}/tree/{p['commit']}) · "
                             f"[Windows validation](https://github.com/{REPO}/actions/runs/{p['run']})\n", "utf-8")
            flags = ["--latest"]
        subprocess.run(["gh", "release", "create", tag, "--repo", REPO, "--target", p["commit"],
                        "--title", "Sondle for Windows · " + tag.removeprefix("windows-"),
                        *flags, "--notes-file", notes,
                        *(dest / name for name in names)], check=True)
        verify_public(p, dest)


def verify_public(plan, dest):
    tag = plan["tag"]
    release = api("releases/tags/" + tag)
    require(release["prerelease"] == (not stable(plan)) and not release["draft"], "Unexpected release visibility")
    require(api("git/ref/tags/" + tag)["object"]["sha"] == plan["commit"], "Wrong source tag")
    for name in assets(plan):
        url = f"https://github.com/{REPO}/releases/download/{tag}/{name}"
        target = dest / ("public-" + name)
        subprocess.run(["curl", "-q", "--proto", "=https", "--fail", "--silent", "--show-error",
                        "--location", "--retry", "4", "--retry-all-errors", "--max-time", "90",
                        "--output", target, url], check=True)
        require(sha(target) == sha(dest / name), "Public download mismatch")
        print(f"Anonymous download verified  {url}  {sha(target)}", flush=True)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser()
    parser.add_argument("--stable", action="store_true")
    promote(parser.parse_args().stable)
