#!/usr/bin/env python3
"""Host tests for tools/release_image_gate.py on synthetic ESP trees and package ZIPs; no build or QEMU."""
from __future__ import annotations

import io
import sys
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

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

    def test_clean_image_and_package_have_no_findings(self):
        esp = self.tree({"kernel.elf": b"\x7fELF" + b"\0" * 64, "EFI/BOOT/BOOTX64.EFI": b"MZ" + b"\0" * 64})
        package = self.package({"disk/kernel.elf": b"\x7fELF", "OVMF_CODE.fd": b"fw",
                                "THIRD-PARTY-NOTICES.txt": CLEAN_NOTICES.encode()})
        self.assertEqual(check_esp(esp) + check_package(package), [])
        with redirect_stdout(io.StringIO()):
            self.assertEqual(main(["--esp", str(esp), "--package", str(package), "--enforce"]), 0)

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

    def test_unsafe_member_names_are_rejected(self):
        with self.assertRaises(ValueError):
            check_package(self.package({"../escape.txt": b"x"}))


if __name__ == "__main__":
    unittest.main()
