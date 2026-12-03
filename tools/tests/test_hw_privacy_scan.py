"""Privacy scan for physical evidence (ADR-HW-PRIVACY-ISOLATION-20261202 part B); synthetic samples only.

Samples are assembled from parts so this file itself contains nothing the scanner would flag.
"""
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import hw_evidence

TOOL = Path(hw_evidence.__file__)


def j(*parts: str) -> str:
    return "".join(parts)


UUID = "-".join(["123e4567", "e89b", "12d3", "a456", "426614174000"])
SAMPLES = {
    "mac-address": "link " + ":".join(["02", "1a", "2b", "3c", "4d", "5e"]),
    "ipv4-address": "address " + ".".join(["192", "168", "1", "23"]),
    "ipv6-address": "address " + "fe80::" + "1ff:fe23:4567:890a",
    "uuid": "id " + UUID,
    "home-path": "log in /" + "home/" + "alice" + "/projects",
    "serial-number": j("Serial", " Number: ", "ABC123XYZ"),
    "hostname": j("hostname=", "workbench"),
    "username": j("username: ", "alice"),
    "network-credential": "ssid=" + "HomeNet",
    "tpm-identity": j("ekpub=", "AABBCCDD"),
    "private-key": "-----BEGIN " + "OPENSSH PRIVATE KEY-----",
    "credential": "token=" + "A" * 20,
    "binary-dump": "ab" * 70,
}
BENIGN = (
    "address 10.0.2.15", "loopback 127.0.0.1", "doc 203.0.113.9", "mask 255.255.255.0", "v 1.90.0",
    "link " + ":".join(["52", "54", "00", "12", "34", "56"]), "id 00000000-0000-0000-0000-000000000000",
    "esp C12A7328-F81F-11D2-BA4B-00A0C93EC93B", "loop ::1", "time 12:30:45",
    "HWINV:PCI:0000:00:1f.3:8086:a0e8:0c:03:30:00", "sha " + "ab" * 32,
    "serial log: raw", '"serial_log": {"path": "x"}', '"serial": {', "serial=<redacted>", "hostname: <host>",
    "home /home/<user>/x", "see std::mem::swap", "time 12:30", "the serial port is COM1",
    # Calibrated against existing QEMU evidence: project-synthetic identifiers, code, versions and mode strings.
    "serial=NOS-SYSTEM-TEST", "mac=02:00:00:00:00:07", "dst ff:ff:ff:ff:ff:ff", "serial: PASS",
    "serial = out.decode(x)", "hostname = socket.gethostname()", "kernel 6.18.54.1-generic",
    "mode 640:480:32:65:640:6553:0:0", '"cgroup": "0::/user.slice"', "out = Path.home() / x",
)
PHYSICAL_ONLY = {"uuid", "binary-dump"}
MAC_NAME = "-".join(["02", "1a", "2b", "3c", "4d", "5e"])  # a public-tier hit inside a file name


def rules(text: str) -> set[str]:
    return {rule for _, rule in hw_evidence.scan_text(text)}


class ScanTextTests(unittest.TestCase):
    def test_every_excluded_class_is_detected(self):
        for rule, sample in SAMPLES.items():
            with self.subTest(rule=rule):
                self.assertIn(rule, rules(sample))

    def test_call_exclusion_does_not_backtrack(self):
        started = time.monotonic()
        self.assertEqual(hw_evidence.scan_text(j("serial=", "G" * 100000, "(")), [])
        self.assertLess(time.monotonic() - started, 1.0)

    def test_windows_mdns_home_and_token_forms(self):
        self.assertIn("home-path", rules("C:\\" + "Users\\" + "alice\\x"))
        self.assertIn("hostname", rules("host " + "workbench" + ".lo" + "cal"))
        self.assertIn("home-path", rules("see ~" + "/" + "projects"))
        self.assertIn("credential", rules("x " + "gh" + "p_" + "a" * 36))

    def test_benign_and_placeholder_text_passes(self):
        for text in BENIGN:
            with self.subTest(text=text):
                self.assertEqual(hw_evidence.scan_text(text), [])

    def test_public_tier_omits_physical_rules(self):
        for rule, sample in SAMPLES.items():
            with self.subTest(rule=rule):
                found = {r for _, r in hw_evidence.scan_text(sample, physical=False)}
                self.assertEqual(rule in found, rule not in PHYSICAL_ONLY)
        self.assertEqual({r[0] for r in hw_evidence.PRIVACY_RULES if r[1] == "physical"}, PHYSICAL_ONLY)

    def test_ipv4_zero_and_broadcast_octets_allow_only_masks(self):
        for octets in (["255", "1", "2", "3"], ["0", "1", "2", "3"], ["255", "0", "255", "0"]):
            with self.subTest(octets=octets):
                self.assertIn("ipv4-address", rules("addr " + ".".join(octets)))
        for octets in (["0", "0", "0", "0"], ["255"] * 4, ["255", "255", "252", "0"], ["255", "128", "0", "0"]):
            with self.subTest(octets=octets):
                self.assertNotIn("ipv4-address", rules("mask " + ".".join(octets)))

    def test_findings_name_line_and_rule_only(self):
        self.assertEqual(hw_evidence.scan_text("clean\n" + SAMPLES["serial-number"]), [(2, "serial-number")])


class ScanBytesTests(unittest.TestCase):
    def test_output_never_echoes_the_value(self):
        for rule, sample in SAMPLES.items():
            value = sample.split()[-1]
            with self.subTest(rule=rule):
                problems = hw_evidence.scan_bytes("evidence/x.txt", sample.encode())
                self.assertTrue(problems)
                self.assertFalse(any(value in problem for problem in problems))

    def test_non_text_is_denied(self):
        self.assertEqual(hw_evidence.scan_bytes("a.png", b"\x89PNG\xff\xfe"), ["a.png: not UTF-8 text (default deny)"])
        self.assertEqual(hw_evidence.scan_bytes("a.txt", b"ok\x00ok"), ["a.txt: contains NUL bytes (default deny)"])
        self.assertEqual(hw_evidence.scan_bytes("a.png", b"\x89PNG\xff\xfe", physical=False), [])

    def test_file_name_is_scanned(self):
        self.assertEqual(hw_evidence.scan_bytes(f"evidence/{UUID}.txt", b"ok"), ["<redacted-name>: file name: uuid"])

    def test_sensitive_file_name_is_never_echoed(self):
        problems = hw_evidence.scan_bytes(f"evidence/{MAC_NAME}.txt", (SAMPLES["ipv4-address"] + "\n").encode())
        self.assertEqual(problems, ["<redacted-name>: file name: mac-address", "<redacted-name>:1: ipv4-address"])
        self.assertEqual(hw_evidence.scan_bytes(f"{MAC_NAME}.png", b"\xff"),
                         ["<redacted-name>: file name: mac-address", "<redacted-name>: not UTF-8 text (default deny)"])


class ScanFilesTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.dir = self.root / "docs" / "verification" / "hw-x"
        self.dir.mkdir(parents=True)

    def test_clean_directory(self):
        (self.dir / "README.md").write_text("Sanitised transcript; counts and pass or fail only.\n")
        self.assertEqual(hw_evidence.scan_files(self.root, self.dir), [])

    def test_leak_is_reported_with_path_line_and_rule(self):
        (self.dir / "log.txt").write_text("ok\n" + SAMPLES["ipv4-address"] + "\n")
        self.assertEqual(hw_evidence.scan_files(self.root, self.dir),
                         ["docs/verification/hw-x/log.txt:2: ipv4-address"])

    def test_symlink_and_binary_are_denied(self):
        (self.dir / "photo.jpg").write_bytes(b"\xff\xd8\xff")
        try:
            (self.dir / "link.txt").symlink_to(self.dir / "photo.jpg")
        except OSError as error:
            self.skipTest(f"symlinks unavailable: {error}")
        problems = "\n".join(hw_evidence.scan_files(self.root, self.dir))
        self.assertIn("photo.jpg: not UTF-8 text", problems)
        self.assertIn("link.txt: symlink", problems)

    def test_file_count_is_bounded(self):
        for index in range(hw_evidence.PRIVACY_MAX_FILES + 1):
            (self.dir / f"f{index:03}.txt").write_text("ok\n")
        self.assertIn("more than", hw_evidence.scan_files(self.root, self.dir)[-1])
        self.assertEqual(hw_evidence.scan_files(self.dir, self.dir)[-1],
                         f"<root>: more than {hw_evidence.PRIVACY_MAX_FILES} files")

    def test_symlinked_directory_is_denied_not_followed(self):
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "leak.txt").write_text(SAMPLES["home-path"] + "\n")
        try:
            (self.dir / "linked").symlink_to(outside, target_is_directory=True)
        except OSError as error:
            self.skipTest(f"symlinks unavailable: {error}")
        self.assertEqual(hw_evidence.scan_files(self.root, self.dir),
                         ["docs/verification/hw-x/linked: symlink or aliased path (default deny)"])

    def test_sensitive_names_in_symlink_and_size_messages_are_redacted(self):
        (self.dir / f"{MAC_NAME}.txt").write_bytes(b"x" * (hw_evidence.MAX_LOG + 1))
        try:
            (self.dir / f"{MAC_NAME}.lnk").symlink_to(self.dir / "README.md")
        except OSError as error:
            self.skipTest(f"symlinks unavailable: {error}")
        problems = hw_evidence.scan_files(self.root, self.dir)
        self.assertEqual(len(problems), 2)
        self.assertTrue(all(problem.startswith("<redacted-name>: ") for problem in problems))
        self.assertFalse(any(MAC_NAME in problem for problem in problems))

    def test_special_file_is_denied_without_opening(self):
        if not hasattr(os, "mkfifo"):
            self.skipTest("FIFOs unavailable")
        os.mkfifo(self.dir / f"{MAC_NAME}.fifo")  # opening it for reading would block the scan
        self.assertEqual(hw_evidence.scan_files(self.root, self.dir),
                         ["<redacted-name>: special file (default deny)"])

    def test_not_a_directory_is_rejected(self):
        (self.dir / "a.txt").write_text("ok\n")
        with self.assertRaisesRegex(hw_evidence.EvidenceError, "not a directory"):
            hw_evidence.scan_files(self.root, self.dir / "a.txt")

    def test_record_validation_runs_the_scan_first(self):
        (self.dir / "hw-evidence.json").write_text("{}")
        (self.dir / "notes.txt").write_text(SAMPLES["home-path"])
        with self.assertRaisesRegex(hw_evidence.EvidenceError, "privacy scan rejected the record directory"):
            hw_evidence.validate_record("docs/verification/hw-x/hw-evidence.json", self.root)
        (self.dir / "notes.txt").write_text("clean\n")
        with self.assertRaises((hw_evidence.EvidenceError, OSError)) as caught:
            hw_evidence.validate_record("docs/verification/hw-x/hw-evidence.json", self.root)
        self.assertNotIn("privacy scan", str(caught.exception))


class ScanDiffTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.old = self.root / "docs" / "verification" / "old" / "README.md"
        self.old.parent.mkdir(parents=True)
        self.old.write_text("legacy " + SAMPLES["ipv4-address"] + "\nkeep\n")
        self.git("init", "-q")
        self.commit("base")

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.root), "-c", "user.name=t", "-c", "user.email=t@example.test",
                        "-c", "commit.gpgsign=false", *args], check=True, capture_output=True)

    def commit(self, message):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def scan(self, *paths, physical=False):
        return hw_evidence.scan_diff(self.root, "HEAD~1", tuple(paths) or hw_evidence.PRIVACY_DIFF_PATHS, physical)

    def test_existing_leak_and_removal_are_ignored(self):
        self.old.write_text("keep\nclean addition\n")
        self.commit("sanitise")
        self.assertEqual(self.scan(), [])

    def test_added_leak_is_reported_with_its_line(self):
        self.old.write_text("legacy " + SAMPLES["ipv4-address"] + "\nkeep\n" + SAMPLES["serial-number"] + "\n")
        self.commit("add")
        self.assertEqual(self.scan(), ["docs/verification/old/README.md:3: serial-number"])

    def test_new_file_name_and_binary_are_checked(self):
        new = self.root / "docs" / "drivers"
        new.mkdir(parents=True)
        (new / f"x-{UUID}.md").write_text("ok\n")
        (new / "photo.jpg").write_bytes(b"\xff\xd8\xff\x00")
        self.commit("add")
        self.assertEqual(self.scan(), [])  # public tier: neither rule applies
        problems = "\n".join(self.scan(physical=True))
        self.assertIn("file name: uuid", problems)
        self.assertIn("binary file changed", problems)

    def test_added_line_starting_with_plus_plus_is_scanned(self):
        self.old.write_text("legacy " + SAMPLES["ipv4-address"] + "\nkeep\n++ " + SAMPLES["serial-number"] + "\n")
        self.commit("add")
        self.assertEqual(self.scan(), ["docs/verification/old/README.md:3: serial-number"])

    def test_rename_only_destination_name_is_scanned(self):
        self.git("mv", "docs/verification/old/README.md", f"docs/verification/old/{MAC_NAME}.md")
        self.commit("rename")
        self.assertEqual(self.scan(), ["<redacted-name>: file name: mac-address"])

    def test_type_change_to_symlink_is_scanned(self):
        self.old.unlink()
        self.old.symlink_to(SAMPLES["credential"])
        self.commit("retype")
        self.assertTrue(any(problem.endswith("credential") for problem in self.scan()))

    def test_git_quoted_file_name_is_decoded_and_redacted(self):
        (self.old.parent / j('token="', "A" * 20, '".md')).write_text("x\n")
        self.commit("add")
        problems = self.scan()
        self.assertIn("<redacted-name>: file name: credential", problems)
        self.assertFalse(any("A" * 20 in problem for problem in problems))

    def test_physical_rejects_nul_bytes_git_shows_as_text(self):
        self.old.write_bytes(self.old.read_bytes() + b"x" * 8200 + b"\n" + b"a\x00b\n")
        self.commit("add")
        self.assertTrue(any(problem.endswith("NUL byte (default deny)") for problem in self.scan(physical=True)))

    def test_binary_only_destination_name_is_scanned(self):
        (self.old.parent / f"{MAC_NAME}.jpg").write_bytes(b"\xff\xd8\x00")
        self.commit("add")
        self.assertEqual(self.scan(), ["<redacted-name>: file name: mac-address"])
        self.assertEqual(self.scan(physical=True), ["<redacted-name>: file name: mac-address",
                                                    "<redacted-name>: binary file changed (default deny)"])

    def test_diff_unset_text_is_scanned_blob_wise_in_the_public_tier(self):
        logs = self.root / "docs" / "verification" / "logs"
        logs.mkdir()
        (logs / ".gitattributes").write_text("*.log -diff\n*.gz -diff\n")
        (logs / "run.log").write_text("legacy " + SAMPLES["ipv4-address"] + "\nkeep\n")
        self.commit("logs")
        (logs / "run.log").write_text("keep\nclean\n" + SAMPLES["home-path"] + "\n")
        (logs / "dump.gz").write_bytes(gzip.compress(b"clean\n", mtime=0) + b"\xff" + SAMPLES["home-path"].encode())
        self.commit("change")
        # The existing leak is removed and not reported; the added line is, although git shows "Binary files".
        # Bytes that are not text stay silent in the public tier (privacy_diff_scan.py covers them in CI).
        self.assertEqual(self.scan(), ["docs/verification/logs/run.log:3: home-path"])
        physical = self.scan(physical=True)
        self.assertIn("docs/verification/logs/run.log: binary file changed (default deny)", physical)
        self.assertIn("docs/verification/logs/dump.gz: binary file changed (default deny)", physical)

    def test_stray_invalid_byte_cannot_hide_an_added_leak(self):
        logs = self.root / "docs" / "verification" / "logs"
        logs.mkdir()
        (logs / ".gitattributes").write_text("*.log -diff\n*.bin -diff\n")
        (logs / "run.log").write_text("keep\n")
        self.commit("logs")
        (logs / "run.log").write_bytes(b"keep\n" + SAMPLES["home-path"].encode() + b"\n\xff stray byte\n")
        leak = b"\n" + SAMPLES["home-path"].encode() + b"\n"
        # Compressed and image signatures stay skipped, even on a text tail (privacy_diff_scan.py covers them).
        signatures = {"gz": b"\x1f\x8b", "zip": b"PK\x03\x04", "xz": b"\xfd7zXZ\x00", "zst": b"\x28\xb5\x2f\xfd",
                      "png": b"\x89PNG\r\n\x1a\n", "jpg": b"\xff\xd8\xff\xe0", "webp": b"RIFF\x00\x00\x00\x00WEBP"}
        for name, head in signatures.items():
            (logs / f"{name}.bin").write_bytes(head + leak)
        (logs / "other.bin").write_bytes(b"\x7fELF\x00" + leak)
        self.commit("change")
        self.assertEqual(self.scan(), ["docs/verification/logs/other.bin:2: home-path",
                                       "docs/verification/logs/run.log:2: home-path"])

    def test_renamed_diff_unset_file_reports_only_its_added_lines(self):
        logs = self.root / "docs" / "verification" / "logs"
        logs.mkdir()
        (logs / ".gitattributes").write_text("*.log -diff\n")
        lines = [SAMPLES["home-path"]] + [f"line {index} of a retained capture" for index in range(16)]
        (logs / "old.log").write_text("\n".join(lines) + "\n")
        self.commit("logs")
        self.git("config", "diff.renames", "false")  # the scan must not depend on this setting
        (logs / "old.log").unlink()
        (logs / "new.log").write_text("\n".join(lines[:-1]) + "\n")  # about 94 % similar: a removed line only
        self.commit("rename")
        self.assertEqual(self.scan(), [])
        (logs / "new.log").write_text("\n".join(lines[:-1]) + "\n" + SAMPLES["serial-number"] + "\n")
        self.commit("add")
        self.assertEqual(self.scan(), ["docs/verification/logs/new.log:17: serial-number"])

    def test_textconv_driver_cannot_hide_added_text(self):
        (self.old.parent / ".gitattributes").write_text("*.md diff=hide\n")
        self.git("config", "diff.hide.textconv", "true")  # prints nothing, so a text-converted diff is empty
        self.commit("attributes")
        self.old.write_text(self.old.read_text() + SAMPLES["serial-number"] + "\n")
        self.commit("add")
        self.assertEqual(self.scan(), ["docs/verification/old/README.md:3: serial-number"])

    def test_physical_rejects_non_utf8_added_lines(self):
        self.old.write_bytes(self.old.read_bytes() + b"caf\xe9 latin-1\n")
        self.commit("add")
        self.assertEqual(self.scan(), [])
        self.assertEqual(self.scan(physical=True), ["docs/verification/old/README.md:3: not UTF-8 text (default deny)"])

    def test_paths_outside_the_pathspecs_are_ignored(self):
        other = self.root / "tools"
        other.mkdir()
        (other / "x.txt").write_text(SAMPLES["home-path"] + "\n")
        self.commit("add")
        self.assertEqual(self.scan(), [])
        self.assertEqual(self.scan("tools"), ["tools/x.txt:1: home-path"])

    def test_unsafe_revision_and_failure_are_rejected(self):
        with self.assertRaisesRegex(hw_evidence.EvidenceError, "unsafe revision"):
            hw_evidence.scan_diff(self.root, "--output=x")
        with self.assertRaisesRegex(hw_evidence.EvidenceError, "failed"):
            hw_evidence.scan_diff(self.root, "does-not-exist")


class CommandLineTests(unittest.TestCase):
    def run_tool(self, *args):
        return subprocess.run([sys.executable, "-B", str(TOOL), *args], capture_output=True, text=True, check=False)

    def test_scan_exit_codes_and_no_echo(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            (directory / "a.txt").write_text("ok\n")
            clean = self.run_tool("--scan", temp)
            self.assertEqual((clean.returncode, json.loads(clean.stdout)["findings"]), (0, 0))
            (directory / "a.txt").write_text(SAMPLES["credential"] + "\n")
            dirty = self.run_tool("--scan", temp)
            self.assertEqual(dirty.returncode, 1)
            self.assertIn("a.txt:1: credential", dirty.stderr)
            self.assertNotIn("A" * 20, dirty.stderr + dirty.stdout)
            self.assertNotIn(temp, dirty.stderr + dirty.stdout)

    def test_scan_requires_a_directory(self):
        with tempfile.TemporaryDirectory() as temp:
            regular = Path(temp) / "a.txt"
            regular.write_text(SAMPLES["credential"] + "\n")
            for target in (regular, Path(temp) / "missing"):
                with self.subTest(target=target.name):
                    result = self.run_tool("--scan", str(target))
                    self.assertEqual(result.returncode, 1)
                    self.assertIn("--scan argument 1 is not a directory", result.stderr)
                    self.assertNotIn("findings", result.stdout)
                    self.assertNotIn(temp, result.stderr + result.stdout)

    def test_a_mode_is_required(self):
        self.assertEqual(self.run_tool().returncode, 2)


if __name__ == "__main__":
    unittest.main()
