import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch
import bundle


class Packaging(unittest.TestCase):
    def test_staging_is_allowlisted_and_fails_closed(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(bundle, "check_gui_subsystem"):
            root = Path(folder)
            for name in (*bundle.PINS, *bundle.NOTICES, "test.exe", "secret"):
                (root/name).write_bytes(name.encode()*100)
            with self.assertRaises(ValueError):
                bundle.stage(root/"test.exe", root, root/"bad")
            target = root/"candidate"
            with patch.object(bundle, "PINS", {k:bundle.digest(root/k) for k in bundle.PINS}):
                bundle.stage(root/"test.exe", root, target)
            self.assertFalse((target/"secret").exists())
            rows = (target/"SHA256SUMS").read_text().splitlines()
            self.assertEqual(len(rows), 7)
            for row in rows:
                digest, name = row.split("  ")
                self.assertEqual(bundle.digest(target/name), digest)
