"""FR-S02 host negatives for the opt-in shutdown gate. No guest acceptance."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session as session


class WindowKeylock(unittest.TestCase):
    def test_partial_or_ambiguous_teardown_is_insufficient(self):
        for transcript in (b"", b"SYSTEM:LOCK:LOCKED\n", b"WINDOW:CLEANUP:PASS\nPOWER:S5:WRITE\n",
                           b"POWER:S5:WRITE\nSYSTEM:LOCK:LOCKED\n", b"SYSTEM:LOCK:LOCKED\n" * 2,
                           b"WINDOW:FAIL:KEY_NOT_ERASED\n"):
            with self.subTest(transcript=transcript), self.assertRaises(ValueError):
                session.check_keylock_shutdown(transcript, 0)

    def test_keylock_cannot_replace_another_gate(self):
        for options in (dict(smoke=False), dict(smoke=True, xhci_session=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, av=True)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, keylock_shutdown=True, **options)

    def test_auth_cannot_replace_the_plain_shutdown_or_other_gates(self):
        for options in (dict(smoke=False), dict(smoke=True, keylock_shutdown=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, scale=2)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, auth_shutdown=True, **options)
