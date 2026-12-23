"""The scan for public test secrets: which forms it finds, and which it misses."""

import re
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from public_secret_scan import PUBLIC_SECRETS, refuse_public_secrets  # noqa: E402


class PublicSecretScanTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.image = Path(temporary.name)
        self.elves = self.image / "elves"
        self.image /= "image"
        (self.image / "EFI/BOOT").mkdir(parents=True)
        (self.image / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"MZ" + bytes(64))
        self.elves.mkdir()
        self.plant(b"")

    def plant(self, data: bytes, packed: bool = False) -> None:
        """One service: linked as an ELF file, and in the image, packed or as it is."""
        elf = b"\x7fELF" + bytes(61) + data + bytes(7)
        (self.elves / "service.elf").write_bytes(elf)
        (self.image / "kernel.elf").write_bytes(zlib.compress(elf) if packed else elf)

    def scan(self) -> None:
        refuse_public_secrets(self.image, self.elves)

    def test_a_planted_secret_fails_whole_and_in_immediates(self):
        for source, secret in PUBLIC_SECRETS.items():
            pieces = [secret[at:at + 8] for at in range(0, 32, 8)]
            # movabs rax, imm64; mov [rsp+n], rax
            code = b"".join(b"\x48\xb8" + piece + b"\x48\x89\x44\x24\x08" for piece in reversed(pieces))
            for data in (secret, code):
                self.plant(data)
                with self.assertRaisesRegex(ValueError, "kernel.elf holds the test secret of " + re.escape(source)):
                    self.scan()

    def test_a_packed_secret_is_found_in_the_elf_file(self):
        for source, secret in PUBLIC_SECRETS.items():
            self.plant(secret, packed=True)
            with self.assertRaisesRegex(ValueError, "^[^:]+: service.elf holds the test secret of " + re.escape(source)):
                self.scan()

    def test_the_documented_gaps(self):
        # When one of these starts to fail, the scan became better: change its docstring.
        for secret in PUBLIC_SECRETS.values():
            shifted = [secret[:4]] + [secret[at:at + 8] for at in range(4, 32, 8)]
            for size, pieces in ((4, [secret[at:at + 4] for at in range(0, 32, 4)]),
                                 (1, [secret[at:at + 1] for at in range(32)]), (8, shifted)):
                with self.subTest(size=size):
                    self.plant(b"".join(b"\xc7\x44\x24\x08" + piece for piece in pieces))
                    self.scan()

    def test_an_image_without_a_whole_secret_passes(self):
        self.scan()
        for secret in PUBLIC_SECRETS.values():
            self.plant(secret[:24])
            self.scan()

    def test_nothing_to_scan_is_refused(self):
        with tempfile.TemporaryDirectory() as empty:
            for nothing in (Path(empty), Path(empty) / "missing"):
                for pair in ((nothing, self.elves), (self.image, nothing)):
                    with self.assertRaisesRegex(ValueError, "No files to scan"):
                        refuse_public_secrets(*pair)

    def test_every_public_secret_in_the_sources_is_listed(self):
        listed = subprocess.run(["git", "grep", "-hoE", r'SECRET[A-Z_]*: \[u8; SECRET_BYTES\] = \*b"[^"]+"', "--",
                                 "*.rs"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
        self.assertEqual(sorted(re.findall(r'"([^"]+)"', listed)),
                         sorted(secret.decode() for secret in PUBLIC_SECRETS.values()))
        for source, secret in PUBLIC_SECRETS.items():
            self.assertIn(f'*b"{secret.decode()}"', (ROOT / source).read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
