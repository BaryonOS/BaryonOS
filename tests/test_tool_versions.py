"""The rules of tools/tool_versions.py, without network."""

import io
import os
import re
import subprocess
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest import mock

import yaml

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
        self.assertEqual(tv.newest(["edk2-stable202608", "edk2-stable202611", "edk2-stable202702-rc1"]), "202611")

    def test_the_time_zone_version_is_a_year_and_a_letter(self):
        self.assertLess(tv.number("2025c"), tv.number("2026b"))
        self.assertLess(tv.number("2026b"), tv.number("2026f"))
        with mock.patch.object(tv, "fetch", return_value="2026f\n"):
            self.assertEqual(tv.latest("tz"), "2026f")
        with mock.patch.object(tv, "fetch", return_value="<html>"), self.assertRaisesRegex(ValueError, "no time zone version"):
            tv.latest("tz")

    def test_the_keyboard_layouts_follow_the_published_archives(self):
        page = '<a href="xkeyboard-config-2.9.tar.xz">x</a> <a href="xkeyboard-config-2.48.tar.xz">x</a> <a href="xkeyboard-config-2.49.tar.xz.sig">x</a>'
        with mock.patch.object(tv, "fetch", return_value=page):
            self.assertEqual(tv.latest("xkb"), "2.48")

    def test_nextest_tracks_the_runner_instead_of_sibling_crates(self):
        refs = '[{"ref":"refs/tags/cargo-nextest-0.9.154"},{"ref":"refs/tags/nextest-runner-1.0.0"}]'
        with mock.patch.object(tv, "fetch", return_value=refs) as fetch:
            self.assertEqual(tv.latest("tags:nextest-rs/nextest#cargo-nextest-"), "0.9.154")
            fetch.assert_called_once_with("https://api.github.com/repos/nextest-rs/nextest/git/matching-refs/tags/cargo-nextest-")

    def test_a_busy_server_is_asked_again_and_a_refusal_is_not(self):
        def answers(*codes):
            return [urllib.error.HTTPError("https://x", code, "no", None, None) if code else io.BytesIO(b"ok")
                    for code in codes]
        for codes, asked in (((503, 429, 0), 3), ((503,) * 4, 3), ((404, 0), 1)):
            with self.subTest(codes=codes), mock.patch.object(tv.time, "sleep"), \
                    mock.patch.object(tv.urllib.request, "urlopen", side_effect=answers(*codes)) as urlopen:
                if 0 in codes[:asked]:
                    self.assertEqual(tv.fetch("https://x"), "ok")
                else:
                    self.assertRaises(urllib.error.HTTPError, tv.fetch, "https://x")
                self.assertEqual(urlopen.call_count, asked)

    def test_state(self):
        held = ("trial runs", "2027-01-31")
        self.assertEqual(tv.state("26.3", "26.3.0", None, "2026-12-23"), "current")
        self.assertEqual(tv.state("1.9.0", "1.10.0", None, "2026-12-23"), "**behind**")
        self.assertIn("trial runs", tv.state("1.9.0", "1.10.0", held, "2027-01-30"))
        self.assertEqual(tv.state("1.9.0", "1.10.0", held, "2027-01-31"), "**behind**")

    def test_a_pin_above_the_newest_release_found_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "tag names may have changed"):
            tv.state("2.0.0", "1.9.0", None, "2026-12-23")

    def test_the_weekly_step_opens_edits_and_closes_one_issue(self):
        """Runs the real step as GitHub does (bash -e), with stand-ins for python3 and gh."""
        workflow = yaml.safe_load((ROOT / ".github/workflows/tool-versions.yml").read_text(encoding="utf-8"))
        step = workflow["jobs"]["compare"]["steps"][-1]
        for code, number, expected in ((1, "", "create"), (1, "7", "edit 7"), (0, "7", "close 7"), (0, "", None), (2, "7", None)):
            with self.subTest(code=code, number=number), tempfile.TemporaryDirectory() as name:
                folder = Path(name)
                (folder / "python3").write_text(f"#!/bin/sh\necho table\nexit {code}\n")
                (folder / "gh").write_text(
                    f'#!/bin/sh\nif [ "$1" = api ]; then case "$*" in *"creator=github-actions[bot]"*) echo "{number}";; esac; else echo "$2 $3" >> calls; fi\n')
                for tool in ("python3", "gh"):
                    (folder / tool).chmod(0o755)
                result = subprocess.run(
                    ["bash", "-e", "-c", step["run"]], cwd=folder, capture_output=True, text=True, timeout=30,
                    env={"PATH": f"{folder}:{os.environ['PATH']}", "GITHUB_REPOSITORY": "a/b",
                         "GITHUB_STEP_SUMMARY": str(folder / "summary"), "TITLE": step["env"]["TITLE"]})
                self.assertEqual(result.returncode, code if code > 1 else 0, result.stderr)
                calls = (folder / "calls").read_text() if (folder / "calls").exists() else ""
                self.assertEqual(calls.count("\n"), 0 if expected is None else 1, calls)
                self.assertTrue(calls.startswith(expected or ""), calls)

    def test_the_lowest_of_several_pins_counts_and_a_missing_pin_is_an_error(self):
        with mock.patch.object(tv, "fetch", return_value="node-version: 26.15.1\nnode-version: 26.9.0"):
            self.assertEqual(tv.pinned("a/b", "c", r"node-version: ([\d.]+)"), "26.9.0")
            with self.assertRaisesRegex(ValueError, "no version matches"):
                tv.pinned("a/b", "c", r"rust: ([\d.]+)")


if __name__ == "__main__":
    unittest.main()
