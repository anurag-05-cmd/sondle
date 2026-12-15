"""Package only an isolated, verified AMD64 Studio build and pinned tools."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

from desktop_release import ROOT, STUDIO, check_gui_subsystem, digest

RESOLVER_SHA = "838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7"
PINS = {
    "yt-dlp.exe": "d31440e11b6c086695ffc2e60561dafc95082766ad36d8ee3ee63ec2c63f2329",
    "qjs.exe": "ff03398d74ea6e6bd3a8e58058f7003225abcac229d7d57775b7aaae812a49c7",
}
NOTICES = ("QuickJS-LICENSE.txt", "yt-dlp-THIRD_PARTY_LICENSES.txt", "GPL-3.0.txt")


def checksums(folder):
    entries = sorted(p for p in folder.rglob("*") if p.is_file() and p.name != "SHA256SUMS")
    (folder / "SHA256SUMS").write_text("".join(
        f"{digest(p)}  {p.relative_to(folder).as_posix()}\n" for p in entries
    ), encoding="ascii", newline="\n")


def stage(binary, tools, folder):
    check_gui_subsystem(binary)
    folder.mkdir()
    shutil.copyfile(binary, folder / "sondle.exe")
    shutil.copyfile(ROOT / "LICENSE", folder / "LICENSE")
    resolver = tools / "yt-dlp_win.zip"
    if digest(resolver) != RESOLVER_SHA:
        raise ValueError("Invalid resolver archive")
    # Only extract the pinned upstream onedir payload. Never ship arbitrary
    # neighboring files, even from the CI dependency folder.
    with zipfile.ZipFile(resolver) as archive:
        for member in archive.infolist():
            name = member.filename
            parts = name.split("/")
            if (name != "yt-dlp.exe" and parts[0] != "_internal") or any(
                    part in (".", "..") or ":" in part or "\\" in part for part in parts):
                raise ValueError("Unexpected resolver archive layout")
            archive.extract(member, folder)
    if not (folder / "_internal").is_dir():
        raise ValueError("Missing resolver runtime")
    for name, expected in PINS.items():
        target = folder / name
        if name != "yt-dlp.exe":
            shutil.copyfile(tools / name, target)
        if digest(target) != expected:
            raise ValueError(f"Invalid dependency: {name}")
    for name in NOTICES:
        notice = tools / name
        if notice.stat().st_size < 100:
            raise ValueError(f"Missing notice: {name}")
        shutil.copyfile(notice, folder / name)
    checksums(folder)


def build(binary, tools, output, compiler):
    version = tomllib.loads((STUDIO / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    if output.exists():
        raise FileExistsError(output)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        source, dist = Path(tmp) / "Sondle", Path(tmp) / "dist"
        stage(binary, tools, source)
        dist.mkdir()
        with zipfile.ZipFile(dist / "Sondle-Portable-x64.zip", "x", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
            for p in sorted(source.rglob("*")):
                if p.is_file():
                    archive.write(p, p.relative_to(source).as_posix())
        from windows_icon import extract
        brand = Path(tmp) / "sondle.ico"
        brand.write_bytes(extract(binary))
        subprocess.run([compiler, f"/DVersion={version}", f"/DPayload={source}", f"/DBrandIcon={brand}",
                        f"/O{dist}", ROOT / "packaging" / "sondle.iss"], check=True)
        if not (dist / "Sondle-Setup-x64.exe").is_file():
            raise FileNotFoundError("Missing installer")
        checksums(dist)
        dist.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("tools", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--compiler", default="iscc")
    args = parser.parse_args()
    build(args.binary, args.tools, args.output.resolve(), args.compiler)
