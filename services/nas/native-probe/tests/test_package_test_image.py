"""Host tests for the NAS probe TEST image packager; fake build, no QEMU."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import package_test_image as packager  # noqa: E402


def fake_build(root: Path, feature: str = packager.FEATURE) -> Path:
    build = root / "build"
    (build / "esp/EFI/BOOT").mkdir(parents=True)
    kernel, loader = b"\x7fELF fake kernel", b"MZ fake loader"
    (build / "esp/kernel.elf").write_bytes(kernel)
    (build / "esp/EFI/BOOT/BOOTX64.EFI").write_bytes(loader)
    manifest = {"kernel_feature": feature, "loader_feature": None, "nas_probe": {"passed": True},
                "source_fingerprint_version": 3, "source_sha256": "0" * 64,
                "kernel": {"sha256": hashlib.sha256(kernel).hexdigest()},
                "loader": {"sha256": hashlib.sha256(loader).hexdigest()}}
    (build / "manifest.json").write_text(json.dumps(manifest))
    return build


class PackageTestImageTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.out = self.root / "out" / packager.FOLDER

    def tearDown(self):
        self.temporary.cleanup()

    def test_manifest_hashes_match_every_file(self):
        result = packager.package(fake_build(self.root), self.out, verify_source=False)
        written = json.loads((self.out / "manifest.json").read_text())
        self.assertEqual(written, result)
        self.assertEqual((written["kind"], written["label"], written["kernel_feature"]),
                         (packager.KIND, "TEST", packager.FEATURE))
        on_disk = {path.relative_to(self.out).as_posix() for path in self.out.rglob("*") if path.is_file()}
        self.assertEqual(on_disk - {"manifest.json"}, set(written["files"]))
        for name, record in written["files"].items():
            data = (self.out / name).read_bytes()
            self.assertEqual(record, {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)})
        readme = (self.out / "README.md").read_text()
        for phrase in ("TEST image", "not the desktop", "not a product NAS", "-nic none", "addr=0x5"):
            self.assertIn(phrase, readme)

    def test_wrong_feature_is_refused(self):
        build = fake_build(self.root, "native-system-materiaal")
        with self.assertRaisesRegex(ValueError, "not a native-system-nas-probe build"):
            packager.package(build, self.out, verify_source=False)
        self.assertFalse(self.out.exists())

    def test_missing_nas_probe_evidence_is_refused(self):
        build = fake_build(self.root)
        manifest = json.loads((build / "manifest.json").read_text())
        del manifest["nas_probe"]
        (build / "manifest.json").write_text(json.dumps(manifest))
        with self.assertRaises(ValueError):
            packager.package(build, self.out, verify_source=False)

    def test_missing_or_changed_esp_file_is_refused(self):
        build = fake_build(self.root)
        (build / "esp/kernel.elf").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            packager.package(build, self.out, verify_source=False)
        (build / "esp/kernel.elf").unlink()
        with self.assertRaises(ValueError):
            packager.package(build, self.out, verify_source=False)
        self.assertFalse(self.out.exists())

    def test_existing_non_empty_output_is_refused(self):
        self.out.mkdir(parents=True)
        (self.out / "keep.txt").write_text("user data")
        with self.assertRaises(FileExistsError):
            packager.package(fake_build(self.root), self.out, verify_source=False)
        self.assertEqual([path.name for path in self.out.iterdir()], ["keep.txt"])

    def test_wrong_folder_name_is_refused(self):
        with self.assertRaises(ValueError):
            packager.package(fake_build(self.root), self.root / "nas-probe", verify_source=False)

    def test_empty_existing_output_is_accepted_without_leftovers(self):
        self.out.mkdir(parents=True)
        packager.package(fake_build(self.root), self.out, verify_source=False)
        self.assertEqual([path.name for path in self.out.parent.iterdir()], [packager.FOLDER])


if __name__ == "__main__":
    unittest.main()
