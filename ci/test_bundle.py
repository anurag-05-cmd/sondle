import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch
import bundle


class Packaging(unittest.TestCase):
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
