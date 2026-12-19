import importlib.util
import shutil
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("net_stack_verify_vendor", BASE / "verify_vendor.py")
VERIFY_VENDOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(VERIFY_VENDOR)


class VendorTests(unittest.TestCase):
    def test_current_fork_matches_the_pinned_archive_and_patch(self):
        self.assertTrue(VERIFY_VENDOR.verify()["verified"])

    def test_unrecorded_source_change_is_refused(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory())) / "services"
        base = root / "net-stack"
        base.mkdir(parents=True)
        shutil.copytree(BASE.parent / "net-stack-vendor", root / "net-stack-vendor")
        source = root / "net-stack-vendor/smoltcp-0.14.0/src/socket/tcp.rs"
        source.write_bytes(source.read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "vendored source tree changed"):
            VERIFY_VENDOR.verify(base)


if __name__ == "__main__":
    unittest.main()
