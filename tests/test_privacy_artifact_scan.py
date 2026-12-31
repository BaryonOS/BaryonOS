"""Negative regression tests for the pre-upload privacy scan (CI-PRIV-4).

The fixtures reproduce the incident shape (an object file with an embedded home path and a generated
PKCS#8 DER private key) and drive the real composite-action step. No network, no uploads. Private-looking
literals are assembled at run time so this file itself passes the diff privacy scan.
"""

import contextlib
import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
import zipfile
from pathlib import Path
from unittest import mock

import yaml

ROOT = Path(__file__).resolve().parents[1]
SCANNER = ROOT / "tools/privacy_artifact_scan.py"
ACTION = ROOT / ".github/actions/preserve-evidence/action.yml"
NAME = "fixture" + "person"  # a synthetic profile name
PERSONAL = "/" + "home/" + NAME + "/x/kernel.rs"
BUILDER_HOME = "/" + "home" + "/" + "ci-builder"  # a self-hosted-style runner home


def private_key_der() -> bytes:
    """A PKCS#8 DER private key: generated when `cryptography` is installed, else a fixed Ed25519 one."""
    try:
        from cryptography.hazmat.primitives import serialization
        from cryptography.hazmat.primitives.asymmetric import ec
    except ImportError:
        return bytes.fromhex("302e020100300506032b657004220420") + bytes(range(1, 33))
    return ec.generate_private_key(ec.SECP256R1()).private_bytes(
        serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())


def incident(directory: Path) -> bytes:
    """The leaked evidence: a `.o`-like binary with a home path, and key.der."""
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "main.o").write_bytes(b"\x7fELF\x02\x01\x01\x00" + b"\x00" * 40 + PERSONAL.encode() + b"\x00\x01\x02")
    key = private_key_der()
    (directory / "key.der").write_bytes(key)
    return key


def scan(*arguments, cwd=ROOT):
    return subprocess.run([sys.executable, "-B", str(SCANNER), *map(str, arguments)], cwd=cwd,
                          capture_output=True, text=True, check=False)


class ScannerTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="privacy-artifact-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def assert_withheld(self, result, *values):
        for value in values:
            self.assertNotIn(value, result.stdout + result.stderr)

    def test_incident_directory_fails_without_echoing_values(self):
        key = incident(self.root / "evidence")
        result = scan(self.root / "evidence")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertRegex(result.stdout, r"(?m)main\.o: home-path$")
        self.assertRegex(result.stdout, r"(?m)key\.der: der-private-key$")
        self.assertRegex(result.stdout, r"(?m)key\.der: key-file-name$")
        self.assert_withheld(result, NAME, key.hex(), key[-16:].decode("latin-1"))

    def test_der_key_is_found_under_an_innocent_name_and_inside_a_zip(self):
        key = private_key_der()
        (self.root / "blob.bin").write_bytes(key)
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w") as archive:
            archive.writestr("inner/log.txt", "built in " + PERSONAL + "\n")
        (self.root / "bundle.zip").write_bytes(buffer.getvalue())
        result = scan(self.root)
        self.assertEqual(result.returncode, 1)
        self.assertRegex(result.stdout, r"(?m)blob\.bin: der-private-key$")
        self.assertRegex(result.stdout, r"(?m)bundle\.zip!/inner/log\.txt: home-path$")
        self.assert_withheld(result, NAME)

    def test_pem_key_utf16_paths_and_key_names_fail(self):
        (self.root / "a.log").write_text("-----BEGIN " + "PRIVATE KEY-----\nAAAA\n")
        (self.root / "b.bin").write_bytes(b"\x00\x00" + PERSONAL.encode("utf-16-le") + b"\x00\x00")
        (self.root / ".env.local").write_text("X=1\n")
        (self.root / "user.txt").write_text("C:\\" + "Users\\" + NAME + "\\AppData\n")
        result = scan(self.root)
        self.assertEqual(result.returncode, 1)
        for line in ("a.log: key-material", "b.bin: home-path", ".env.local: key-file-name",
                     "user.txt: windows-user-path"):
            self.assertIn(line, result.stdout)
        self.assert_withheld(result, NAME)

    def test_large_member_keeps_each_rule_and_withholds_matched_values(self):
        # The small and padded members have identical findings. No rule may miss a match inside the payload.
        body = "\n".join([PERSONAL, "C:\\" + "Users\\" + NAME + "\\x", "/Us" + "ers/" + NAME,
                          "mac=3c:22:fb" + ":4e:91:07", "peer 192." + "168." + "1.40",
                          "serial" + ": WD-WX81A73K9C2P", "-----BEGIN " + "PRIVATE KEY-----"])
        path = self.root / "sample.zip"
        for padding in (0, 1024 * 1024):
            with self.subTest(padding=padding):
                with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
                    bundle.writestr("log", "\x00" * padding + body + "\x00" * padding)
                result = scan(self.root)
                self.assertEqual(result.returncode, 1)
                self.assert_withheld(result, NAME, "4e:91:07", "1.40", "73K9C2P")
                lines = [line.split("!/log: ")[1] for line in result.stdout.splitlines() if "!/log: " in line]
                self.assertEqual(lines, ["home-path", "key-material", "mac-address (report-only)",
                                         "macos-user-path", "private-ip (report-only)",
                                         "serial-field (report-only)", "windows-user-path"])

    @unittest.skipUnless(sys.platform == "linux", "only Linux uses worker processes")
    def test_failed_rule_worker_blocks_an_otherwise_clean_upload(self):
        with mock.patch.object(sys, "path", [str(SCANNER.parent), *sys.path]):
            import privacy_artifact_scan
        log = self.root / "large.log"
        log.write_bytes(b"Z" * (2 * 1024 * 1024))
        output = io.StringIO()
        with (mock.patch.object(os, "process_cpu_count", return_value=4, create=True),
              mock.patch("concurrent.futures.ProcessPoolExecutor.submit") as submit,
              contextlib.redirect_stderr(output), contextlib.redirect_stdout(output)):
            submit.return_value.result.side_effect = RuntimeError(NAME)
            self.assertEqual(privacy_artifact_scan.main([str(log)]), 1)
        self.assertIn("RuntimeError", output.getvalue())
        self.assertNotIn(NAME, output.getvalue())

    def test_clean_and_runner_home_evidence_passes(self):
        clean = self.root / "clean"
        clean.mkdir()
        (clean / "serial.txt").write_text("BOOT OK\nkernel 0.1.0 marker=33\n")
        runner = self.root / "runner-only"
        runner.mkdir()
        (runner / "report.json").write_text('{"cwd": "/home/runner/work/BaryonOS/BaryonOS/build"}\n')
        (runner / "main.o").write_bytes(b"\x7fELF\x00/home/runner/.cargo/registry/src/x.rs\x00/home/runner\x00tail")
        for directory in (clean, runner):
            with self.subTest(directory=directory.name):
                result = scan(directory)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        # A self-hosted runner home given by the action is not private either; elsewhere it still is.
        other = self.root / "other"
        other.mkdir()
        (other / "log.txt").write_text("cwd=" + BUILDER_HOME + "/work\n")
        self.assertEqual(scan(other, "--runner-home", BUILDER_HOME).returncode, 0)
        self.assertEqual(scan(other).returncode, 1)

    def test_network_identifiers_and_serials_warn_without_failing_except_allowlisted_values(self):
        j = "".join  # assembled at run time so this file passes the diff privacy scan
        # Report-only (owner decision on #948): a warning without the value, exit 0, upload not skipped.
        reported = {
            "real-mac.log": (j(["mac=3c:22:fb", ":4e:91:07\n"]), "mac-address"),
            "lan-ip.log": (j(["peer 192.", "168.", "1.40 reachable\n"]), "private-ip"),
            "rfc1918.log": (j(["gw 172.", "20.", "0.1\n"]), "private-ip"),
            "link-local.log": (j(["addr fe", "80::1c2:3ff:fe44:5566\n"]), "private-ip"),
            "serial.log": (j(["serial", ": ", "WD-WX81A73K9C2P\n"]), "serial-field"),
        }
        for name, (text, rule) in reported.items():
            with self.subTest(name=name):
                directory = self.root / name.split(".")[0]
                directory.mkdir()
                (directory / name).write_text(text)
                result = scan(directory)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(f"::warning::{name}: {rule} (report-only)", result.stdout)
                for secret in ("4e:91:07", "1.40", "20.0.1", "fe44:5566", "73K9C2P"):
                    self.assertNotIn(secret, result.stdout + result.stderr)
        allowed = self.root / "allowed"
        allowed.mkdir()
        (allowed / "qemu.log").write_text("\n".join([
            "-device virtio-net-pci,mac=52:54:00:12:34:56", "mac=02:00:00:00:00:07",
            "guest 10.0.2.15 gw 10.0.2.2 lo 127.0.0.1 ::1",
            "docs 192.0.2.5 198.51.100.7 203.0.113.9 2001:db8::1",
            j(["link fe", "80::5054:ff:fe12:3456"]), "serial=QEMU-HARDDISK-0001", ""]))
        result = scan(allowed)
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertNotIn("::warning::", result.stdout)
        # A report-only value next to the incident does not soften the blocking result.
        incident(allowed)
        (allowed / "lan.log").write_text(failing_text := j(["peer 192.", "168.", "1.40\n"]))
        result = scan(allowed)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("lan.log: private-ip (report-only)", result.stdout)
        self.assertNotIn(failing_text.split()[-1], result.stdout + result.stderr)

    def test_the_allowed_networks_are_the_documentation_ranges(self):
        with mock.patch.object(sys, "path", [str(SCANNER.parent), *sys.path]):
            import privacy_artifact_scan
        # The address rule matches no 198.x or 203.x yet, so a scan would not notice a wrong range here.
        for address, allowed in (("192.0.2.5", True), ("198.51.100.7", True), ("203.0.113.9", True),
                                 ("198.51.101.7", False)):
            self.assertEqual(privacy_artifact_scan._ignored("private-ip", address), allowed, address)

    def test_size_cap_and_unreadable_fail_closed(self):
        (self.root / "big.img").write_bytes(b"\x00" * 2048)
        result = scan(self.root, "--max-file-bytes", "1024")
        self.assertEqual(result.returncode, 1)
        self.assertIn("big.img: size-cap-exceeded", result.stdout)
        bad = self.root / "bad"
        bad.mkdir()
        (bad / "broken.zip").write_bytes(b"not a zip")
        result = scan(bad)
        self.assertEqual(result.returncode, 1)
        self.assertIn("broken.zip: unreadable-archive", result.stdout)
        result = scan(bad, "--allowlist", self.root / "missing.toml")
        self.assertEqual(result.returncode, 1)
        self.assertIn("failed closed", result.stderr)

    def test_globs_and_exclusions_follow_upload_paths(self):
        incident(self.root / "build/evidence")
        (self.root / "build/evidence/ok.txt").write_text("fine\n")
        result = scan("build/evidence/*.txt", cwd=self.root)
        self.assertEqual(result.returncode, 0, result.stdout)
        result = scan("build/evidence\n!build/evidence/main.o\n!build/evidence/key.der", cwd=self.root)
        self.assertEqual(result.returncode, 0, result.stdout)
        result = scan("build/**/*.o", cwd=self.root)
        self.assertEqual(result.returncode, 1)
        self.assertIn("build/evidence/main.o: home-path", result.stdout)


class ActionStepTests(unittest.TestCase):
    """Drive the real composite-action scan step and pin that every upload depends on it."""

    @classmethod
    def setUpClass(cls):
        cls.action = yaml.load(ACTION.read_text(), Loader=yaml.BaseLoader)
        cls.steps = cls.action["runs"]["steps"]

    def test_scan_runs_after_collect_and_before_every_upload(self):
        ids = [step.get("id") for step in self.steps]
        scan_index = ids.index("privacy-scan")
        self.assertEqual(scan_index, ids.index("collect") + 1)
        uploads = [index for index, step in enumerate(self.steps)
                   if step.get("uses", "").startswith("actions/upload-artifact@")]
        self.assertEqual(len(uploads), 3)
        self.assertTrue(all(index > scan_index for index in uploads))
        self.assertNotIn("continue-on-error", self.steps[scan_index])
        self.assertEqual(self.steps[0]["run"], 'echo "::add-mask::$HOME"')

    @staticmethod
    def conjuncts(expression):
        """Top-level `&&` terms; refuse a top-level `||`, which could bypass one term."""
        body = re.fullmatch(r"\$\{\{ (.*) \}\}", expression).group(1)
        terms, depth, start = [], 0, 0
        for index, char in enumerate(body):
            depth += {"(": 1, ")": -1}.get(char, 0)
            if depth == 0 and body.startswith("||", index):
                raise AssertionError("top-level || in an upload condition")
            if depth == 0 and body.startswith(" && ", index):
                terms.append(body[start:index])
                start = index + 4
        return [*terms, body[start:]]

    def run_scan_step(self, evidence, *, full=False, home=None):
        temporary = tempfile.TemporaryDirectory(prefix="privacy-action-")
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        workspace = root / "workspace"
        (workspace / "tools").mkdir(parents=True)
        (workspace / ".github").mkdir()
        for name in ("tools/privacy_artifact_scan.py", "tools/privacy_diff_scan.py", ".github/privacy-allowlist.toml"):
            shutil.copyfile(ROOT / name, workspace / name)
        evidence(workspace / "build/evidence")
        step = next(step for step in self.steps if step.get("id") == "privacy-scan")
        values = {"COLLECT_OUTCOME": "success", "COMPACT_PATH": "" if full else str(workspace / "build/evidence"),
                  "FULL_REQUESTED": "true" if full else "false", "EVIDENCE_PATHS": "build/evidence/\n",
                  "EVIDENCE_PACKAGE": ""}
        self.assertEqual(set(step["env"]), set(values))
        env = {k: v for k, v in os.environ.items() if k != "PRIVACY_SCAN_DENYLIST"}
        env.update(values, GITHUB_WORKSPACE=str(workspace), HOME=home or str(root))
        return subprocess.run(["bash", "-e", "-o", "pipefail", "-c", step["run"]], cwd=workspace, env=env,
                              capture_output=True, text=True, check=False)

    def test_incident_fails_the_step_and_every_upload_is_skipped(self):
        for full in (False, True):
            with self.subTest(full=full):
                result = self.run_scan_step(incident, full=full)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn("main.o: home-path", result.stdout)
                self.assertNotIn(NAME, result.stdout + result.stderr)
        # A failed scan has outcome 'failure', so a required `== 'success'` conjunct skips each upload.
        for step in self.steps:
            if step.get("uses", "").startswith("actions/upload-artifact@"):
                with self.subTest(upload=step["id"]):
                    self.assertIn("steps.privacy-scan.outcome == 'success'", self.conjuncts(step["if"]))
                    self.assertEqual(step["continue-on-error"], "true")  # uploads stay best effort

    def test_report_only_values_warn_and_keep_the_step_successful(self):
        def evidence(directory):
            directory.mkdir(parents=True)
            (directory / "net.log").write_text("".join(["peer 192.", "168.", "1.40 mac=3c:22:fb", ":4e:91:07\n"]))
        result = self.run_scan_step(evidence)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)  # so every upload still runs
        self.assertIn("::warning::build/evidence/net.log: private-ip (report-only)", result.stdout)
        self.assertIn("::warning::build/evidence/net.log: mac-address (report-only)", result.stdout)

    def test_runner_home_evidence_passes_the_step(self):
        home = BUILDER_HOME  # passed by the step as $HOME

        def evidence(directory):
            directory.mkdir(parents=True)
            (directory / "log.txt").write_text("cwd=" + home + "/work/x\n/home/runner/.cargo\n")
        result = self.run_scan_step(evidence, home=home)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


class ThroughputTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("PRIVACY_SCAN_BENCH"), "set PRIVACY_SCAN_BENCH=1 to measure ~50 MB")
    def test_measure_evidence_sized_tree(self):
        with tempfile.TemporaryDirectory(prefix="privacy-bench-") as directory:
            root = Path(directory)
            line = b"[  12.345678] virtio: queue 3 ready /home/runner/work/x 10.0.2.15 ok\n"
            for index in range(40):
                (root / f"serial-{index}.log").write_bytes(line * (1_000_000 // len(line)))
            (root / "kernel.elf").write_bytes(os.urandom(10_000_000))
            started = time.monotonic()
            result = scan(root)
            elapsed = time.monotonic() - started
            print(f"\n{result.stdout.strip().splitlines()[-1]} in {elapsed:.2f} s")
            self.assertEqual(result.returncode, 0, result.stdout)


if __name__ == "__main__":
    unittest.main()
