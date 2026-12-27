"""Issue 1623: the start of an installation medium writes only its two firmware variables and PCR 13,
and defines and removes four trial indices of the TPM.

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
        self.assertIn('TOKEN_MAGIC: [u8; 16] = *b"BARYON-INSTALL-1";', layout)
        eraser = (root / "kernel/src/m2/install_token.rs").read_text()
        self.assertIn("found.starts_with(&TOKEN_MAGIC)", eraser)
        self.assertIn("store.read(INBOX_MANIFEST, 1, scratch)", (LOADER / "first_start.rs").read_text())

    def test_only_a_test_build_reads_an_enrolment_file(self):
        features = (LOADER.parent / "Cargo.toml").read_text()
        users = re.findall(r'^([\w-]+) = \[.*"enroll-file-test".*\]', features, re.M)
        self.assertEqual(users, ["product-tpm-fault-test", "product-cut-test"])
        source = (LOADER / "signed.rs").read_text()
        for use in ("fn enrollment(", "None => enrollment("):
            before = source[:source.index(use)].rstrip().splitlines()[-1].strip()
            self.assertEqual(before, '#[cfg(feature = "enroll-file-test")]')

    def test_the_installer_value_comes_before_the_first_write(self):
        start = (LOADER / "installer.rs").read_text().split("\nfn prepare(")[0]
        self.assertLess(start.index("tpm.enter(EVENT_INSTALL, P_INSTALL)"), start.index("prepare(fw, "))

    def test_the_copy_uses_the_sectors_of_the_store(self):
        def constants(path, kind):
            source = (LOADER.parents[2] / path).read_text()
            found = {}
            for name, value in re.findall(rf"(?<!cfg\(test\)\]\n)const (\w+): {kind} = ([^;]+);", source.replace("pub ", "")):
                if re.fullmatch(r"[\w+*/() -]+", value):
                    try:
                        found[name] = eval(value.replace("/", "//"), {}, dict(found))
                    except (NameError, SyntaxError):
                        pass
            return found
        copy = constants("crates/install-plan/src/layout.rs", "u64")
        store = constants("crates/update-core/src/lib.rs", "u32")
        self.assertEqual((copy["STORE_SECTORS"], copy["SLOT_A"], copy["INBOX"], copy["SLOT"]),
                         (store["STORE_SECTORS"], store["SLOT_A_MANIFEST"], store["INBOX_MANIFEST"],
                          store["SLOT_B_MANIFEST"] - store["SLOT_A_MANIFEST"]))
        eraser = (LOADER.parents[2] / "kernel/src/m2/install_token.rs").read_text()
        self.assertIn("store.checked_add(INBOX)", eraser)

    def test_the_token_is_never_printed(self):
        source = "".join((LOADER / name).read_text() for name in ("installer.rs", "first_start.rs"))
        # The stop at a failed TPM command gets only the name of the step and its answer.
        for name in ("tpm_step\\(", "tpm_stop\\(place: &\\[u8\\], "):
            failed = re.search(rf"\nfn {name}\(step, number\): tpm_probe::Fail\) .*?\n\}}\n", source, re.S)[0]
            self.assertNotIn("token", failed)
            source = source.replace(failed, "")
        for call in re.findall(r"tpm_stop\(([^,]*), ", source):
            self.assertRegex(call, r'^b"[A-Z]+"$')
        # The preview prints only a fixed device class, before issuing a token.
        preview = re.search(r"\nfn preview\(fw: &Firmware, storage: OtherStorage\).*?\n\}\n", source, re.S)[0]
        self.assertNotIn("token", preview.lower())
        self.assertEqual(preview.count("let label"), 1)
        self.assertIn("let label = storage.label();", preview)
        self.assertIn('if let Some(name) = label {\n        serial::write(b"BOOT:STORAGE:");\n        serial::write(name);', preview)
        disk = (LOADER / "disk.rs").read_text()
        label = re.search(r"pub fn label\(&self\) -> Option<&'static \[u8\]> \{(.*?)\n    \}", disk, re.S)[1]
        self.assertRegex(
            label,
            r'^\s*match \(self.nvme, self.sata\) \{'
            r'\s*\(true, true\) => Some\(b"NVMe and SATA"\),'
            r'\s*\(true, false\) => Some\(b"NVMe"\),'
            r'\s*\(false, true\) => Some\(b"SATA"\),'
            r'\s*\(false, false\) => None,\s*\}\s*$',
        )
        source = source.replace(preview, preview.replace("serial::write(name);", "", 1))
        # Inspect each reference, including adjacent calls and split arguments.
        allowed = re.compile(
            r'\s*(?:halt\(\)|write\(\s*b"(?:[A-Z_:]|\\n)*"\s*\)'
            r'|decimal\(\s*(?:reason as u64|Medium::PAGES \* PAGE_SIZE)\s*\))'
        )
        for ref in re.finditer(r"\bserial\s*::", source):
            self.assertIsNotNone(allowed.match(source, ref.end()), f"serial call at offset {ref.start()}")


if __name__ == "__main__":
    unittest.main()
