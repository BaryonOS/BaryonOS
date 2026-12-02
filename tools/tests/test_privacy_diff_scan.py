"""Tests for tools/privacy_diff_scan.py.

Every value below is synthetic and assembled at run time, so this file itself never
contains a literal that looks like personal data (owner decision of 2 December 2026).
"""

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import privacy_diff_scan as scan  # noqa: E402

HOME = "/" + "home" + "/" + "zq" + "synth"
WIN = "C:" + "\\" + "Users" + "\\" + "Zq" + "synth"
MAC = ":".join(["08", "1b", "2c", "3d", "4e", "5f"])
PRIVATE = ".".join(["10", "203", "0", "2"])
SERIAL = "Ser" + "ial" + "_number = " + "AB12" + "CD34" + "EF"
KEY = "-----BEGIN " + "OPENSSH " + "PRIVATE KEY-----"


def rules(text, path="docs/x.md", entries=(), denylist=()):
    return scan.scan_line(path, text, list(entries), list(denylist))


class Rules(unittest.TestCase):
    def test_each_rule_flags_a_synthetic_value(self):
        for text, rule in ((f"run in {HOME}/projects", "home-path"), (f"{WIN}\\repo", "windows-user-path"),
                           ("/" + "Users/" + "Zqsynth/repo", "macos-user-path"), (f"nic {MAC}", "mac-address"),
                           (f"gateway {PRIVATE}", "private-ip"), (SERIAL, "serial-field"), (KEY, "key-material")):
            with self.subTest(rule=rule):
                self.assertEqual(rules(text), [rule])

    def test_generic_and_synthetic_values_pass(self):
        for text in ("/home/agent/x", "/home/claude/x", "/home/runner/work", "/home/<user>/x",
                     "C:\\Users\\Public\\x", "C:\\Users\\%USERNAME%\\x", "/Users/Shared/x",
                     "mac " + ":".join(["52", "54", "00", "12", "34", "56"]), "127.0.0.1:8090", "version 10.0",
                     "serial=" + "VOL" + "-SYSTEM-TEST", "serial=" + "NOS-" + "B03-STORE", "-serial stdio", "mac " + ":".join(["02", "00", "00", "aa", "bb", "cc"]), ".".join(["10", "0", "2", "15"]) + " slirp guest", "ser" + "ial = tracecase(\"x\")", "serial_number: XXXXXXXX", "192.0.2.15", "an ordinary line"):
            with self.subTest(text=text):
                self.assertEqual(rules(text), [])

    def test_escaped_windows_path_is_found(self):
        self.assertEqual(rules(WIN.replace("\\", "\\\\")), ["windows-user-path"])


class Allowlist(unittest.TestCase):
    ENTRY = {"rule": "private-ip", "paths": ["tools/run_network_*.py"], "cidr": ".".join(["10", "203", "0", "0"]) + "/30",
             "reason": "Synthetic network namespace for the test."}

    def test_entry_is_scoped_by_path_and_cidr(self):
        self.assertEqual(rules(f"ip {PRIVATE}", "tools/run_network_dhcp.py", [self.ENTRY]), [])
        self.assertEqual(rules(f"ip {PRIVATE}", "docs/notes.md", [self.ENTRY]), ["private-ip"])
        other = ".".join(["10", "203", "0", "9"])
        self.assertEqual(rules(f"ip {other}", "tools/run_network_dhcp.py", [self.ENTRY]), ["private-ip"])

    def test_entries_need_a_reason_and_a_known_rule(self):
        for bad in ('[[allow]]\nrule = "private-ip"\npaths = ["x"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/8"\n',
                    '[[allow]]\nrule = "nope"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "private-ip"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["x"]\nreason = "r"\nvalue = "v"\n'):
            with self.subTest(bad=bad), tempfile.TemporaryDirectory() as tmp:
                (Path(tmp) / ".github").mkdir()
                (Path(tmp) / scan.ALLOWLIST).write_text(bad, encoding="utf-8")
                with self.assertRaises(ValueError):
                    scan.load_allowlist(Path(tmp))

    def test_allowlist_file_may_name_cidrs_but_nothing_else(self):
        self.assertEqual(rules(f'cidr = "{PRIVATE}/32"', scan.ALLOWLIST), [])
        self.assertEqual(rules(f"reason = \"seen at {HOME}\"", scan.ALLOWLIST), ["home-path"])

    def test_repository_allowlist_loads(self):
        self.assertTrue(all(entry["reason"] for entry in scan.load_allowlist(scan.ROOT)))


class Denylist(unittest.TestCase):
    def test_local_denylist_outside_the_repository(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "deny.txt"
            path.write_text("# comment\nzz-synthetic-host\n", encoding="utf-8")
            with mock.patch.dict(os.environ, {"PRIVACY_SCAN_DENYLIST": str(path)}):
                denylist = scan.load_denylist()
        self.assertEqual(rules("ping ZZ-Synthetic-Host.local", denylist=denylist), ["local-denylist"])

    def test_denylist_inside_the_repository_is_refused(self):
        with mock.patch.dict(os.environ, {"PRIVACY_SCAN_DENYLIST": str(scan.ROOT / "README.md")}):
            with self.assertRaises(ValueError):
                scan.load_denylist()


class Diff(unittest.TestCase):
    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                       cwd=self.repo, check=True, capture_output=True)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        self.git("init", "-q")
        (self.repo / "a.txt").write_text(f"keep\nold {HOME}\n", encoding="utf-8")
        self.git("add", "a.txt")
        self.git("commit", "-q", "-m", "base")

    def tearDown(self):
        self.tmp.cleanup()

    def test_only_added_lines_with_their_numbers(self):
        (self.repo / "a.txt").write_text(f"keep\nnew {MAC}\n", encoding="utf-8")
        (self.repo / "b.txt").write_text("one\ntwo\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "change")
        lines = scan.added_lines("HEAD~1", "HEAD", self.repo)
        self.assertEqual(lines, [("a.txt", 2, f"new {MAC}"), ("b.txt", 1, "one"), ("b.txt", 2, "two")])

    def test_a_moved_file_is_scanned_in_full(self):
        (self.repo / "evidence").mkdir()
        self.git("mv", "a.txt", "evidence/a.txt")
        self.git("commit", "-q", "-m", "move")
        lines = scan.added_lines("HEAD~1", "HEAD", self.repo)
        self.assertEqual(lines, [("evidence/a.txt", 1, "keep"), ("evidence/a.txt", 2, f"old {HOME}")])
        self.assertEqual(scan.scan_line(*lines[1][::2], [], []), ["home-path"])

    def test_output_names_location_and_rule_but_never_the_value(self):
        (self.repo / "a.txt").write_text(f"keep\nnew {MAC}\n", encoding="utf-8")
        self.git("commit", "-q", "-am", "change")
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = scan.main(["--base", "HEAD~1", "--head", "HEAD"])
        self.assertEqual(code, 1)
        self.assertIn("a.txt:2: mac-address", out.getvalue())
        self.assertNotIn(MAC, out.getvalue() + err.getvalue())


if __name__ == "__main__":
    unittest.main()
