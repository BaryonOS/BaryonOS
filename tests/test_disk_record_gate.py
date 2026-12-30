"""Issue 1623: every kernel that grants sectors of the volume disk reads the loader's disk record.

Without the record a kernel uses absolute sectors, so a feature gate on it would turn a rejected disk into
one that is written. Host check of the source; the kernel itself cannot run here.
"""
from __future__ import annotations

from pathlib import Path
import re
import unittest

KERNEL = Path(__file__).resolve().parents[1] / "kernel/src"
GATE = '#[cfg(feature = "native-window-session")]'


def attributes(source: str, code: str) -> list[str]:
    """The attributes of the one line that starts with `code`, without comments and `unsafe {`."""
    lines = [line.strip() for line in source.splitlines()]
    at, = (number for number, line in enumerate(lines) if line.startswith(code))
    found = []
    for line in reversed(lines[:at]):
        if line.startswith("#["):
            found.append(line)
        elif not line.startswith("//") and line != "unsafe {" and "_OFFSET" not in line:
            break
    return found


class DiskRecordGateTests(unittest.TestCase):
    def test_the_record_is_read_whenever_the_volume_grant_is_compiled(self):
        run = (KERNEL / "m2.rs").read_text()
        self.assertEqual(attributes(run, "static mut DISK: BootDisk = BootDisk::Rejected;"), [GATE])
        self.assertEqual(attributes(run, "DISK = BootDisk::decode(&bytes);"), [GATE])
        self.assertEqual(attributes(run, "static mut INSTALL: Install = Install(Err(NO_RECORD));"), [GATE])
        self.assertEqual(attributes(run, "let decoded = Install::decode(&record.read());"), [GATE])
        # The block between them is for the network build only; the record itself is kept in every build.
        self.assertRegex(run, r"let decoded = [^;]+;\s*#\[cfg[^\]]+\]\s*\{[^{}]*\}\s*INSTALL = decoded;")
        self.assertEqual(attributes((KERNEL / "m2/m3.rs").read_text(), "mod window_session;"), [GATE])

    def test_the_grant_uses_the_record_and_has_no_default(self):
        session = (KERNEL / "m2/m3/window_session.rs").read_text()
        self.assertEqual(attributes(session, "let disk = "), [])
        self.assertIn("let disk = crate::m2::disk();", session)
        self.assertEqual(re.findall(r"= BootDisk::Unavailable;", session), [])


if __name__ == "__main__":
    unittest.main()
