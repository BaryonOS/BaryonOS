"""Issue 1623: the start of an installation medium writes only its two firmware variables and PCR 13.

Host check of the source: the loader cannot run here, and a trial shows only the writes that it looks for.
"""
from __future__ import annotations

from pathlib import Path
import re
import unittest

LOADER = Path(__file__).resolve().parents[1] / "boot/loader/src"


class InstallerStartGateTests(unittest.TestCase):
    def test_it_has_no_way_to_write_the_store_the_floor_or_an_index(self):
        source = (LOADER / "installer.rs").read_text()
        for name in ("raise_floor", "write_index", "product_step", "retire(", "install(", "store.write"):
            self.assertNotIn(name, source)
        self.assertEqual(re.findall(r"(?<!fn )\bwrite\(fw, (\w+)", source), ["REGISTERED_NAME", "PENDING_NAME"])

    def test_a_medium_leaves_the_product_path_before_it_reads_a_slot(self):
        source = (LOADER / "signed.rs").read_text()
        product = source[source.index("\nfn product("):]
        self.assertLess(product.index("return installer::start("), product.index("verified(&store"))
        self.assertLess(product.index("return installer::start("), product.index("super::tpm_probe::classify("))

    def test_every_epoch_counter_of_an_account_makes_a_computer_known(self):
        o2 = (LOADER.parents[2] / "drivers/tpm-crb/src/o2.rs").read_text()
        first, count = (int(re.search(rf"const {name}: u\d+ = (\w+);", o2)[1].replace("_", ""), 0)
                        for name in ("EPOCH_FIRST", "EPOCHS"))
        last = int(re.search(r"NV_GEN\.handle \+ 1\.\.=(\w+)", (LOADER / "tpm_probe.rs").read_text())[1].replace("_", ""), 0)
        self.assertEqual(last, first + count - 1)

    def test_the_installer_and_the_loader_agree_on_the_place_of_the_token(self):
        root = LOADER.parents[2]
        layout, rules = ((root / path).read_text() for path in ("crates/install-plan/src/layout.rs",
                                                                "crates/update-core/src/registration.rs"))
        self.assertEqual(re.search(r'const TOKEN_MAGIC: \[u8; 16\] = (.*);', layout)[1],
                         re.search(r'const REQUEST_MAGIC: \[u8; 16\] = (.*);', rules)[1])
        self.assertIn("store.read(INBOX_MANIFEST, 1, scratch)", (LOADER / "first_start.rs").read_text())

    def test_only_a_test_build_reads_an_enrolment_file(self):
        features = (LOADER.parent / "Cargo.toml").read_text()
        users = re.findall(r'^([\w-]+) = \[.*"enroll-file-test".*\]', features, re.M)
        self.assertEqual(users, ["product-tpm-fault-test", "product-cut-test"])
        source = (LOADER / "signed.rs").read_text()
        for use in ("fn enrollment(", "None => enrollment("):
            before = source[:source.index(use)].rstrip().splitlines()[-1].strip()
            self.assertEqual(before, '#[cfg(feature = "enroll-file-test")]')

    def test_the_token_is_never_printed(self):
        source = "".join((LOADER / name).read_text() for name in ("installer.rs", "first_start.rs"))
        for call in re.findall(r"serial::\w+\((.*)\)", source):
            self.assertRegex(call, r'^(b".*"|reason as u64)$')


if __name__ == "__main__":
    unittest.main()
