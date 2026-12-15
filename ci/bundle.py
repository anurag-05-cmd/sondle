"""Package only the verified experimental player and its notices."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

from desktop_release import ROOT, STUDIO, check_gui_subsystem, digest


def checksums(folder):
    entries = sorted(p for p in folder.rglob("*") if p.is_file() and p.name != "SHA256SUMS")
    (folder / "SHA256SUMS").write_text("".join(
        f"{digest(p)}  {p.relative_to(folder).as_posix()}\n" for p in entries
    ), encoding="ascii", newline="\n")


def stage(binary, folder):
    check_gui_subsystem(binary)
    folder.mkdir()
    shutil.copyfile(binary, folder / "sondle.exe")
    shutil.copyfile(ROOT / "LICENSE", folder / "LICENSE")
    notice = ROOT / "packaging" / "GPL-3.0.txt"
    if digest(notice) != "3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986":
        raise ValueError("Invalid license")
    shutil.copyfile(notice,folder/notice.name)
    checksums(folder)


def build(binary, output, compiler):
    version = tomllib.loads((STUDIO / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    if output.exists():
        raise FileExistsError(output)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        source, dist = Path(tmp) / "Sondle", Path(tmp) / "dist"
        stage(binary, source)
        dist.mkdir()
        with zipfile.ZipFile(dist / "Sondle-InnerTube-Portable-x64.zip", "x", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
            for p in sorted(source.rglob("*")):
                if p.is_file():
                    archive.write(p, p.relative_to(source).as_posix())
        from windows_icon import extract
        brand = Path(tmp) / "sondle.ico"
        brand.write_bytes(extract(binary))
        subprocess.run([compiler, f"/DVersion={version}", f"/DPayload={source}", f"/DBrandIcon={brand}",
                        f"/O{dist}", ROOT / "packaging" / "sondle.iss"], check=True)
        if not (dist / "Sondle-InnerTube-Setup-x64.exe").is_file():
            raise FileNotFoundError("Missing installer")
        checksums(dist)
        dist.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--compiler", default="iscc")
    args = parser.parse_args()
    build(args.binary, args.output.resolve(), args.compiler)
