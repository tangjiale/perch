import plistlib
import runpy
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile

packaging = runpy.run_path(str(Path(__file__).resolve().parents[1] / "package-local.py"))


class PackageTests(unittest.TestCase):
    def test_version_scoped_index(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            version = root / "0.2.24"
            version.mkdir()
            (root / "Perch_0.2.24_build2053.apk").touch()
            for name in ["build9.apk", "build10_unsigned.ipa", "build10.apk"]:
                (version / f"Perch_0.2.24_{name}").touch()
            self.assertEqual(packaging["next_build"]("0.2.24", root), 11)
            self.assertEqual(packaging["next_build"]("0.2.25", root), 1)

    def test_payload_and_duplicate(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            app = root / "Runner.app"
            widget = app / "PlugIns/RecordingWidget.appex"
            widget.mkdir(parents=True)
            for folder in (app, widget):
                (folder / "Info.plist").write_bytes(plistlib.dumps({
                    "CFBundleShortVersionString": "1.2.3", "CFBundleVersion": "2",
                }))
            (app / "Runner").write_bytes(b"\xcf\xfa\xed\xfe")
            (app / "._Info.plist").touch()
            archive = packaging["archive_package"](app, root)
            self.assertEqual(archive.name, "Perch_1.2.3_build2_unsigned.ipa")
            with ZipFile(archive) as ipa:
                self.assertTrue(ipa.getinfo("Payload/").is_dir())
                self.assertTrue(ipa.getinfo("Payload/").external_attr >> 16 & 0o100)
                self.assertIn("Payload/Runner.app/Runner", ipa.namelist())
                self.assertFalse(any("/._" in name for name in ipa.namelist()))
            with self.assertRaises(FileExistsError):
                packaging["archive_package"](app, root)
