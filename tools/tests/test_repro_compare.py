"""Cross-host comparison of repro_check reports; synthetic reports only."""
import copy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import repro_compare

COMMIT = "a" * 40


def report(kernel="k1", loader="l1", payload="p1", **changes):
    run = {"sha256": {"kernel": kernel, "loader": loader, "image_payload": payload}}
    value = {"passed": True, "source_sha256": "s1",
             "build_source": {"commit": COMMIT, "status": ""},
             "runs": [copy.deepcopy(run), copy.deepcopy(run)]}
    value.update(changes)
    return value


class CompareTests(unittest.TestCase):
    def test_identical_hosts_pass(self):
        result = repro_compare.compare({"ubuntu-24.04": report(), "ubuntu-26.04": report()}, COMMIT)
        self.assertTrue(result["passed"], result["errors"])
        self.assertEqual(result["sha256"], {"kernel": "k1", "loader": "l1", "image_payload": "p1"})

    def test_each_failure_is_rejected(self):
        cases = {
            "digest": report(kernel="k2"),
            "same-host failure": report(passed=False),
            "wrong commit": report(build_source={"commit": "b" * 40, "status": ""}),
            "dirty checkout": report(build_source={"commit": COMMIT, "status": " M x"}),
            "fingerprint": report(source_sha256="s2"),
            "one build": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1"}}]),
            "missing digest": report(runs=[{"sha256": {}}, {"sha256": {}}]),
        }
        for name, other in cases.items():
            with self.subTest(name):
                result = repro_compare.compare({"a": report(), "b": other}, COMMIT)
                self.assertFalse(result["passed"])
                self.assertTrue(result["errors"])

    def test_a_single_host_is_not_cross_host_evidence(self):
        self.assertFalse(repro_compare.compare({"a": report()}, COMMIT)["passed"])


if __name__ == "__main__":
    unittest.main()
