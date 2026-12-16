import struct
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch
from windows_icon import verify_brand
import bundle


class Packaging(unittest.TestCase):
    def test_orange_gradient_and_mark_are_both_required(self):
        header = struct.pack("<IiiHH", 40, 16, 32, 1, 32) + bytes(24)
        orange = bytes.fromhex("1658ffff") * 100 + bytes.fromhex("2c87ffff") * 100
        ink = bytes.fromhex("0f1117ff") * 56
        verify_brand(header + orange + ink, 16)
        for pixels in (
            bytes.fromhex("ffc6d4ff") * 200 + bytes.fromhex("351721ff") * 56,
            orange + bytes(224),
            orange[:400] * 2 + ink,
            bytes(1024) + orange + ink,
        ):
            with self.assertRaises(ValueError):
                verify_brand(header + pixels, 16)

    def test_staging_is_allowlisted_and_fails_closed(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(bundle, "check_gui_subsystem"):
            root = Path(folder)
            (root/"test.exe").write_bytes(b"test")
            (root/"secret").write_text("never copy")
            (root/"another.exe").write_bytes(b"unwanted")
            target = root / "candidate"
            bundle.stage(root/"test.exe",target)
            self.assertEqual({p.name for p in target.iterdir()},
                             {"sondle.exe","LICENSE","GPL-3.0.txt","SHA256SUMS"})
            with self.assertRaises(FileExistsError):
                bundle.stage(root/"test.exe",target)
            rows = (target/"SHA256SUMS").read_text().splitlines()
            self.assertEqual(len(rows),3)
            for row in rows:
                digest, name = row.split("  ")
                self.assertEqual(bundle.digest(target/name),digest)
