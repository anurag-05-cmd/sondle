import tempfile
from pathlib import Path
import unittest
import zipfile
from unittest.mock import patch
import bundle


class Packaging(unittest.TestCase):
    def test_staging_is_allowlisted_and_fails_closed(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(bundle, "check_gui_subsystem"):
            root = Path(folder)
            for name in (*bundle.PINS, *bundle.NOTICES, "test.exe", "secret"):
                (root/name).write_bytes(name.encode()*100)
            (root / "yt-dlp_win.zip").write_bytes(b"tampered")
            with self.assertRaises(ValueError):
                bundle.stage(root/"test.exe", root, root/"bad")
            target = root/"candidate"
            resolver = root / "yt-dlp_win.zip"
            with zipfile.ZipFile(resolver, "w") as archive:
                archive.write(root / "yt-dlp.exe", "yt-dlp.exe")
                archive.writestr("_internal/test.dll", b"runtime")
            with patch.object(bundle, "PINS", {k:bundle.digest(root/k) for k in bundle.PINS}), \
                    patch.object(bundle, "RESOLVER_SHA", bundle.digest(resolver)):
                bundle.stage(root/"test.exe", root, target)
            self.assertEqual((target / "_internal/test.dll").read_bytes(), b"runtime")
            self.assertFalse((target/"secret").exists())
            rows = (target/"SHA256SUMS").read_text().splitlines()
            self.assertEqual(len(rows), 8)
            for row in rows:
                digest, name = row.split("  ")
                self.assertEqual(bundle.digest(target/name), digest)
