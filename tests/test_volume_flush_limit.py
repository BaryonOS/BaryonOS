"""A disk may take its full time for both flushes of one save before a waiting service
gives up (issue 1855). The limits are in crates that do not know each other."""
from __future__ import annotations

from pathlib import Path
import re
import sys
import unittest
from math import prod

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import run_system


def factor(term: str) -> int:
    if term.replace("_", "").isdigit():
        return int(term)
    match = re.fullmatch(r"(?:\w+::)*(\w+)(?:\.div_ceil\(([0-9_]+)\))?", term)
    if not match:
        raise AssertionError(f"unsupported constant factor: {term}")
    value = SHARED[match[1]]
    divisor = int(match[2] or 1)
    return (value + divisor - 1) // divisor


def constant(path: str, name: str) -> int:
    """Read sums and differences of products without executing source text."""
    found = re.findall(rf"^(?:pub )?const {name}: u64 = (.+);$", (ROOT / path).read_text(encoding="utf-8"), re.M)
    if len(found) != 1:
        raise AssertionError(f"{name} is not one line in {path}")
    total = 0
    terms = iter(re.split(r"([+-])", "+" + found[0])[1:])
    for sign, term in zip(terms, terms, strict=True):
        value = prod(factor(part.strip()) for part in term.split("*"))
        total += -value if sign == "-" else value
    return total


KERNEL = "kernel/src/m2/m3/volume.rs"
RUNTIME, KEYRING = "sdk/runtime/src/lib.rs", "services/keyring/src/wire.rs"
SHARED: dict[str, int] = {}
SHARED.update({name: constant(path, name) for path, name in (
    (RUNTIME, "STORAGE_REPLY_TICKS"), (RUNTIME, "SYSTEM_REPLY_TICKS"), (KEYRING, "COMMIT_TICKS"),
    ("kernel/src/m2/nvme.rs", "START_LIMIT_MS"))})


class FlushLimitTests(unittest.TestCase):
    def test_every_flush_of_a_save_fits_in_every_wait_for_it(self):
        flush = constant("crates/virtio-core/src/lib.rs", "FLUSH_TICKS")
        # A record of the system needs a third flush: the volume wipes the old version.
        session = "sdk/examples/window-session/src/"
        for flushes, path, name, unit in (
                (2, KEYRING, "COMMIT_TICKS", 1), (2, RUNTIME, "STORAGE_REPLY_TICKS", 1),
                (3, RUNTIME, "SYSTEM_REPLY_TICKS", 1),
                (3, "sdk/examples/settings-volume/src/service.rs", "LIMIT", 1),
                (3, session + "init_projects.rs", "TICKS", 1),
                (3, session + "auth_service.rs", "STORE_SECS", 100)):
            # Room for the reads and writes between the flushes.
            with self.subTest(path=path, name=name):
                self.assertLessEqual(flushes * flush + constant(KERNEL, "NVME_TIMEOUT"), constant(path, name) * unit)

    def test_the_kernel_waits_as_long_as_a_physical_disk_may_take(self):
        # OCP Datacenter NVMe SSD Specification 2.8: CTO-3 (8 s) and TTR-2 (20 s), at 100 ticks a second.
        self.assertGreater(constant(KERNEL, "NVME_TIMEOUT"), 800)
        self.assertGreater(constant(KERNEL, "NVME_RESET_TIMEOUT"), 2_000)
        # The volume service holds its next request back until a flush and the reset after it end.
        self.assertGreater(constant("sdk/examples/volume-docs/src/disk.rs", "WAIT_ENDS"),
                           constant("crates/virtio-core/src/lib.rs", "FLUSH_TICKS")
                           + constant(KERNEL, "NVME_RESET_TIMEOUT"))
        source = (ROOT / KERNEL).read_text(encoding="utf-8")
        self.assertIn("_ if lane.nvme.is_some() => NVME_TIMEOUT,", source)
        self.assertRegex(source, r"port\.disk\.restart\(port\.clock\.now\(\)\);\s+"
                                 r"lane\.reset_deadline = now \+ NVME_RESET_TIMEOUT;")

    def test_the_service_gives_up_before_its_client(self):
        self.assertLess(constant("sdk/examples/settings-volume/src/service.rs", "LIMIT"),
                        SHARED["SYSTEM_REPLY_TICKS"])

    def test_the_page_of_a_new_account_waits_longer_than_the_service(self):
        # The service reads before saving and verifies the result before the page asks for the list.
        session = "sdk/examples/window-session/src/"
        self.assertGreater(constant(session + "shell.rs", "SAVE_MS"),
                           3 * constant(session + "auth_service.rs", "STORE_SECS") * 1000)

    def test_the_relay_trial_uses_the_limit_of_the_keyring(self):
        limit = SHARED["COMMIT_TICKS"]
        self.assertLess(limit, constant("sdk/examples/system/src/init.rs", "RELAY_PHASE_TICKS"))
        self.assertEqual(run_system.RELAY_COMMIT_TICKS, limit)
        kernel = (ROOT / "kernel/src/m2/m3/system.rs").read_text(encoding="utf-8").replace("_", "")
        self.assertIn(f"({limit}..{2 * limit}).contains(&maxticks)", kernel)
        self.assertIn(f"(0..{limit}).contains(&maxticks)", kernel)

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
