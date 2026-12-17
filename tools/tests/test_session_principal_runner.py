"""Host tests for tools/run_session_principal.py (A03 K1c TEST fixture).

Invariant (docs/implementation/A03-SESSION-KERNEL-FIXTURE.md, kernel
acceptance): a run passes only with raw QEMU exit 33, each session marker
exactly once and in order, and no SESSION:FAIL: line. These tests exercise the
runner's pure verdict and its build-profile gate only; no QEMU is started and
they are not native evidence."""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = next(path for path in Path(__file__).resolve().parents
            if (path / "tools/run_session_principal.py").is_file())
sys.path.insert(0, str(ROOT / "tools"))
import run_session_principal as runner  # noqa: E402


def transcript(*session_lines: str) -> str:
    return "\n".join(("KERNEL:ENTRY", "M2:PASS", *session_lines, "M1:PASS")) + "\n"


GOOD = transcript(
    "SESSION:MANIFEST:PASS",
    "SESSION:RETIRE:KILLED=1",
    "SESSION:CLEANUP:PASS",
    "SESSION:PRINCIPAL:PASS",
)


class SessionVerdictTests(unittest.TestCase):
    def test_accepts_all_markers_in_order_with_exit_33(self):
        self.assertEqual(runner.evaluate(GOOD, 33), [
            "SESSION:MANIFEST:PASS", "SESSION:RETIRE:KILLED=1",
            "SESSION:CLEANUP:PASS", "SESSION:PRINCIPAL:PASS",
        ])

    def test_each_required_marker_must_appear_exactly_once(self):
        for marker in runner.MARKERS:
            for bad in (GOOD.replace(marker + "\n", ""), GOOD + marker + "\n"):
                with self.subTest(marker=marker, text=bad), self.assertRaises(ValueError):
                    runner.evaluate(bad, 33)

    def test_markers_out_of_order_are_refused(self):
        swapped = transcript("SESSION:MANIFEST:PASS", "SESSION:PRINCIPAL:PASS",
                             "SESSION:RETIRE:KILLED=1")
        with self.assertRaises(ValueError):
            runner.evaluate(swapped, 33)

    def test_a_different_kill_count_is_not_the_marker(self):
        for count in ("0", "2"):
            with self.subTest(count=count), self.assertRaises(ValueError):
                runner.evaluate(GOOD.replace("KILLED=1", "KILLED=" + count), 33)

    def test_fail_line_refuses_even_with_every_marker(self):
        for line in ("SESSION:FAIL:ROLE_RESULT", "M3:FAIL:PAGE", "PANIC"):
            with self.subTest(line=line), self.assertRaises(ValueError):
                runner.evaluate(GOOD + line + "\n", 33)

    def test_assist_case_requires_its_marker_before_principal(self):
        assist = transcript(
            "SESSION:MANIFEST:PASS",
            "SESSION:RETIRE:KILLED=1",
            "SESSION:ASSIST:PASS",
            "SESSION:CLEANUP:PASS",
            "SESSION:PRINCIPAL:PASS",
        )
        self.assertIn("SESSION:ASSIST:PASS", runner.evaluate(assist, 33, "assist"))
        # After PRINCIPAL but still before the kernel's M1 end marker.
        late = assist.replace("SESSION:ASSIST:PASS\n", "").replace(
            "SESSION:PRINCIPAL:PASS\n", "SESSION:PRINCIPAL:PASS\nSESSION:ASSIST:PASS\n")
        self.assertLess(late.index("SESSION:PRINCIPAL:PASS"), late.index("SESSION:ASSIST:PASS"))
        self.assertLess(late.index("SESSION:ASSIST:PASS"), late.index("M1:PASS"))
        for bad in (GOOD, late):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                runner.evaluate(bad, 33, "assist")
        # The plain profile must never claim the assist evidence.
        with self.assertRaises(ValueError):
            runner.evaluate(assist, 33)
        census = assist.replace("SESSION:ASSIST:PASS", "SESSION:CENSUS:PASS")
        self.assertIn("SESSION:CENSUS:PASS", runner.evaluate(census, 33, "census"))
        for case, bad in (("census", assist), ("assist", census), ("normal", census)):
            with self.subTest(case=case), self.assertRaises(ValueError):
                runner.evaluate(bad, 33, case)

    def test_wrong_or_malformed_exit_is_refused(self):
        for raw_exit in (35, 0, 1, None, True, "33", 33.0):
            with self.subTest(raw_exit=raw_exit), self.assertRaises(ValueError):
                runner.evaluate(GOOD, raw_exit)

    def test_malformed_serial_output_is_refused(self):
        for stdout in (None, b"SESSION:PRINCIPAL:PASS", 0):
            with self.subTest(stdout=stdout), self.assertRaises(ValueError):
                runner.evaluate(stdout, 33)
        self.assertEqual(runner.session_lines(None), [])


class SessionProfileGateTests(unittest.TestCase):
    def test_other_build_profile_never_boots_and_reports_failure(self):
        with tempfile.TemporaryDirectory() as scratch:
            build = Path(scratch)
            (build / "manifest.json").write_text(json.dumps({
                "kernel_feature": "native-task-grant", "source_sha256": "s",
            }), encoding="utf-8")
            with mock.patch.object(runner, "BUILD", build), \
                    mock.patch.object(runner, "source_hash", return_value="s"), \
                    mock.patch.object(runner, "run_guest", side_effect=AssertionError("booted")), \
                    mock.patch("builtins.print"):
                self.assertEqual(runner.main(["--case", "normal"]), 1)
            report = json.loads((build / "session-principal-normal.json").read_text())
            self.assertIs(report["passed"], False)
            self.assertIn("test-session-principal", report["error"])
            self.assertNotIn("guest", report)


if __name__ == "__main__":
    unittest.main()
