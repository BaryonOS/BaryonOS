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


class PatternGaps(unittest.TestCase):
    def test_variants_found_by_the_D2_review(self):
        user = "Zq" + "synth"
        cases = {
            "home-path": ["/home/" + user + "/x", "/var/home/" + user.lower() + "/x",
                          "\\/home\\/" + user.lower(), "%2Fhome%2F" + user.lower()],
            "windows-user-path": ["/mnt/c/Users/" + user, "/c/Users/" + user],
            "mac-address": [".".join(["081b", "2c3d", "4e5f"])],
            "private-ip": [".".join(["100", "64", "1", "9"]), "fd" + "12:3456::1", "fe" + "80::1",
                           ".".join(["010", "000", "000", "001"])],
            "serial-field": ["ID_" + "SERIAL_SHORT=" + "AB12CD34EF"],
            "key-material": ["-----BEGIN PGP " + "PRIVATE KEY BLOCK-----", "PuTTY-User-" + "Key-File-3: ssh-ed25519",
                             "Private" + "Key = " + "A" * 43 + "="],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_variants_found_by_the_delta_D2_review(self):
        user = "zq" + "synth"
        hexes = "08" + "1b2c3d4e5f"
        cases = {
            "home-path": ["/mnt/backup" + "/home/" + user + "/x", "/run/host" + "/home/" + user, "../" + "home/" + user,
                          "home/" + user + "/.bashrc", "/" + "HOME/" + user, "cd /" + "Home/" + user, "docs/" + "home/" + user + "/n.txt", "//" + "home//" + user],
            "macos-user-path": ["/Volumes/Data" + "/Users/" + user, "x/" + "Users/" + user + "/n.txt",
                                "cd " + "/users/" + user, "\\/Users\\/" + user, "%2F" + "Users%2F" + user],
            "mac-address": ["mac:" + ":".join(["08", "1b", "2c", "3d", "4e", "5f"]), "hw=" + hexes, "enx" + hexes],
            "serial-field": ['ATTRS{' + 'serial}=="' + "AB12CD34EF" + '"', "i" + "Serial    3 " + "AB12CD34EF"],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_variants_found_by_the_second_delta_D2_review(self):
        hexes = "08" + "1b2c3d4e5f"
        cases = {
            "private-ip": ["The NAS is at " + ".".join(["192", "168", "1", "20"]) + "."],
            "mac-address": ["wlx" + hexes, "wwx" + hexes],
            "serial-field": ['ENV{ID_' + 'SERIAL_SHORT}=="' + "WD-WCC6Y1234567" + '"',
                             'ENV{ID_' + 'SERIAL}=="' + "WDC_WD10EZEX-00B_WD-WCC6Y1234567" + '"',
                             'ATTRS{' + 'serial}=="' + "AB12_CD34EF" + '"',
                             "E: ID_" + "SERIAL=" + "WDC_WD10EZEX-08WN4A0_WD-WCC6Y0123456", "E: ID_" + "SERIAL=" + "WD_WX12345678",
                             "ser" + "ial: " + "AB_CDEF123456", "ser" + "ial = " + "1A.2B3C4D5E6F"],
            "home-path": ["/" + "home/" + "\u00e9" + "ric/x"],
            "windows-user-path": ["C:" + "\\" + "Users" + "\\" + "\u00c9" + "lodie"],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_prose_and_code_that_resemble_the_new_patterns_pass(self):
        for text in ("Home/End and Shift selection", "Left/Right/Home/End keys", "Windows 11 Home/Pro", "$HOME/projects", "XDG_CONFIG_HOME/x",
                     "build/memory-ci/*/users/memory/report.json", "require(serial == report)", "serial::inject()",
                     "commit " + "a483e7" + "112233"):
            with self.subTest(text=text):
                self.assertEqual(rules(text), [])
        # An IPv6 address with two-digit groups is an address, not a MAC.
        self.assertNotIn("mac-address", rules("fe80::" + ":".join(["aa", "bb", "cc", "dd", "ee", "ff"])))

    def test_public_and_documentation_addresses_pass(self):
        for text in (".".join(["8", "8", "8", "8"]), ".".join(["192", "0", "2", "1"]), "version 10.0.2"):
            with self.subTest(text=text):
                self.assertNotIn("private-ip", rules(text))


class Allowlist(unittest.TestCase):
    ENTRY = {"rule": "private-ip", "paths": ["tools/run_network_*.py"], "cidr": ".".join(["10", "203", "0", "0"]) + "/30",
             "reason": "Synthetic network namespace for the test."}

    def test_entry_is_scoped_by_path_and_cidr(self):
        self.assertEqual(rules(f"ip {PRIVATE}", "tools/run_network_dhcp.py", [self.ENTRY]), [])
        self.assertEqual(rules(f"ip {PRIVATE}", "docs/notes.md", [self.ENTRY]), ["private-ip"])
        other = ".".join(["10", "203", "0", "9"])
        self.assertEqual(rules(f"ip {other}", "tools/run_network_dhcp.py", [self.ENTRY]), ["private-ip"])

    def test_entries_need_a_reason_and_a_known_rule(self):
        for bad in ('[[allow]]\nrule = "home-path"\npaths = ["*"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = "docs/x.md"\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/**"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/x.md"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/30"\nreason = "r"\n',
                    '[[allow]]\nrule = "private-ip"\npaths = ["docs/x.md"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/16"\nreason = "r"\n','[[allow]]\nrule = "private-ip"\npaths = ["x"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/8"\n',
                    '[[allow]]\nrule = "nope"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "private-ip"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["x"]\nreason = "r"\nvalue = "v"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["?*/*"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/[a-z]*"]\nreason = "r"\n',
                    'cidr = "' + ".".join(["10", "0", "0", "0"]) + '/30"\n'):
            with self.subTest(bad=bad), tempfile.TemporaryDirectory() as tmp:
                (Path(tmp) / ".github").mkdir()
                (Path(tmp) / scan.ALLOWLIST).write_text(bad, encoding="utf-8")
                with self.assertRaises(ValueError):
                    scan.load_allowlist(Path(tmp))

    def test_a_glob_star_stays_inside_one_segment(self):
        entry = {"rule": "home-path", "paths": ["docs/*"], "reason": "r"}
        self.assertEqual(rules(f"{HOME}/x", "docs/a.md", [entry]), [])
        self.assertEqual(rules(f"{HOME}/x", "docs/deep/a.md", [entry]), ["home-path"])

    def test_allowlist_file_may_name_cidrs_but_nothing_else(self):
        self.assertEqual(rules(f'cidr = "{PRIVATE}/32"', scan.ALLOWLIST), [])
        self.assertEqual(rules(f"reason = \"seen at {HOME}\"", scan.ALLOWLIST), ["home-path"])
        self.assertEqual(rules(f"reason = \"seen at {PRIVATE}\"", scan.ALLOWLIST), ["private-ip"])
        self.assertEqual(rules(f"# {PRIVATE}", scan.ALLOWLIST), ["private-ip"])
        self.assertEqual(rules(f'cidr = "{PRIVATE}/32"  # also {PRIVATE}', scan.ALLOWLIST), ["private-ip"])

    def test_repository_allowlist_loads(self):
        self.assertTrue(all(entry["reason"] for entry in scan.load_allowlist(scan.ROOT)))


class Denylist(unittest.TestCase):
    def test_local_denylist_outside_the_repository(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "deny.txt"
            path.write_text("# comment\n  # zz-indented-comment\nzz-synthetic-host\n", encoding="utf-8")
            with mock.patch.dict(os.environ, {"PRIVACY_SCAN_DENYLIST": str(path)}):
                denylist = scan.load_denylist()
        self.assertEqual(rules("ping ZZ-Synthetic-Host.local", denylist=denylist), ["local-denylist"])
        self.assertEqual(rules("x # zz-indented-comment", denylist=denylist), [])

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
        self.assertEqual(lines, [("a.txt", 0, "a.txt"), ("a.txt", 2, f"new {MAC}"), ("b.txt", 0, "b.txt"),
                                 ("b.txt", 1, "one"), ("b.txt", 2, "two")])

    def test_a_moved_file_is_scanned_in_full(self):
        (self.repo / "evidence").mkdir()
        self.git("mv", "a.txt", "evidence/a.txt")
        self.git("commit", "-q", "-m", "move")
        lines = scan.added_lines("HEAD~1", "HEAD", self.repo)
        self.assertEqual(lines, [("evidence/a.txt", 0, "evidence/a.txt"), ("evidence/a.txt", 1, "keep"),
                                 ("evidence/a.txt", 2, f"old {HOME}")])
        self.assertEqual(scan.scan_line(*lines[2][::2], [], []), ["home-path"])

    def test_diff_text_cannot_forge_a_header(self):
        (self.repo / "a.txt").write_text("keep\n++ /dev/null\n" + f"later {HOME}\n", encoding="utf-8")
        self.git("commit", "-q", "-am", "forge")
        texts = [text for _, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)]
        self.assertIn(f"later {HOME}", texts)

    def test_binary_and_utf16_content_is_searched(self):
        (self.repo / "c.bin").write_bytes(b"\x00\x01" + HOME.encode())
        (self.repo / "d.txt").write_bytes(("x " + HOME).encode("utf-16"))
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "binary")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertEqual(found.count("home-path"), 2)

    def test_a_personal_value_in_a_path_is_found(self):
        name = "nic-" + "-".join(["08", "1b", "2c", "3d", "4e", "5f"]) + ".txt"
        (self.repo / name).write_text("x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "path")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertIn("mac-address", found)

    def run_main(self):
        out = io.StringIO()
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), \
                contextlib.redirect_stderr(io.StringIO()):
            code = scan.main(["--base", "HEAD~1", "--head", "HEAD"])
        return code, out.getvalue()

    def test_a_path_holding_a_value_is_withheld_from_the_report(self):
        mac = "-".join(["08", "1b", "2c", "3d", "4e", "5f"])
        (self.repo / f"nic-{mac}.txt").write_text("x\n", encoding="utf-8")
        (self.repo / "plain.txt").write_text(f"{HOME}/x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "path")
        code, out = self.run_main()
        self.assertEqual(code, 1)
        self.assertNotIn(mac, out)
        self.assertIn("<path withheld: it contains a finding>:0: mac-address", out)
        self.assertIn("plain.txt:1: home-path", out)

    def test_a_malformed_proposed_allowlist_fails_before_it_lands(self):
        (self.repo / ".github").mkdir()
        (self.repo / scan.ALLOWLIST).write_text('[[allow]]\nrule = "nope"\npaths = ["x"]\nreason = "r"\n',
                                                 encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "bad allowlist")
        self.assertEqual(self.run_main()[0], 1)

    def test_an_invalid_proposed_allowlist_never_prints_its_values(self):
        (self.repo / ".github").mkdir()
        host = ".".join(["10", "203", "0", "23"])
        base = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, check=True, capture_output=True,
                              text=True).stdout.strip()
        for bad in (f'[[allow]]\nrule = "private-ip"\npaths = ["x"]\ncidr = "{host}/24"\nreason = "r"\n',
                    f'[[allow]]\nrule = "{host}"\npaths = ["x"]\nreason = "r"\n',
                    f'[other]\ncidr = "{host}/32"\n'):
            with self.subTest(bad=bad):
                (self.repo / scan.ALLOWLIST).write_text(bad, encoding="utf-8")
                self.git("add", "-A")
                self.git("commit", "-q", "-m", "bad allowlist")
                out, err = io.StringIO(), io.StringIO()
                with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), \
                        contextlib.redirect_stderr(err):
                    code = scan.main(["--base", base, "--head", "HEAD"])
                self.assertEqual(code, 1)
                self.assertNotIn(host, out.getvalue() + err.getvalue())

    def test_a_file_turned_into_a_symlink_is_scanned(self):
        (self.repo / "a.txt").unlink()
        os.symlink(HOME + "/secret", self.repo / "a.txt")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "type change")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertIn("home-path", found)

    def test_a_submodule_gitlink_is_scanned_by_path_only(self):
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, check=True, capture_output=True,
                                text=True).stdout.strip()
        self.git("update-index", "--add", "--cacheinfo", f"160000,{commit},vendor/mod")
        self.git("commit", "-q", "-m", "submodule")
        self.assertEqual(scan.added_lines("HEAD~1", "HEAD", self.repo), [("vendor/mod", 0, "vendor/mod")])

    def test_the_allowlist_comes_from_the_base(self):
        """A change cannot widen the allowlist and use the new entry in the same diff."""
        (self.repo / ".github").mkdir()
        (self.repo / scan.ALLOWLIST).write_text(
            '[[allow]]\nrule = "home-path"\npaths = ["a.txt"]\nreason = "r"\n', encoding="utf-8")
        (self.repo / "a.txt").write_text(f"keep\nnew {HOME}/x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "widen and use")
        self.assertEqual(scan.load_allowlist(self.repo, "HEAD~1"), [])
        self.assertEqual(len(scan.load_allowlist(self.repo, "HEAD")), 1)
        with self.assertRaises(subprocess.CalledProcessError):
            scan.load_allowlist(self.repo, "no-such-commit")
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(scan.main(["--base", "HEAD~1", "--head", "HEAD"]), 1)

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
