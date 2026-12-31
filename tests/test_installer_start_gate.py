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
        self.assertEqual(users, ["product-tpm-fault-test", "secure-boot-rule-test", "product-cut-test"])
        source = (LOADER / "signed.rs").read_text()
        for use in ("fn enrollment(", "None => enrollment("):
            before = source[:source.index(use)].rstrip().splitlines()[-1].strip()
            self.assertEqual(before, '#[cfg(feature = "enroll-file-test")]')

    def test_secure_boot_is_asked_before_anything_else(self):
        source = (LOADER / "signed.rs").read_text()
        body = source[source.index("pub fn load("):source.index("let scratch = fw.pages")]
        rule = '#[cfg(any(not(feature = "signed-boot-test"), feature = "secure-boot-rule-test"))]\n    if super::capture_secure_boot(fw) !='
        self.assertIn(rule, body)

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
        handlers = ("installer.rs", "first_start.rs")
        source = "".join((LOADER / name).read_text() for name in handlers)
        # The stop at a failed TPM command gets only the name of the step and its answer.
        for signature, prefix, result in (
            ("tpm_step(", ['serial::write(b"BOOT:INSTALLER_TPM:");'], []),
            ("tpm_stop(place: &[u8], ", ['serial::write(b"BOOT:REGISTRATION:TPM:");',
                                        "serial::write(place);", 'serial::write(b":");'], ["Stop::Tpm"]),
        ):
            start = "\nfn " + signature + "(step, number): tpm_probe::Fail)"
            failed = re.search(re.escape(start) + r"(?: -> Stop)? \{\n(.*?)\n\}\n", source, re.S)
            self.assertIsNotNone(failed)
            self.assertEqual([line.strip() for line in failed[1].splitlines()], prefix + [
                "serial::write(step);", 'serial::write(b":");', "serial::hex(number);",
                r'serial::write(b"\n");',
            ] + result)
            source = source.replace(failed[0], "", 1)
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

        # Other loader modules have their own diagnostics. Keep their dynamic
        # arguments out of the token handlers and review new ones at the source.
        main = ("fail(code)", "hex(address)", "hex(length)", "hex(status.as_usize() as u64)",
                "hex(u64::from(kind))", "hex(u64::from(descriptor.memory_type))",
                "hex(descriptor.attributes)", "hex(descriptor.number_of_pages)", "hex(descriptor.physical_start)")
        diagnostics = {
            "main_default.rs": main,
            "main_legacy.rs": main,
            "disk.rs": ("write(reason)",),
            "signed.rs": ("decimal(anchor.map_or(0, |anchor| anchor.policy_version()))", "decimal(floor)",
                          "decimal(manifest.version)", "decimal(policy.version())", "decimal(report.cases)",
                          "decimal(report.passed_mask)", "decimal(slot.into())", "decimal(version)",
                          "write(code)", "write(core::hint::black_box(&KIND))", "write(policy_reject_name(reject))", "write(reason)",
                          "write(reject_name(reject))", "write(slot_name(slot as u8))", "write(slot_name(slot))",
                          "write(text.as_bytes())"),
            "tpm_hauth.rs": ("bytes_hex(&digest[..usize::from(len)])", "bytes_hex(digest)", "hex(detail)",
                             "hex(u64::from(alg))", "hex(u64::from(counted))", "hex(u64::from(failures))",
                             "hex(u64::from(permanent))", "write(code)", "write(line)"),
            "tpm_probe.rs": ("hex(detail)", "hex(u64::from(active))", "hex(u64::from(values[0].value))",
                             "write(code)", "write(random_marker(fw))",
                             r'write(if digest == [0; 32] { b"LOADER-TPM:PCR13:ZERO\n" } else { '
                             r'b"LOADER-TPM:PCR13:NONZERO\n" })'),
            # Fixed words, the step of a failed TPM command and its answer; never the name in the image.
            "trial_installation.rs": ("halt()", "write(step)", "write(&code)", "write(word)",
                                      r'write(match reason { Keep::NoTrial => b"NO_TRIAL\n", '
                                      r'Keep::OtherComputer => b"OTHER_COMPUTER\n", '
                                      r'Keep::OtherRecords => b"OTHER_RECORDS\n", '
                                      r'Keep::Floor => b"FLOOR\n", '
                                      r'Keep::OwnerPassword => b"OWNER_PASSWORD\n", '
                                      r'Keep::Hidden => b"OWNER_OFF\n", '
                                      r'})'),
        }
        fixed = re.compile(r'(?:init\(\)|exit\(0x1[12]\)|(?:write|fail)\(b"[^"\\]*(?:\\.[^"\\]*)*"\))')
        for path in LOADER.rglob("*.rs"):
            module = path.relative_to(LOADER).as_posix()
            if module in handlers:
                continue
            text = " ".join(path.read_text().split())
            for ref in re.finditer(r"\bserial\s*::\s*", text):
                if not fixed.match(text, ref.end()):
                    self.assertTrue(text.startswith(diagnostics.get(module, ()), ref.end()),
                                    f"unreviewed serial reference in {module} at offset {ref.start()}")


if __name__ == "__main__":
    unittest.main()
