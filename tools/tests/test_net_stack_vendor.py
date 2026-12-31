import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

BASE = Path(__file__).resolve().parents[2] / "services/net-stack"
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

    def test_archive_digest_cannot_be_redefined_by_the_vendor_ledger(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory())) / "services"
        base = root / "net-stack"
        base.mkdir(parents=True)
        vendor = root / "net-stack-vendor"
        shutil.copytree(BASE.parent / "net-stack-vendor", vendor)
        archive = vendor / "upstream/smoltcp-0.14.0.crate"
        archive.write_bytes(archive.read_bytes() + b"\x00")
        ledger = vendor / "upstream/source-verification.json"
        proof = json.loads(ledger.read_text())
        proof["archive_sha256"] = VERIFY_VENDOR.sha256(archive.read_bytes())
        ledger.write_text(json.dumps(proof))
        with self.assertRaisesRegex(ValueError, "archive checksum mismatch"):
            VERIFY_VENDOR.verify(base)

    def test_non_utf8_source_is_a_clear_validation_error(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory())) / "services"
        base = root / "net-stack"
        base.mkdir(parents=True)
        vendor = root / "net-stack-vendor"
        shutil.copytree(BASE.parent / "net-stack-vendor", vendor)
        source = vendor / "smoltcp-0.14.0/src/socket/tcp.rs"
        source.write_bytes(source.read_bytes() + b"\xff")
        ledger = vendor / "upstream/source-verification.json"
        proof = json.loads(ledger.read_text())
        proof["local_tree_sha256"] = VERIFY_VENDOR.tree_hash(
            VERIFY_VENDOR.local(vendor / "smoltcp-0.14.0")
        )
        ledger.write_text(json.dumps(proof))
        with self.assertRaisesRegex(ValueError, "vendored source is not UTF-8"):
            VERIFY_VENDOR.verify(base)

    def test_changed_source_without_final_newline_is_refused(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory())) / "services"
        base = root / "net-stack"
        base.mkdir(parents=True)
        vendor = root / "net-stack-vendor"
        shutil.copytree(BASE.parent / "net-stack-vendor", vendor)
        source = vendor / "smoltcp-0.14.0/src/socket/tcp.rs"
        contents = source.read_bytes()
        self.assertTrue(contents.endswith(b"\n"))
        source.write_bytes(contents[:-1])
        ledger = vendor / "upstream/source-verification.json"
        proof = json.loads(ledger.read_text())
        proof["local_tree_sha256"] = VERIFY_VENDOR.tree_hash(
            VERIFY_VENDOR.local(vendor / "smoltcp-0.14.0")
        )
        ledger.write_text(json.dumps(proof))
        with self.assertRaisesRegex(ValueError, "changed source lacks final newline"):
            VERIFY_VENDOR.verify(base)


if __name__ == "__main__":
    unittest.main()
