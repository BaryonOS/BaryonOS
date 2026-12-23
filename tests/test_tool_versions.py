"""The rules of tools/tool_versions.py, without network."""

import re
import sys
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import tool_versions as tv


class ToolVersionTests(unittest.TestCase):
    def test_every_pin_of_this_repository_is_found(self):
        for tool, repository, path, pattern, _ in tv.PINS:
            if repository == tv.BARYON:
                with self.subTest(tool=tool):
                    self.assertRegex((ROOT / path).read_text(encoding="utf-8"), pattern)

    def test_every_exception_names_a_checked_tool_and_a_date(self):
        known = {(tool, repository) for tool, repository, *_ in tv.PINS}
        for key, (reason, day) in tv.HELD.items():
            self.assertIn(key, known)
            self.assertTrue(reason)
            self.assertIsNotNone(re.fullmatch(r"20\d\d-\d\d-\d\d", day))

    def test_newest_ignores_candidates_and_compares_numbers(self):
        self.assertEqual(tv.newest(["v9.2.0", "v11.2.0", "v11.10.0", "v12.0.0-rc1", "rel-1.17.0", "nightly"]), "11.10.0")
        with self.assertRaisesRegex(ValueError, "no stable version"):
            tv.newest(["v1.0.0-rc1"])

    def test_state(self):
        held = ("trial runs", "2027-01-31")
        self.assertEqual(tv.state("26.3", "26.3.0", None, "2026-12-23"), "current")
        self.assertEqual(tv.state("1.9.0", "1.10.0", None, "2026-12-23"), "**behind**")
        self.assertIn("trial runs", tv.state("1.9.0", "1.10.0", held, "2027-01-30"))
        self.assertEqual(tv.state("1.9.0", "1.10.0", held, "2027-01-31"), "**behind**")

    def test_the_lowest_of_several_pins_counts_and_a_missing_pin_is_an_error(self):
        with mock.patch.object(tv, "fetch", return_value="node-version: 26.15.1\nnode-version: 26.9.0"):
            self.assertEqual(tv.pinned("a/b", "c", r"node-version: ([\d.]+)"), "26.9.0")
            with self.assertRaisesRegex(ValueError, "no version matches"):
                tv.pinned("a/b", "c", r"rust: ([\d.]+)")


if __name__ == "__main__":
    unittest.main()
