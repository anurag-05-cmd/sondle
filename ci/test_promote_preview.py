import copy
import tempfile
import unittest
import zipfile

import promote_preview as preview


class Promotion(unittest.TestCase):
    def setUp(self):
        self.plan = preview.read_plan()
        self.run = dict(id=self.plan["run"], head_sha=self.plan["commit"], head_branch="sondle-upgrades",
                        path=".github/workflows/candidate.yml", head_repository={"full_name": preview.REPO},
                        status="completed", conclusion="success", event="push")
        self.art = dict(id=self.plan["artifact"], name="Sondle-candidate",
                        workflow_run={"id": self.plan["run"]}, expired=False,
                        digest="sha256:" + self.plan["archive_sha256"])

    def test_notes(self):
        from release_notes import validate
        good = "### Changelog\nUsers can import their own playlists.\n### Technical details\nThe importer verifies catalogue artist and title."
        validate(good)
        for invalid in ("", good.split("### Technical")[0], good.replace("Users", "TODO"), good + good):
            with self.assertRaises(ValueError):
                validate(invalid)

    def test_provenance(self):
        preview.validate_origin(self.plan, self.run, self.art)
        for change in (dict(head_sha="0" * 40), dict(conclusion="failure"), dict(event="pull_request"),
                       dict(head_repository={"full_name": "example/fork"}), dict(path="other.yml")):
            with self.assertRaises(ValueError):
                preview.validate_origin(self.plan, self.run | change, self.art)
        for change in (dict(expired=True), dict(workflow_run={"id": 0}), dict(digest="bad")):
            with self.assertRaises(ValueError):
                preview.validate_origin(self.plan, self.run, self.art | change)

    def test_stable_provenance_and_updater_filename(self):
        plan = self.plan | {"tag": "v0.1.0"}
        run = self.run | {"head_branch": "release/0.1.0"}
        artifact = self.art | {"name": "Sondle-Windows"}
        preview.validate_origin(plan, run, artifact)
        self.assertEqual(preview.assets(plan)[-2:], ("veloce.exe", "sondle-update.json"))
        with self.assertRaises(ValueError):
            preview.validate_origin(plan, self.run, artifact)
        with self.assertRaises(ValueError):
            preview.validate_origin(plan, run, self.art)
        with self.assertRaises(ValueError):
            preview.validate_update(plan)

    def test_assets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = preview.Path(tmp)
            archive = root / "archive.zip"
            plan = copy.deepcopy(self.plan)
            with zipfile.ZipFile(archive, "w") as z:
                for name in preview.FILES:
                    (root / name).write_bytes(name.encode())
                    plan["files"][name] = preview.sha(root / name)
                    z.write(root / name, "dist/" + name)
                z.writestr("dist/SHA256SUMS", "".join(f"{plan['files'][n]}  {n}\n" for n in preview.FILES))
                z.writestr("../unwanted", "ignored")
            out = root / "assets"
            out.mkdir()
            with self.assertRaises(ValueError):
                preview.stage(plan, archive, out)
            plan["archive_sha256"] = preview.sha(archive)
            preview.stage(plan, archive, out)
            self.assertEqual({p.name for p in out.iterdir()}, {*preview.FILES, "SHA256SUMS"})
            plan["files"][preview.FILES[0]] = "0" * 64
            (root / "other").mkdir()
            with self.assertRaises(ValueError):
                preview.stage(plan, archive, root / "other")

    def test_update_rejects_tampering(self):
        plan = copy.deepcopy(self.plan)
        plan.setdefault("update", dict(version=plan["tag"][8:], size=2,
                                       sha256="0"*64, signature="0"*128))
        for key, value in (("version", "2.0.0"), ("size", 0), ("sha256","0"*64),
                           ("signature","0"*128)):
            with self.assertRaises(ValueError):
                preview.validate_update(plan | {"update": plan["update"] | {key:value}})

    def test_signed_asset_list(self):
        self.assertEqual(len(preview.assets({})), 3)
        self.assertEqual(preview.assets({"update": {}})[-2:], ("sondle.exe","sondle-update.json"))
