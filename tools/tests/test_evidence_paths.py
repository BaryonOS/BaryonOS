"""Tests for tools/evidence_paths.py (#713).

Every account name, path and address below is synthetic and assembled at run time,
so this file itself never contains a literal that looks like personal data
(owner decision of 2 December 2026).
"""

import contextlib
import hashlib
import io
import json
import os
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path


TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import evidence_paths as ep  # noqa: E402
import privacy_diff_scan as scan  # noqa: E402

S = "/"
USER = "zq" + "synth"
OTHER = "qx" + "person"
LINUX_HOME = S + "home" + S + USER
LINUX_ROOT = LINUX_HOME + "/src/BaryonOS"
WIN_HOME = "C:" + "\\" + "Users" + "\\" + "Zq" + "Synth"
WIN_ROOT = WIN_HOME + "\\" + "Documents\\BaryonOS"
MAC_HOME = S + "Users" + S + USER
WSL_OTHER = "/mnt/c/" + "Users" + S + OTHER
SLIRP = ".".join(["10", "0", "2", "15"])
QEMU_MAC = ":".join(["52", "54", "00", "12", "34", "56"])


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def leaks(text: str) -> list[str]:
    """Privacy findings of the CI scan for every line of published text."""
    return [rule for line in text.splitlines() for rule in scan.scan_line("docs/x.json", line, [], [])]


class TextScrub(unittest.TestCase):
    def linux(self, **extra):
        return ep.Scrubber(root=LINUX_ROOT, build=LINUX_ROOT + "/build", target=LINUX_ROOT + "/target",
                           home=LINUX_HOME, **extra)

    def test_linux_checkout_build_and_home(self):
        text = f"{LINUX_ROOT}/build/run/system-normal-ab {LINUX_HOME}/.cargo/bin/cargo {LINUX_ROOT}/target/x"
        out = self.linux().text(text)
        self.assertEqual(out, "<repo>/build/run/system-normal-ab <home>/.cargo/bin/cargo <repo>/target/x")
        self.assertEqual(leaks(out), [])

    def test_build_and_target_outside_the_checkout(self):
        scratch = S + "mnt" + S + "scratch" + S + "nos-build"
        scrubber = ep.Scrubber(root=LINUX_ROOT, build=scratch, target=LINUX_HOME + "/tgt", home=LINUX_HOME)
        out = scrubber.text(f"{scratch}/run/a {LINUX_HOME}/tgt/debug {LINUX_HOME}/other")
        self.assertEqual(out, "<build>/run/a <target>/debug <home>/other")

    def test_root_prefix_must_end_at_a_path_boundary(self):
        out = self.linux().text(f"{LINUX_ROOT}2/file {LINUX_ROOT}.bak {LINUX_ROOT}")
        self.assertEqual(out, "<home>/src/BaryonOS2/file <home>/src/BaryonOS.bak <repo>")

    def test_windows_raw_json_escaped_and_forward_slash_spellings(self):
        scrubber = ep.Scrubber(root=WIN_ROOT, build=WIN_ROOT + "\\build", home=WIN_HOME)
        raw = WIN_ROOT + "\\build\\run\\x"
        text = " ".join([raw, json.dumps(raw), raw.replace("\\", "/"), raw.lower(), WIN_HOME + "\\AppData"])
        out = scrubber.text(text)
        self.assertNotIn(USER.lower(), out.lower())
        self.assertIn("<repo>\\build\\run\\x", out)
        self.assertIn("<repo>\\\\build\\\\run\\\\x", out)
        self.assertIn("<repo>/build/run/x", out)
        self.assertIn("<home>\\AppData", out)
        self.assertEqual(leaks(out), [])

    def test_other_accounts_wsl_and_macos_become_user(self):
        text = (f"{S}home{S}{OTHER}/w {WSL_OTHER}/x {MAC_HOME}/Library "
                f"{json.dumps('C:' + chr(92) + 'Users' + chr(92) + OTHER)}")
        out = self.linux().text(text)
        self.assertNotIn(OTHER, out)
        self.assertNotIn(USER, out)
        self.assertEqual(leaks(out), [])

    def test_generic_ci_homes_and_test_data_are_left_alone(self):
        text = f"/home/runner/work /home/claude/x {SLIRP} {QEMU_MAC} {'a' * 64}"
        self.assertEqual(self.linux().text(text), text)

    def test_ci_checkout_is_still_made_relative(self):
        ci_root = "/home/runner/work/BaryonOS/BaryonOS"
        scrubber = ep.Scrubber(root=ci_root, build=ci_root + "/build", home="/home/runner")
        self.assertEqual(scrubber.text(ci_root + "/build/run/x"), "<repo>/build/run/x")

    def test_idempotent(self):
        scrubber = self.linux()
        once = scrubber.text(f"{LINUX_ROOT}/a {S}home{S}{OTHER} {MAC_HOME}")
        self.assertEqual(scrubber.text(once), once)

    def test_local_denylist_literal(self):
        host = "zq" + "-desk" + "top-7"
        out = self.linux(denylist=[host]).text(f"qemu on {host.upper()} ok")
        self.assertEqual(out, "qemu on <redacted> ok")

    def test_binary_is_unchanged(self):
        scrubber = self.linux()
        for blob in (b"\xff\xfe" + LINUX_ROOT.encode("utf-16-le"), b"\x00" + LINUX_ROOT.encode()):
            self.assertIs(scrubber.data(blob), blob)

    def test_root_home_and_slash_home_are_never_tokens_for_everything(self):
        scrubber = ep.Scrubber(root=LINUX_ROOT, home="/")
        self.assertEqual(scrubber.text("/usr/share/OVMF"), "/usr/share/OVMF")


class ArchiveScrub(unittest.TestCase):
    def setUp(self):
        self.scrubber = ep.Scrubber(root=LINUX_ROOT, build=LINUX_ROOT + "/build", home=LINUX_HOME)

    def test_hash_references_are_rebound_and_no_raw_hash_is_published(self):
        result = (json.dumps({"run_directory": LINUX_ROOT + "/build/run/x", "passed": True}) + "\n").encode()
        serial = b"M1:PASS\n"
        capture = json.dumps({"files": {"result.json": sha(result), "serial.txt": sha(serial)}}).encode()
        sums = f"{sha(capture)}  capture.json\n{sha(result)}  result.json\n".encode()
        out = ep.scrub_archive({"result.json": result, "serial.txt": serial, "capture.json": capture,
                                "SUMS": sums}, self.scrubber)
        published = out.files
        self.assertEqual(out.changed, ["SUMS", "capture.json", "result.json"])
        self.assertEqual(published["serial.txt"], serial)
        files = json.loads(published["capture.json"])["files"]
        self.assertEqual(files["result.json"], sha(published["result.json"]))
        self.assertEqual(files["serial.txt"], sha(serial))
        self.assertEqual(published["SUMS"].decode().split()[0], sha(published["capture.json"]))
        everything = b"".join(published.values()).decode()
        for raw in (sha(result), sha(capture)):
            self.assertNotIn(raw, everything)
        self.assertNotIn(USER, everything)
        self.assertGreaterEqual(out.rebound, 3)

    def test_unchanged_archive_is_returned_as_is(self):
        files = {"a.txt": b"M1:PASS\n", "b.json": json.dumps({"sha": sha(b"M1:PASS\n")}).encode()}
        out = ep.scrub_archive(files, self.scrubber)
        self.assertEqual(out.files, files)
        self.assertEqual((out.changed, out.rebound), ([], 0))


class TreeAndCli(unittest.TestCase):
    def test_scrub_tree_in_place_keeps_mode_and_ignores_symlinks(self):
        scrubber = ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            outside = base / "outside.txt"
            outside.write_text(LINUX_HOME + "\n")
            tree = base / "evidence"
            (tree / "0-normal").mkdir(parents=True)
            report = tree / "0-normal" / "result.json"
            report.write_text(json.dumps({"run_directory": LINUX_ROOT + "/build/run/a"}))
            os.chmod(report, 0o640)
            (tree / "link.txt").symlink_to(outside)
            result = ep.scrub_tree(tree, scrubber)
            self.assertEqual(result.changed, ["0-normal/result.json"])
            self.assertEqual(json.loads(report.read_text())["run_directory"], "<repo>/build/run/a")
            self.assertEqual(report.stat().st_mode & 0o777, 0o640)
            self.assertEqual(outside.read_text(), LINUX_HOME + "\n")
            with self.assertRaises(ValueError):
                ep.scrub_tree(tree / "link.txt", scrubber)

    def test_check_reports_the_file_but_never_the_value(self):
        with tempfile.TemporaryDirectory() as tmp, \
                unittest.mock.patch.object(ep.Scrubber, "for_host",
                                  return_value=ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)):
            path = Path(tmp) / "r.json"
            path.write_text(LINUX_ROOT + "/build")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                status = ep.main(["check", str(path)])
            self.assertEqual(status, 1)
            self.assertNotIn(USER, output.getvalue())
            path.write_text("<repo>/build")
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(ep.main(["check", str(path)]), 0)

    def test_filter_for_logs_sent_to_an_ai_context(self):
        with unittest.mock.patch.object(ep.Scrubber, "for_host",
                               return_value=ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)), \
                unittest.mock.patch("sys.stdin", io.StringIO(f"error in {LINUX_ROOT}/tools/run.py\n")):
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                self.assertEqual(ep.main(["filter"]), 0)
        self.assertEqual(output.getvalue(), "error in <repo>/tools/run.py\n")

    def test_for_host_uses_the_real_checkout(self):
        with unittest.mock.patch.dict(os.environ, {"HOME": LINUX_HOME}, clear=False):
            os.environ.pop("USERPROFILE", None)
            os.environ.pop("PRIVACY_SCAN_DENYLIST", None)
            scrubber = ep.Scrubber.for_host()
        self.assertEqual(scrubber.text(str(ep.ROOT / "build")), "<repo>/build")
        self.assertEqual(scrubber.text(LINUX_HOME + "/x"), "<home>/x")


class Adoption(unittest.TestCase):
    def test_every_capture_tool_publishes_through_the_scrubber(self):
        tools = sorted(TOOLS.glob("capture_*.py"))
        self.assertGreaterEqual(len(tools), 10)
        for path in tools + [TOOLS / "run_secure_boot.py"]:
            with self.subTest(tool=path.name):
                self.assertIn("from evidence_paths import", path.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
