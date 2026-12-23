"""The image scan for public test secrets finds a planted secret in each form."""

import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from public_secret_scan import PUBLIC_SECRETS, refuse_public_secrets  # noqa: E402


class PublicSecretScanTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.image = Path(temporary.name)
        (self.image / "EFI/BOOT").mkdir(parents=True)
        (self.image / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"MZ" + bytes(64))

    def plant(self, data: bytes) -> None:
        (self.image / "kernel.elf").write_bytes(b"\x7fELF" + bytes(61) + data + bytes(7))

    def test_a_planted_secret_fails_whole_and_in_immediates(self):
        for source, secret in PUBLIC_SECRETS.items():
            pieces = [secret[at:at + 8] for at in range(0, 32, 8)]
            # movabs rax, imm64; mov [rsp+n], rax
            code = b"".join(b"\x48\xb8" + piece + b"\x48\x89\x44\x24\x08" for piece in reversed(pieces))
            for data in (secret, code):
                self.plant(data)
                with self.assertRaisesRegex(ValueError, "kernel.elf holds the test secret of " + re.escape(source)):
                    refuse_public_secrets(self.image)

    def test_an_image_without_a_whole_secret_passes(self):
        self.plant(b"")
        refuse_public_secrets(self.image)
        for secret in PUBLIC_SECRETS.values():
            self.plant(secret[:24])
            refuse_public_secrets(self.image)

    def test_nothing_to_scan_is_refused(self):
        with tempfile.TemporaryDirectory() as empty:
            for image in (Path(empty), Path(empty) / "missing"):
                with self.assertRaisesRegex(ValueError, "No image files"):
                    refuse_public_secrets(image)

    def test_every_public_secret_in_the_sources_is_listed(self):
        listed = subprocess.run(["git", "grep", "-hoE", r'SECRET[A-Z_]*: \[u8; SECRET_BYTES\] = \*b"[^"]+"', "--",
                                 "*.rs"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
        self.assertEqual(sorted(re.findall(r'"([^"]+)"', listed)),
                         sorted(secret.decode() for secret in PUBLIC_SECRETS.values()))
        for source, secret in PUBLIC_SECRETS.items():
            self.assertIn(f'*b"{secret.decode()}"', (ROOT / source).read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
