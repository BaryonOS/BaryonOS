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

    def test_shutdown_requires_complete_serial_lines(self):
        for apps, mask in ((False, 31), (True, 255)):
            lines = (b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS", f"WINDOW:INITMASK:{mask:020d}".encode(),
                     b"SYSTEM:LOCK:LOCKED", b"WINDOW:LIVE_PROCESSES:00000000000000000000",
                     b"WINDOW:LIVE_HANDLES:00000000000000000000", b"WINDOW:CLEANUP:PASS",
                     b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE")
            for delimiter in (b"\n", b"\r", b"\r\n"):
                with self.subTest(apps=apps, delimiter=delimiter):
                    raw = delimiter.join((*lines, b""))
                    session.check_keylock_shutdown(raw, 0, apps=apps)
                    with self.assertRaises(ValueError):
                        session.check_keylock_shutdown(raw[:-1], 0, apps=apps)

    def test_keylock_cannot_replace_another_gate(self):
        for options in (dict(smoke=False), dict(smoke=True, xhci_session=True),
                        dict(smoke=True, recovery_handshake=True), dict(smoke=True, av=True)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                session.run(timeout=100, bios_rom=None, vga_rom=None, keylock_shutdown=True, **options)
