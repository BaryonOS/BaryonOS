"""Cross-host comparison of repro_check reports; synthetic reports only."""
import contextlib
import copy
import io
import json
from pathlib import Path
import sys
import tempfile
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
            "loader only": report(loader="l2"),
            "payload only": report(payload="p2"),
            "drift within one host": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1"}},
                                                  {"sha256": {"kernel": "k2", "loader": "l1", "image_payload": "p1"}}]),
            "extra artifact": report(runs=[{"sha256": {"kernel": "k1", "loader": "l1", "image_payload": "p1",
                                                       "extra": "x"}}] * 2),
            "no runs": report(runs=[]),
            "run not an object": report(runs=[None, None]),
            "not an object": None,
        }
        for name, other in cases.items():
            with self.subTest(name):
                result = repro_compare.compare({"a": report(), "b": other}, COMMIT)
                self.assertFalse(result["passed"])
                self.assertTrue(result["errors"])

    def test_a_single_host_is_not_cross_host_evidence(self):
        self.assertFalse(repro_compare.compare({"a": report()}, COMMIT)["passed"])

    def test_both_fingerprints_absent_fail(self):
        bare = report()
        del bare["source_sha256"]
        self.assertFalse(repro_compare.compare({"a": bare, "b": copy.deepcopy(bare)}, COMMIT)["passed"])


class MainTests(unittest.TestCase):
    def run_main(self, contents):
        with tempfile.TemporaryDirectory() as tmp:
            args = ["--expected-commit", COMMIT]
            for host, text in contents.items():
                path = Path(tmp) / f"{host}.json"
                if text is not None:
                    path.write_text(text, encoding="utf-8")
                args.append(f"{host}={path}")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = repro_compare.main(args)
            return code, json.loads(out.getvalue())

    def test_exit_code_follows_the_result(self):
        good = json.dumps(report())
        self.assertEqual(self.run_main({"a": good, "b": good})[0], 0)
        for name, other in {"missing file": None, "empty file": "", "invalid json": "{", "list": "[]"}.items():
            with self.subTest(name):
                code, result = self.run_main({"a": good, "b": other})
                self.assertEqual(code, 1)
                self.assertFalse(result["passed"])

    def test_duplicate_host_is_a_usage_error(self):
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            repro_compare.main(["--expected-commit", COMMIT, "a=x", "a=y"])


if __name__ == "__main__":
    unittest.main()
