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

    def test_the_token_is_never_printed(self):
        source = (LOADER / "installer.rs").read_text()
        for call in re.findall(r"serial::\w+\((.*)\)", source):
            self.assertRegex(call, r'^(b".*"|reason as u64)$')


if __name__ == "__main__":
    unittest.main()
