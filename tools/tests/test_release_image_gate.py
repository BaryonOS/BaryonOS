#!/usr/bin/env python3
"""Host tests for tools/release_image_gate.py on synthetic ESP trees and package ZIPs; no build or QEMU."""
from __future__ import annotations

import hashlib
import io
import json
import sys
import random
import tempfile
import unittest.mock
import warnings
import zipfile
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import release_image_gate  # noqa: E402
from release_image_gate import check_esp, check_package, main  # noqa: E402

CLEAN_NOTICES = "Fonts: OFL-1.1. Open Sans: Apache-2.0. edk2: BSD-2-Clause-Patent. OpenSSL licence.\n"


class Gate(unittest.TestCase):
    def tree(self, files: dict[str, bytes]) -> Path:
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name, data in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_bytes(data)
        return root

    def package(self, members: dict[str, bytes]) -> Path:
        path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "package.zip"
        with zipfile.ZipFile(path, "w") as archive:
            for name, data in members.items():
                archive.writestr(name, data)
        return path

    def test_account_scan_binds_all_images_to_one_successful_install(self):
        loader = "EFI/BOOT/BOOTX64.EFI"
        files = {loader: b"MZloader", "s2.elf": b"installer", "i2.elf": b"product", "a2.elf": b"product"}
        esp = self.tree(files)
        evidence = self.tree({})
        inventory, report = evidence / "inventory.json", evidence / "account.json"

        def digest(name):
            return hashlib.sha256(files[name]).hexdigest()

        receipt = {"schema_version": 1, "passed": True, "medium": "usb", "source_sha256": "a" * 64,
                   "kernel_feature": "native-window-session-net", "release_feature": "native-window-session-product",
                   "release_sha256": digest("i2.elf"), "install": {"medium_sha256": "b" * 64}}
        images = {}
        manifest = {"schema_version": 1, "medium_sha256": "b" * 64, "images": images}
        for role, name in (("installer", "s2.elf"), ("release", "i2.elf"), ("recovery", "a2.elf")):
            properties = {"profile": "signed-installer" if role == "installer" else "signed-release",
                          "kernel-feature": receipt["kernel_feature" if role == "installer" else "release_feature"],
                          "loader-feature": "signed-desktop-test", "source-sha256": receipt["source_sha256"]}
            images[role] = {
                "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
                "metadata": {"properties": [{"name": "baryonos:" + k, "value": v} for k, v in properties.items()]},
                "components": [{"bom-ref": "esp:" + path, "type": "file", "name": path,
                                "hashes": [{"alg": "SHA-256", "content": digest(actual)}]}
                               for path, actual in ((loader, loader), ("kernel.elf", name))],
            }

        def check(rule):
            inventory.write_text(json.dumps(manifest))
            report.write_text(json.dumps(receipt))
            with redirect_stdout(io.StringIO()) as output:
                status = main(["--esp", str(esp), "--account-evidence", str(inventory), str(report),
                               "--enforce", "--json"])
            self.assertEqual(status, 0 if rule is None else 1)
            findings = json.loads(output.getvalue())
            if rule is None:
                self.assertEqual(findings, [])
            else:
                self.assertIn(rule, [f["rule"] for f in findings])

        check(None)
        extra = esp / "EFI/BOOT/extra.efi"
        extra.write_bytes(files[loader])
        check("scan")
        extra.unlink()
        for name, original in files.items():
            with self.subTest(file=name):
                (esp / name).write_bytes(original + b"changed")
                check("scan")
                (esp / name).write_bytes(original)
        for key, wrong in (("passed", False), ("medium", "other"),
                           ("source_sha256", "c" * 64), ("release_sha256", "d" * 64)):
            with self.subTest(field=key), unittest.mock.patch.dict(receipt, {key: wrong}):
                check("scan")
        with unittest.mock.patch.dict(manifest, medium_sha256="e" * 64):
            check("scan")
        for role, image in images.items():
            for prop in image["metadata"]["properties"]:
                with self.subTest(role=role, field=prop["name"]), unittest.mock.patch.dict(prop, value="wrong"):
                    check("scan")
        # Changing the declared profile on both sides must not turn a different build into this one.
        for role, key in (("installer", "kernel_feature"), ("release", "release_feature")):
            props = [prop for image in images.values() for prop in image["metadata"]["properties"]
                     if prop["name"] == "baryonos:kernel-feature" and prop["value"] == receipt[key]]
            with self.subTest(role=role), unittest.mock.patch.dict(receipt, {key: "other"}):
                for prop in props:
                    prop["value"] = "other"
                check("scan")
            for prop in props:
                prop["value"] = receipt[key]
        for component in images["recovery"]["components"]:
            for count in (0, 2):
                with self.subTest(component=component["name"], count=count), unittest.mock.patch.dict(
                    component, hashes=component["hashes"] * count
                ):
                    check("scan")
        # Even a matched file and inventory must use the installed account kernel for recovery.
        original = files["a2.elf"]
        files["a2.elf"] = b"other release"
        (esp / "a2.elf").write_bytes(files["a2.elf"])
        with unittest.mock.patch.dict(images["recovery"]["components"][1]["hashes"][0], content=digest("a2.elf")):
            check("scan")
        files["a2.elf"] = original
        (esp / "a2.elf").write_bytes(original)
        files["s2.elf"] += b".debug_info"
        (esp / "s2.elf").write_bytes(files["s2.elf"])
        images["installer"]["components"][1]["hashes"][0]["content"] = digest("s2.elf")
        check("R-1")

    def test_clean_image_and_package_have_no_findings(self):
        esp = self.tree({"kernel.elf": b"\x7fELF" + b"\0" * 64, "EFI/BOOT/BOOTX64.EFI": b"MZ" + b"\0" * 64})
        package = self.package({"disk/kernel.elf": b"\x7fELF", "OVMF_CODE.fd": b"fw",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(check_esp(esp) + check_package(package), [])
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--esp", str(esp), "--package", str(package), "--enforce"]), 0)

    def test_a_trial_installation_is_never_a_release(self):
        # The gate looks for the texts that the loader and the kernel print.
        for mark, source in ((b"BOOT:TRIAL_INSTALLATION:NOT_A_RELEASE", "boot/loader/src/trial_installation.rs"),
                             (b"BOOT:TRIAL_COMPUTER:NOT_A_RELEASE", "kernel/src/m2/session.rs")):
            self.assertIn(mark, (Path(__file__).parents[2] / source).read_bytes())
            found = check_esp(self.tree({"BOOTX64.EFI": b"MZ" + b"\0" * 100 + mark + b"\n"}))
            self.assertEqual([f["rule"] for f in found], ["R-5"])

    def test_a_release_holds_no_loader_with_test_anchors(self):
        mark, rule = b"TEST:LOADER_ANCHORS", b"RULE:SECURE_BOOT_ON"
        # The gate looks for the texts of the loader. `run_product_boot.py` gives it the built files.
        source = (Path(__file__).parents[2] / "boot/loader/src/signed.rs").read_bytes()
        self.assertIn(mark, source)
        self.assertIn(rule, source)
        for data, good in ((rule, True), (b"", False), (rule + mark, False)):
            esp = self.tree({"EFI/BOOT/BOOTX64.EFI": b"MZ" + b"\0" * 100 + data + b"\n"})
            self.assertEqual([f["rule"] for f in check_esp(esp, release=True)], [] if good else ["R-6"])
        good = b"MZ" + rule + b"\n"
        for files in ({"a.txt": b"text"}, {"tool.efi": good},
                      {"EFI/BOOT/BOOTX64.EFI": good, "EFI/BOOT/grub.bin": b"MZ"}):
            self.assertEqual([f["rule"] for f in check_esp(self.tree(files), release=True)], ["R-6"])
        esp = self.tree({"BOOTX64.EFI": b"MZ" + b"\0" * 100 + mark + b"\n"})
        self.assertEqual(check_esp(esp), [])
        self.assertEqual([f["rule"] for f in check_esp(esp, release=True)], ["R-6"])
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--esp", str(esp), "--enforce", "--release"]), 1)

    def test_each_rule_reports_without_echoing_the_matched_path(self):
        # A synthetic build-host path, assembled so no literal home path sits in the source.
        private = "/".join(("", "home", "someone", "project", "src", "main.rs")).encode()
        esp = self.tree({"kernel.elf": b"\x7fELF.debug_info.debug_line" + private,
                         "OVMF.fd": b"EDK II OvmfPkg"})
        found = check_esp(esp)
        self.assertEqual(sorted(f["rule"] for f in found), ["R-1", "R-2", "R-4"])
        self.assertIn("2 debug section name(s)", next(f["detail"] for f in found if f["rule"] == "R-1"))
        self.assertNotIn("someone", repr(found))
        package = self.package({"bios-256k.bin": b"x", "qemu-system-x86_64.exe": b"MZ",
                                "model.gguf": b"w", "OVMF_CODE.fd": b"fw", "VGA.rom": b"SeaBIOS"})
        details = {(f["rule"], f["where"], f["detail"]) for f in check_package(package)}
        self.assertIn(("R-4", "bios-256k.bin", "SeaBIOS in the package"), details)
        self.assertIn(("R-4", "VGA.rom", "SeaBIOS in the package"), details)
        self.assertIn(("R-4", "qemu-system-x86_64.exe", "QEMU in the package"), details)
        self.assertIn(("R-3", "package", "no THIRD-PARTY-NOTICES file"), details)
        notices = {d for r, _, d in details if r == "R-3"}
        for marker in ("OFL-1.1", "Apache-2.0", "BSD-2-Clause-Patent", "OpenSSL", "model licence"):
            self.assertTrue(any(marker in d for d in notices), marker)
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--package", str(package)]), 0)  # report-only
            self.assertEqual(main(["--package", str(package), "--enforce"]), 1)

    def test_worktree_directory_record_retains_its_separator(self):
        for leaf in ("src", "tools", "kernel"):
            directory = "/".join(("worktrees", "fixture-user", leaf, ""))
            with self.subTest(leaf=leaf):
                package = self.package({directory: b"", "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
                findings = check_package(package)
                self.assertEqual([item["rule"] for item in findings], ["R-2"])
                self.assertEqual(findings[0]["where"], "[redacted build path]")

    def test_host_paths_in_names_fail_even_with_clean_contents(self):
        for prefix, user in (("home", "fixture-user"), ("assets/Users", "fixture-user"), ("home", "équipe"),
                             ("profiles/uSeRs", "fixture-user"), ("worktrees", "équipe")):
            name = "/".join((prefix, user, "tools/file"))
            with self.subTest(name=name):
                esp = self.tree({name: b"clean"})
                package = self.package({name: b"clean", "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
                for findings in (check_esp(esp), check_package(package)):
                    self.assertEqual([item["rule"] for item in findings], ["R-2"])
                    self.assertNotIn(name, str(findings))

    def test_host_names_are_private_in_all_reports_including_directory_entries(self):
        windows = "\\".join(("C:", "users", "fixture-user", "app.efi"))
        directory = "/".join(("home", "fixture-user", "cache", ""))
        package = self.package({windows: b".debug_info", directory: b"",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        rules = [item["rule"] for item in check_package(package)]
        self.assertCountEqual(rules, ["scan", "R-1", "R-2", "R-2"])
        for options, status in (([], 0), (["--json", "--enforce"], 1)):
            with redirect_stdout(io.StringIO()) as output:
                self.assertEqual(main(["--package", str(package), *options]), status)
            self.assertNotIn("fixture-user", output.getvalue())

    def test_unsafe_member_names_are_findings(self):
        package = self.package({"../escape.txt": b"x", "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(check_package(package), [{"rule": "scan", "where": "../escape.txt",
                                                    "detail": "unsafe package member name"}])

    def test_windows_style_member_names_are_unsafe(self):
        package = self.package({"..\\escape.txt": b"x", "C:/x.txt": b"x", "ok/file.txt": b"x",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(sorted(f["where"] for f in check_package(package)), ["..\\escape.txt", "C:/x.txt"])

    def test_seabios_bytes_under_a_text_name_are_found_when_binary(self):
        package = self.package({"bios.txt": b"\0\0SeaBIOS\0", "README.md": b"Runs on SeaBIOS or OVMF.",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(check_package(package), [{"rule": "R-4", "where": "bios.txt",
                                                    "detail": "SeaBIOS bytes in the package"}])

    def test_markdown_keeps_one_row_per_finding(self):
        rows = release_image_gate.markdown([{"rule": "scan", "where": "a|b\nc`d", "detail": "x"}]).splitlines()
        self.assertEqual(rows[2], "| scan | `a\\|b c'd` | x |")

    def test_documentation_naming_firmware_is_not_firmware(self):
        notices = CLEAN_NOTICES + "\nSeaBIOS is not shipped.\n"
        self.assertEqual(check_package(self.package({"THIRD-PARTY-NOTICES": notices.encode()})), [])
        self.assertEqual(check_esp(self.tree({"README.txt": b"Built without EDK II OvmfPkg."})), [])
        self.assertEqual([f["detail"] for f in check_esp(self.tree({"fw.bin": b"\0EDK II\0OvmfPkg\0"}))],
                         ["OVMF firmware inside the OS image"])

    def test_duplicate_member_names_are_rejected(self):
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")  # zipfile warns on the duplicate it is asked to write
            package = self.package({})
            with zipfile.ZipFile(package, "a") as archive:
                archive.writestr("app.efi", b"MZ")
                archive.writestr("app.efi", b"MZ.debug_info")  # only the shadowed second entry has the finding
        found = check_package(package)
        self.assertIn({"rule": "scan", "where": "app.efi", "detail": "duplicate package member name"}, found)
        self.assertIn(("R-1", "app.efi"), {(f["rule"], f["where"]) for f in found})  # both entries are still scanned
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--package", str(package)]), 0)  # report-only: a report, not a traceback
            self.assertEqual(main(["--package", str(package), "--enforce"]), 1)

    def test_unreadable_package_is_a_finding(self):
        package = Path(self.enterContext(tempfile.TemporaryDirectory())) / "package.zip"
        package.write_bytes(b"not a zip")
        self.assertEqual(check_package(package), [{"rule": "scan", "where": "package",
                                                   "detail": "could not be read (BadZipFile)"}])

    def test_malformed_utf8_member_name_is_a_finding(self):
        package = self.package({"\u00e9.txt": b"x"})  # zipfile sets the UTF-8 flag for this name
        package.write_bytes(package.read_bytes().replace("\u00e9".encode(), b"\xff\xa9"))
        self.assertEqual(check_package(package), [{"rule": "scan", "where": "package",
                                                   "detail": "could not be read (UnicodeDecodeError)"}])

    def test_renamed_qemu_binary_is_found_by_content(self):
        package = self.package({"tools/emu.exe": b"MZ\0\0QEMU emulator version 10.2.1\0",
                                "README.txt": b"Install QEMU emulator version 10.2.1 or later.",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual([(f["rule"], f["where"], f["detail"]) for f in check_package(package)],
                         [("R-4", "tools/emu.exe", "QEMU bytes in the package")])

    def test_text_naming_firmware_needs_no_firmware_notices(self):
        fonts_only = b"Fonts: OFL-1.1. Open Sans: Apache-2.0.\n"  # no OVMF notices, so a wrong OVMF requirement shows
        package = self.package({"README.md": b"Built without EDK II OvmfPkg.", "README.rst": b"SeaBIOS is not shipped.",
                                "THIRD-PARTY-NOTICES.txt": fonts_only})
        self.assertEqual(check_package(package), [])

    def test_windows_host_path_across_a_chunk_boundary_is_counted_once(self):
        drive = b"C:" + b"\\" + b"Users" + b"\\" + b"\\" + b"x"  # escaped form, second backslash past the cut
        for pad in range(12):
            package = self.package({"a.txt": b"p" * pad + drive, "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
            with unittest.mock.patch.object(release_image_gate, "CHUNK_BYTES", 8):
                self.assertEqual([f["detail"] for f in check_package(package)],
                                 ["1 match(es) of build-host pattern 'C:\\\\Users\\\\'"], pad)

    def test_renamed_ovmf_bytes_still_need_ovmf_notices(self):
        notices = "Fonts: OFL-1.1. Open Sans: Apache-2.0.\n"
        package = self.package({"firmware/code.bin": b"EDK II\0...\0OvmfPkg", "THIRD-PARTY-NOTICES.txt": notices.encode()})
        found = {f["detail"] for f in check_package(package)}
        self.assertEqual(found, {"OVMF beside the image: no BSD-2-Clause-Patent text", "OVMF OpenSSL: no OpenSSL text"})

    def test_host_paths_in_text_files_are_reported(self):
        private = "/".join(("", "home", "someone", "x")).encode()
        windows = "\\".join(("C:", "Users", "x")).encode()  # assembled at run time, like `private`
        package = self.package({"README.md": b"see " + private, "launch.ps1": windows,
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual({(f["rule"], f["where"]) for f in check_package(package)},
                         {("R-2", "README.md"), ("R-2", "launch.ps1")})

    def test_model_notice_accepts_both_spellings(self):
        for spelling in ("model licence", "Model License"):
            with self.subTest(spelling=spelling):
                package = self.package({"models/m.onnx": b"w",
                                        "THIRD-PARTY-NOTICES.txt": (CLEAN_NOTICES + spelling + "\n").encode()})
                self.assertEqual(check_package(package), [])

    def test_missing_esp_fails_closed(self):
        missing = Path(self.enterContext(tempfile.TemporaryDirectory())) / "no-such-esp"
        with self.assertRaisesRegex(ValueError, "not a directory"):
            check_esp(missing)
        with self.assertRaises(ValueError), redirect_stdout(io.StringIO()):
            main(["--esp", str(missing)])

    def test_empty_esp_fails_closed(self):
        empty = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (empty / "EFI" / "BOOT").mkdir(parents=True)
        with self.assertRaisesRegex(ValueError, "no files"):
            check_esp(empty)

    def test_qemu_rule_names_binaries_only(self):
        package = self.package({"docs/qemu-setup-notes.md": b"x", "qemu-img": b"x", "bin/qemu-system-aarch64": b"x",
                                "bin/qemu-nbd.exe": b"x", "qemu-storage-daemon": b"x", "qemu-windows/": b"",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(sorted(f["where"] for f in check_package(package)),
                         ["bin/qemu-nbd.exe", "bin/qemu-system-aarch64", "qemu-img", "qemu-storage-daemon"])

    def test_patterns_split_across_chunk_boundaries_are_found_once(self):
        private = "/".join(("", "home", "someone", "x")).encode()
        # With 8-byte chunks every marker below spans at least one boundary.
        data = b"\x7fELF\0" + b".debug_info" + b"pad" + private + b"..debug_line" + b"SeaB" + b"IOS"
        package = self.package({"app.elf": data, "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        with unittest.mock.patch.object(release_image_gate, "CHUNK_BYTES", 8):
            details = {(f["rule"], f["detail"]) for f in check_package(package)}
        self.assertEqual(details, {("R-1", "2 debug section name(s)"),
                                   ("R-2", "1 match(es) of build-host pattern '/home/'"),
                                   ("R-4", "SeaBIOS bytes in the package")})

    def test_home_path_ending_at_the_user_name_is_found(self):
        home = "/".join(("", "home", "someone")).encode()
        for ending in (b"", b"\0", b"\"", b" "):  # end of file, C string, quoted, word end
            for chunk in (8 << 20, 8):
                package = self.package({"app.elf": b"\x7fELF\0" + home + ending,
                                        "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
                with unittest.mock.patch.object(release_image_gate, "CHUNK_BYTES", chunk):
                    details = [f["detail"] for f in check_package(package)]
                self.assertEqual(details, ["1 match(es) of build-host pattern '/home/'"], (ending, chunk))

    def test_compressed_debug_sections_are_found(self):
        package = self.package({"app.elf": b"\x7fELF\0.zdebug_info.zdebug_line",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual([(f["rule"], f["detail"]) for f in check_package(package)],
                         [("R-1", "2 debug section name(s)")])

    def test_model_weights_are_scanned(self):
        private = "/".join(("", "home", "someone", "model")).encode()
        package = self.package({"models/m.gguf": b"GGUF\x03\0\0\0" + private + b"SeaBIOS",
                                "THIRD-PARTY-NOTICES.txt": (CLEAN_NOTICES + "model licence\n").encode()})
        found = {(f["rule"], f["where"]) for f in check_package(package)}
        self.assertEqual(found, {("R-2", "models/m.gguf"), ("R-4", "models/m.gguf")})

    def test_unreadable_member_is_a_finding(self):
        package = self.package({"app.efi": b"MZ payload", "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        raw = package.read_bytes()
        package.write_bytes(raw.replace(b"MZ payload", b"MZ paylo4d", 1))  # stored member, CRC now wrong
        found = check_package(package)
        self.assertEqual([(f["rule"], f["where"]) for f in found], [("scan", "app.efi")])
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--package", str(package), "--enforce"]), 1)

    def test_corrupt_lzma_member_is_a_finding(self):
        package = self.package({"THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        with zipfile.ZipFile(package, "a", zipfile.ZIP_LZMA) as archive:
            archive.writestr("app.efi", random.Random(1).randbytes(4000))
        raw = bytearray(package.read_bytes())
        start = raw.find(b"app.efi") + len("app.efi") + 20  # inside that member's compressed data
        raw[start:start + 40] = bytes(byte ^ 0xFF for byte in raw[start:start + 40])
        package.write_bytes(bytes(raw))
        self.assertEqual([(f["rule"], f["where"]) for f in check_package(package)], [("scan", "app.efi")])

    def test_markdown_counts_include_scan(self):
        self.assertIn("scan: 1", release_image_gate.markdown([{"rule": "scan", "where": "x", "detail": "y"}]))


if __name__ == "__main__":
    unittest.main()
