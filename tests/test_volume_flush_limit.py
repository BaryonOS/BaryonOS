"""A disk may take its full time for both flushes of one save before a waiting service
gives up (issue 1855). The limits are in crates that do not know each other."""
from __future__ import annotations

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
FLUSHES = 2


def constant(path: str, name: str) -> int:
    found = re.findall(rf"^pub const {name}: u64 = ([0-9_]+);$", (ROOT / path).read_text(encoding="utf-8"), re.M)
    if len(found) != 1:
        raise AssertionError(f"{name} is not one number in {path}")
    return int(found[0])


class FlushLimitTests(unittest.TestCase):
    def test_both_flushes_of_a_save_fit_in_every_wait_for_it(self):
        flush = constant("crates/virtio-core/src/lib.rs", "FLUSH_TICKS")
        for path, name in (("services/keyring/src/wire.rs", "COMMIT_TICKS"),
                           ("sdk/runtime/src/lib.rs", "STORAGE_REPLY_TICKS")):
            # Room for the reads and writes between the flushes.
            with self.subTest(name):
                self.assertLessEqual(FLUSHES * flush + 1_000, constant(path, name))

    def test_the_destination_service_waits_as_long_as_the_kernel(self):
        self.assertEqual(constant("services/destination/src/device.rs", "TIMEOUT"),
                         constant("crates/virtio-core/src/lib.rs", "FLUSH_TICKS"))

    def test_both_kernel_paths_use_the_shared_limit(self):
        for name in ("volume.rs", "update.rs"):
            with self.subTest(name):
                source = (ROOT / "kernel/src/m2/m3" / name).read_text(encoding="utf-8")
                self.assertEqual(source.count("Operation::Flush => FLUSH_TICKS,"), 1)


if __name__ == "__main__":
    unittest.main()
