#!/usr/bin/env python3
"""Host tests for the window-session network smoke verdict; no QEMU or native evidence."""
from __future__ import annotations
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_session_net as runner  # noqa: E402


def record(**fields: int) -> bytes:
    values = {**runner.EXPECTED, **fields}
    body = b"".join(b"NET:STATUS:%s:%020d\n" % (key.encode(), value) for key, value in values.items())
    return b"NET:STATUS:BEGIN\n" + body + b"NET:STATUS:END\n"


MANIFESTS = b"NET:MANIFEST:PASS\nWINDOW:MANIFEST:PASS\n"
STARTING = record(IPV4=0, GATEWAY=0, PREFIX=0, LEASES=0)


class Verdict(unittest.TestCase):
    def test_expected_lease_after_startup_record_passes(self):
        transcript = MANIFESTS + STARTING + record()
        self.assertEqual(runner.evaluate(transcript), (True, None))
        self.assertEqual(runner.records(transcript)[-1]["IPV4"], 0x0A00020F)

    def test_missing_manifest_marker_fails(self):
        for missing in (b"NET:MANIFEST:PASS\n", b"WINDOW:MANIFEST:PASS\n"):
            transcript = MANIFESTS.replace(missing, b"") + record()
            self.assertFalse(runner.evaluate(transcript)[0])

    def test_failure_marker_wins_over_a_good_record(self):
        # B C1: any subsystem's failure marker after the lease, not only the network ones.
        for marker in (b"WINDOW:FAIL:CRITICAL_SERVICE_EXIT\n", b"NET:FAIL:X\n", b"NETSVC:FAIL:TIMEOUT\n",
                       b"KEYRING:FAIL:UNLOCK\n", b"M5:FAIL\n", b"M1:FAIL:\n"):
            passed, error = runner.evaluate(MANIFESTS + record() + marker)
            self.assertFalse(passed)
            self.assertIn("FAIL", error)

    def test_words_containing_fail_are_not_markers(self):
        self.assertEqual(runner.evaluate(MANIFESTS + record() + b"NET:FAILOVER:0\nM1:FAILSAFE\n"), (True, None))

    def test_no_lease_fails(self):
        self.assertEqual(runner.evaluate(MANIFESTS + STARTING), (False, "no lease record"))

    def test_first_lease_must_match_exactly(self):
        for wrong in (dict(GATEWAY=0), dict(IPV4=0x0A000210), dict(PREFIX=16), dict(NIC=0), dict(WITHDRAWALS=1)):
            self.assertFalse(runner.evaluate(MANIFESTS + record(**wrong) + record())[0], wrong)

    def test_a_later_withdrawal_or_lease_change_fails(self):
        withdrawn = record(IPV4=0, GATEWAY=0, PREFIX=0, WITHDRAWALS=1)
        for later in (withdrawn, record(GATEWAY=0x0A000201), record(LEASES=2)):
            passed, error = runner.evaluate(MANIFESTS + STARTING + record() + later)
            self.assertFalse(passed, later)
            self.assertIn("unexpected lease records", error)

    def test_serial_head_reads_at_most_the_limit(self):
        import tempfile
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "serial.txt"
            self.assertEqual(runner.serial_head(path), b"")
            path.write_bytes(b"x" * (runner.SERIAL_LIMIT + 10))
            self.assertEqual(len(runner.serial_head(path)), runner.SERIAL_LIMIT)

    def test_truncated_record_is_ignored(self):
        transcript = MANIFESTS + record()[:-len(b"NET:STATUS:END\n")]
        self.assertEqual(runner.records(transcript), [])
        self.assertFalse(runner.evaluate(transcript)[0])

    def test_only_the_net_and_release_profiles_are_accepted(self):
        good = {"loader_feature": runner.LOADER, "source_sha256": "s", "source_fingerprint_version": 3}
        for feature in ("native-window-session-net", "native-window-session-release"):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), [])
        for feature in ("native-window-session", "native-window-session-release-x", None):
            self.assertEqual(runner.mismatches({**good, "kernel_feature": feature}, "s"), ["kernel_feature"])
        self.assertEqual(runner.mismatches({**good, "kernel_feature": "native-window-session-release"}, "t"),
                         ["source_sha256"])

    def test_network_stays_inside_qemu_user_networking(self):
        netdevs = [runner.NETWORK[i + 1] for i, item in enumerate(runner.NETWORK) if item == "-netdev"]
        self.assertEqual(netdevs, ["user,id=net0,restrict=off,ipv6=off"])
        self.assertNotIn("hostfwd", " ".join(runner.NETWORK))


if __name__ == "__main__":
    unittest.main()
