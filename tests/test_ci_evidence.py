"""CI-EVIDENCE: bounded storage, honest provenance and inert log fallback."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "tools" / "ci_evidence.py"
VOLUME_REPORT = "build/ci-m6e/volume-gate.json"
VOLUME_AUXILIARY = "build/ci-m6e/run/volume-normal/result.json"
SPEC = importlib.util.spec_from_file_location("ci_evidence", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
evidence = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(evidence)


GUEST = "020000000007"
SLIRP = "52550a000202"


def _ether(ethertype: int, body: bytes, *, src_mac: str = GUEST, dst_mac: str = SLIRP) -> bytes:
    return bytes.fromhex(dst_mac) + bytes.fromhex(src_mac) + ethertype.to_bytes(2, "big") + body


def _ipv4_packet(source: str, destination: str, payload: bytes, *, protocol: int = 6, fragment: int = 0) -> bytes:
    import ipaddress as ip
    return (bytes([0x45, 0]) + (20 + len(payload)).to_bytes(2, "big") + bytes(2) + fragment.to_bytes(2, "big")
            + bytes([64, protocol])
            + bytes(2) + ip.IPv4Address(source).packed + ip.IPv4Address(destination).packed + payload)


def _ipv4(source: str, destination: str, payload: bytes = b"", *, src_mac: str = GUEST, protocol: int = 6,
          fragment: int = 0) -> bytes:
    return _ether(0x0800, _ipv4_packet(source, destination, payload, protocol=protocol, fragment=fragment),
                  src_mac=src_mac)


def _arp(*, sender_mac: str = GUEST, target: str = "192.0.2.1") -> bytes:
    import ipaddress as ip
    body = (bytes.fromhex("0001080006040001") + bytes.fromhex(sender_mac) + ip.IPv4Address("192.0.2.15").packed
            + bytes(6) + ip.IPv4Address(target).packed)
    return _ether(0x0806, body, dst_mac="ffffffffffff")


def _dhcp(*, yiaddr: str = "192.0.2.15", chaddr: str = GUEST, options: bytes = b"", end: bool = True,
          sname: bytes = b"") -> bytes:
    import ipaddress as ip
    bootp = (bytes([2, 1, 6, 0]) + bytes(8) + bytes(4) + ip.IPv4Address(yiaddr).packed
             + ip.IPv4Address("192.0.2.1").packed + bytes(4) + bytes.fromhex(chaddr) + bytes(10)
             + sname.ljust(64, b"\0") + bytes(128)
             + b"\x63\x82\x53\x63" + options + (b"\xff" if end else b""))
    udp = (67).to_bytes(2, "big") + (68).to_bytes(2, "big") + (8 + len(bootp)).to_bytes(2, "big") + bytes(2) + bootp
    return _ether(0x0800, _ipv4_packet("192.0.2.1", "255.255.255.255", udp, protocol=17),
                  src_mac=SLIRP, dst_mac="ffffffffffff")


def _pcap(*frames: bytes, linktype: int = 1) -> bytes:
    data = b"\xd4\xc3\xb2\xa1" + (2).to_bytes(2, "little") + (4).to_bytes(2, "little") + bytes(8)
    data += (65535).to_bytes(4, "little") + linktype.to_bytes(4, "little")
    for frame in frames:
        data += bytes(8) + len(frame).to_bytes(4, "little") * 2 + frame
    return data


class EvidenceTests(unittest.TestCase):
    """Exercise bounded collection and honest fallback reporting in temporary files."""

    def setUp(self):
        """Isolate the workspace, output and runner environment files for each test."""
        # The real checkout probe must see only the disposable workspace.
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0")
        self.enterContext(patch.dict(os.environ, env, clear=True))
        self.temporary = tempfile.TemporaryDirectory(prefix="ci-evidence-test-")
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name)
        self.root = self.base / "workspace"
        self.root.mkdir()
        self.output = self.base / "compact"
        self.console = io.StringIO()
        self.env = {
            "GITHUB_WORKSPACE": str(self.root),
            "GITHUB_SHA": "a" * 40,
            "GITHUB_RUN_ID": "12345",
            "GITHUB_RUN_ATTEMPT": "2",
            "GITHUB_JOB": "native-test",
            "GITHUB_OUTPUT": str(self.base / "github-output"),
            "GITHUB_STEP_SUMMARY": str(self.base / "summary.md"),
        }

    def write(self, path, data):
        """Create UTF-8 or binary fixture bytes under the temporary workspace."""
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data.encode("utf-8") if isinstance(data, str) else data)
        return target

    def collect(
        self, paths="build/", status="failure", output=None, required_paths="", **options,
    ):
        """Collect isolated fixtures with a failing pre-archive status by default."""
        return evidence.collect(
            name="native-evidence", paths=paths, required_paths=required_paths,
            output=output or self.output,
            status=status, workspace=self.root, environ=self.env, stdout=self.console,
            **options,
        )

    def test_exact_json_bytes_hash_and_prearchive_status(self):
        """Preserve exact JSON bytes and hashes without turning failure into acceptance."""
        original = b'{\n  "passed": false, "count": 3, "label": "caf\xc3\xa9"\n}\n'
        source = self.write("build/run/report.json", original)
        receipt = self.collect(required_paths="build/run/report.json")
        self.assertEqual(source.read_bytes(), original)
        self.assertEqual((self.output / "build/run/report.json").read_bytes(), original)
        self.assertEqual(receipt["retained"], [{
            "path": "build/run/report.json", "size_bytes": len(original),
            "sha256": hashlib.sha256(original).hexdigest(),
        }])
        self.assertEqual(receipt["job_status_before_archive"], "failure")
        self.assertEqual(receipt["required_paths"], ["build/run/report.json"])
        self.assertEqual(receipt["unretained_required_paths"], [])
        self.assertNotIn("passed", receipt)
        self.assertIn('"passed": false', self.console.getvalue())
        self.assertIn("COMPLETE FILE", self.console.getvalue())
        stored = json.loads((self.output / "_meta/receipt.json").read_text())
        self.assertEqual(stored, receipt)
        self.assertIn("has-files=true\n", Path(self.env["GITHUB_OUTPUT"]).read_text())
        self.assertIn("required-files=true\n", Path(self.env["GITHUB_OUTPUT"]).read_text())

    def test_auxiliary_files_cannot_replace_required_report(self):
        """Fail when optional diagnostics survive but the required aggregate does not."""
        self.write(VOLUME_AUXILIARY, '{"passed":true}\n')
        with self.assertRaisesRegex(evidence.EvidenceError, "Required evidence path"):
            self.collect(
                paths=f"{VOLUME_REPORT}\n{VOLUME_AUXILIARY}",
                required_paths=VOLUME_REPORT,
                status="success",
            )
        receipt = json.loads((self.output / "_meta/receipt.json").read_text())
        self.assertEqual(
            [entry["path"] for entry in receipt["retained"]],
            [VOLUME_AUXILIARY],
        )
        self.assertEqual(receipt["unretained_required_paths"], [VOLUME_REPORT])
        outputs = Path(self.env["GITHUB_OUTPUT"]).read_text()
        self.assertIn("has-files=true\n", outputs)
        self.assertIn("required-files=false\n", outputs)

    def test_missing_required_report_on_failed_job_keeps_diagnostics(self):
        """A failed or cancelled job still collects what exists and records the gap."""
        self.write(VOLUME_AUXILIARY, '{"passed":false}\n')
        for status in ("failure", "cancelled"):
            with self.subTest(status=status):
                output = self.base / f"compact-{status}"
                receipt = self.collect(
                    paths=f"{VOLUME_REPORT}\n{VOLUME_AUXILIARY}",
                    required_paths=VOLUME_REPORT, status=status, output=output,
                )
                self.assertEqual([e["path"] for e in receipt["retained"]], [VOLUME_AUXILIARY])
                self.assertEqual(receipt["unretained_required_paths"], [VOLUME_REPORT])
                self.assertEqual(json.loads((output / "_meta/receipt.json").read_text()), receipt)
                self.assertTrue(any("Required evidence was not retained" in warning
                                    for warning in receipt["warnings"]))
                self.assertTrue((output / VOLUME_AUXILIARY).is_file())
        outputs = Path(self.env["GITHUB_OUTPUT"]).read_text()
        self.assertEqual(outputs.count("required-files=false\n"), 2)
        summary = Path(self.env["GITHUB_STEP_SUMMARY"]).read_text()
        self.assertEqual(summary.count("The job has already failed"), 2)
        self.assertNotIn("this collection must fail", summary)

    def test_missing_required_report_fails_closed_for_other_statuses(self):
        """Only an explicit failure or cancellation relaxes the required-report check."""
        self.write(VOLUME_AUXILIARY, '{"passed":true}\n')
        for status in ("success", "skipped", "unknown"):
            with self.subTest(status=status):
                with self.assertRaisesRegex(evidence.EvidenceError, "Required evidence path"):
                    self.collect(
                        paths=f"{VOLUME_REPORT}\n{VOLUME_AUXILIARY}",
                        required_paths=VOLUME_REPORT, status=status,
                        output=self.base / f"compact-{status}",
                    )

    def test_required_paths_reject_noncanonical_or_pattern_labels(self):
        """Required evidence names are literal canonical relative paths."""
        for label in (
            "../outside.json", "/absolute.json", "build/*.json",
            "./build/report.json", "build//report.json", "build/report.json ",
            "build/report\u200b.json",
        ):
            with self.subTest(label=label), self.assertRaises(evidence.EvidenceError):
                evidence._required_paths(label)

    def test_cli_required_path_failure_is_bounded_and_nonzero(self):
        """Expose required-retention failure through the actual collector CLI."""
        self.write(VOLUME_AUXILIARY, '{"passed":true}\n')
        result = subprocess.run(
            [
                sys.executable, "-B", str(SCRIPT), "collect",
                "--name", "native-evidence",
                "--paths", f"{VOLUME_REPORT}\n{VOLUME_AUXILIARY}",
                "--required-paths", VOLUME_REPORT,
                "--output", str(self.output),
                "--status", "success",
            ],
            cwd=self.root,
            env={**os.environ, **self.env},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("Required evidence path was not retained", result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        receipt = json.loads((self.output / "_meta/receipt.json").read_text())
        self.assertEqual(receipt["unretained_required_paths"], [VOLUME_REPORT])
        outputs = Path(self.env["GITHUB_OUTPUT"]).read_text()
        self.assertIn("has-files=true\n", outputs)
        self.assertIn("required-files=false\n", outputs)

    def test_oversized_required_report_cannot_hide_behind_auxiliary_files(self):
        """Fail when the required aggregate exceeds the compact per-file limit."""
        raw = b'{"data":"' + b"a" * evidence.MAX_FILE_BYTES + b'"}\n'
        aggregate = self.write(VOLUME_REPORT, raw)
        self.write(VOLUME_AUXILIARY, '{"passed":true}\n')
        with self.assertRaisesRegex(evidence.EvidenceError, "Required evidence path"):
            self.collect(
                paths=f"{VOLUME_REPORT}\n{VOLUME_AUXILIARY}",
                required_paths=VOLUME_REPORT,
                status="success",
            )
        receipt = json.loads((self.output / "_meta/receipt.json").read_text())
        self.assertEqual(aggregate.read_bytes(), raw)
        self.assertEqual(receipt["unretained_required_paths"], [VOLUME_REPORT])
        omitted = next(item for item in receipt["omitted"]
                       if item["path"] == VOLUME_REPORT)
        self.assertEqual(omitted["reason"], "per-file-byte-limit")
        self.assertEqual(
            [entry["path"] for entry in receipt["retained"]],
            [VOLUME_AUXILIARY],
        )

    @unittest.skipUnless(shutil.which("git"), "git required for real checkout binding")
    def test_checkout_commit_is_independent_of_event_sha(self):
        """Bind provenance to actual HEAD even when the event SHA differs."""
        self.write("build/result.json", '{"passed":true}\n')
        subprocess.run(["git", "init", "-q", str(self.root)], check=True, capture_output=True)
        subprocess.run(["git", "-C", str(self.root), "add", "build/result.json"], check=True, capture_output=True)
        subprocess.run([
            "git", "-C", str(self.root), "-c", "user.name=Evidence Test",
            "-c", "user.email=evidence@example.invalid", "-c", "core.hooksPath=/dev/null",
            "commit", "-qm", "test source",
        ], check=True, capture_output=True)
        expected = subprocess.check_output(["git", "-C", str(self.root), "rev-parse", "HEAD"], text=True).strip()
        receipt = self.collect(status="success")
        self.assertEqual(receipt["source"]["checkout_sha"], expected)
        self.assertNotEqual(expected, self.env["GITHUB_SHA"])
        self.assertEqual(receipt["source"]["github_sha"], self.env["GITHUB_SHA"])
        self.assertEqual(receipt["source"]["run_id"], "12345")
        self.assertEqual(receipt["source"]["run_attempt"], "2")
        self.assertEqual(receipt["source"]["job"], "native-test")

    def test_missing_evidence_still_has_an_honest_receipt(self):
        """Mark missing inputs as metadata only and report no retained evidence."""
        receipt = self.collect("build/missing-*/result.json", status="success")
        self.assertEqual(receipt["evidence_state"], "no-evidence")
        self.assertEqual(receipt["missing_patterns"], ["build/missing-*/result.json"])
        self.assertEqual(receipt["retained"], [])
        self.assertIsNone(receipt["source"]["checkout_sha"])
        self.assertTrue((self.output / "_meta/receipt.json").is_file())
        self.assertIn("has-files=false", Path(self.env["GITHUB_OUTPUT"]).read_text())
        self.assertIn("not a passing test", self.console.getvalue())
        self.assertIn("metadata only", Path(self.env["GITHUB_STEP_SUMMARY"]).read_text())

    def test_explicit_patterns_preserve_paths_without_scooping_other_files(self):
        """Preserve requested paths while excluding reports outside the selection."""
        self.write("build/a/result.json", '{"value":1}')
        self.write("build/b/deep/serial.txt", "guest output")
        self.write("build/b/deep/skip.json", '{}')
        self.write("unselected/result.json", '{}')
        receipt = self.collect("build/*/result.json\nbuild/b/**/serial.txt\nbuild/absent.json")
        self.assertEqual({item["path"] for item in receipt["retained"]}, {
            "build/a/result.json", "build/b/deep/serial.txt",
        })
        self.assertEqual(receipt["missing_patterns"], ["build/absent.json"])
        self.assertFalse((self.output / "unselected").exists())

    def test_binary_hidden_secrets_symlinks_and_escape_are_excluded(self):
        """Exclude unsafe paths and non-report content without logging their payloads."""
        self.write("build/ok.json", '{"passed":false}')
        self.write("build/binary.json", b"abc\0def")
        self.write("build/nonutf8.log", b"\xff\xfe")
        self.write("build/image.img", b"huge image placeholder")
        self.write("build/.private/report.json", '{"private":true}')
        self.write("build/credentials.json", '{"private":true}')
        self.write("build/nested/token.txt", "sensitive text")
        self.write("build/config.json", '{"api_key":"not-for-any-upload"}')
        self.write("build/pem.log", "-----BEGIN PRIVATE KEY-----\nsecret bytes")
        outside = self.base / "outside"
        outside.mkdir()
        (outside / "report.json").write_text('{"outside":true}')
        (self.root / "build/file-link.json").symlink_to(outside / "report.json")
        (self.root / "linked-directory").symlink_to(outside, target_is_directory=True)
        receipt = self.collect(f"build/\nlinked-directory/*.json\n../outside/report.json\n{outside}/report.json")
        self.assertEqual([item["path"] for item in receipt["retained"]], ["build/ok.json"])
        reasons = set(receipt["omitted_reason_counts"])
        self.assertLessEqual({"binary-control-bytes", "not-utf8-text", "not-compact-report-type", "hidden-path", "sensitive-name", "symlink", "credential-like-content"}, reasons)
        self.assertNotIn("not-for-any-upload", self.console.getvalue())
        self.assertNotIn("secret bytes", self.console.getvalue())
        self.assertNotIn('"outside":true', self.console.getvalue())
        self.assertFalse((self.output / "linked-directory").exists())

    def test_packet_capture_is_kept_hashed_and_never_previewed(self):
        """An allowlisted slirp.pcap is stored byte-exact and hashed, but never decoded into the log."""
        capture = _pcap(_dhcp(options=b"\x35\x01\x01"), _arp(), _ipv4("192.0.2.15", "1.1.1.1", b"PCAPMARKER"))
        self.write("build/run/slirp.pcap", capture)
        self.write("build/big/slirp.pcap", _pcap(*[_ipv4("192.0.2.15", "192.0.2.1", bytes(60000))] * 5))
        self.write("build/leak/slirp.pcap", _pcap(_ipv4("192.0.2.15", "192.0.2.1", b"ghp_" + b"A" * 30)))
        self.write("build/run/other.pcap", capture)
        self.write("build/run/discard.bin", b"\0\1\2")
        receipt = self.collect("build/*/*.pcap\nbuild/run/discard.bin")
        self.assertEqual(receipt["retained"], [{
            "path": "build/run/slirp.pcap", "size_bytes": len(capture),
            "sha256": hashlib.sha256(capture).hexdigest(), "binary": True,
        }])
        self.assertEqual((self.output / "build/run/slirp.pcap").read_bytes(), capture)
        reasons = {item["path"]: item["reason"] for item in receipt["omitted"]}
        self.assertEqual(reasons, {
            "build/big/slirp.pcap": "per-file-byte-limit",
            "build/leak/slirp.pcap": "credential-like-content",
            "build/run/other.pcap": "not-compact-report-type",
            "build/run/discard.bin": "not-compact-report-type",
        })
        self.assertNotIn("PCAPMARKER", self.console.getvalue())
        self.assertNotIn("slirp.pcap\nsha256", self.console.getvalue())

    def test_only_a_plain_picture_of_a_failed_screen_is_kept(self):
        with patch.object(sys, "path", [str(SCRIPT.parent), *sys.path]):
            from capture_graphics import encode_png, png_chunk
            picture = encode_png(b"P6\n2 2\n255\n" + bytes(12))
            text = picture[:-12] + png_chunk(b"tEXt", b"Comment\0hidden") + picture[-12:]
            for name, data in (("good", picture), ("text", text), ("tail", picture + b"hidden"), ("other", b"hidden")):
                self.write(f"build/{name}/failed-screen.png", data)
            self.write("build/good/desktop.png", picture)
            receipt = self.collect("build/*/*.png")
        self.assertEqual([item["path"] for item in receipt["retained"]], ["build/good/failed-screen.png"])
        self.assertEqual({item["path"]: item["reason"] for item in receipt["omitted"]}, {
            "build/good/desktop.png": "not-compact-report-type",
            **{f"build/{name}/failed-screen.png": "png-not-plain" for name in ("text", "tail", "other")}})

    def test_packet_capture_allowlist_refuses_each_disallowed_address(self):
        """C1 (#816): every frame outside the emulated network is refused before publication, fail-closed."""
        cases = {
            "foreign-mac": (_pcap(_ipv4("192.0.2.15", "192.0.2.1", src_mac="0242ac110002")), "pcap-mac-not-allowed"),
            "foreign-ipv4": (_pcap(_ipv4("192.0.2.15", "8.8.8.8")), "pcap-address-not-allowed"),
            "arp-foreign-ipv4": (_pcap(_arp(target="8.8.4.4")), "pcap-address-not-allowed"),
            "arp-foreign-mac": (_pcap(_arp(sender_mac="0242ac110002")), "pcap-mac-not-allowed"),
            "dhcp-yiaddr": (_pcap(_dhcp(yiaddr="9.9.9.9")), "pcap-address-not-allowed"),
            "dhcp-chaddr": (_pcap(_dhcp(chaddr="0242ac110002")), "pcap-mac-not-allowed"),
            "dhcp-option-12": (_pcap(_dhcp(options=b"\x0c\x04host")), "pcap-dhcp-option-12"),
            "dhcp-option-15": (_pcap(_dhcp(options=b"\x0f\x03lan")), "pcap-dhcp-option-15"),
            "dhcp-option-119": (_pcap(_dhcp(options=b"\x77\x03lan")), "pcap-dhcp-option-119"),
            "dhcp-option-52": (_pcap(_dhcp(options=b"\x34\x01\x03")), "pcap-dhcp-option-52"),
            "dhcp-option-81": (_pcap(_dhcp(options=b"\x51\x04\x00\x00\x00h")), "pcap-dhcp-option-81"),
            "dhcp-option-3": (_pcap(_dhcp(options=b"\x03\x04" + bytes([10, 123, 45, 67]))), "pcap-address-not-allowed"),
            "dhcp-option-6": (_pcap(_dhcp(options=b"\x06\x08\xc0\x00\x02\x03" + bytes([10, 123, 45, 67]))),
                              "pcap-address-not-allowed"),
            "dhcp-option-54": (_pcap(_dhcp(options=b"\x36\x04" + bytes([10, 123, 45, 67]))), "pcap-address-not-allowed"),
            "dhcp-option-6-odd": (_pcap(_dhcp(options=b"\x06\x03\xc0\x00\x02")), "pcap-dhcp-malformed"),
            "dhcp-option-61": (_pcap(_dhcp(options=b"\x3d\x07\x01\x02\x42\xac\x11\x00\x02")), "pcap-mac-not-allowed"),
            "dhcp-option-28": (_pcap(_dhcp(options=b"\x1c\x04\xc0\x00\x02\xff")), "pcap-dhcp-option-28"),
            "dhcp-sname": (_pcap(_dhcp(sname=b"host")), "pcap-dhcp-sname-or-file"),
            "dhcp-short": (_pcap(_dhcp()[:14 + 20 + 8 + 100]), "pcap-dhcp-malformed"),
            "udp-fragment": (_pcap(_ipv4("192.0.2.15", "192.0.2.1", bytes(8), protocol=17, fragment=0x2000)),
                             "pcap-udp-fragment"),
            "ipv4-malformed": (_pcap(_ether(0x0800, bytes([0x46]) + bytes(19))), "pcap-ipv4-malformed"),
            "arp-malformed": (_pcap(_ether(0x0806, bytes(28))), "pcap-arp-malformed"),
            "dhcp-unterminated": (_pcap(_dhcp(options=b"\x35\x01\x01", end=False)), "pcap-dhcp-malformed"),
            "ipv6": (_pcap(_ether(0x86DD, bytes(40))), "pcap-ethertype-not-allowed"),
            "vlan": (_pcap(_ether(0x8100, bytes(4) + _ipv4_packet("192.0.2.15", "192.0.2.1", b""))), "pcap-ethertype-not-allowed"),
            "short-frame": (_pcap(bytes(10)), "pcap-frame-malformed"),
            "truncated-record": (_pcap(_arp())[:-1], "pcap-malformed"),
            "bad-magic": (b"\0" * 24, "pcap-malformed"),
            "not-ethernet": (_pcap(_arp(), linktype=101), "pcap-linktype-not-ethernet"),
        }
        for name, (data, _) in cases.items():
            self.write(f"build/{name}/slirp.pcap", data)
        receipt = self.collect("build/*/slirp.pcap")
        self.assertEqual(receipt["retained"], [])
        reasons = {item["path"]: item["reason"] for item in receipt["omitted"]}
        self.assertEqual(reasons, {f"build/{name}/slirp.pcap": reason for name, (_, reason) in cases.items()})

    def test_packet_capture_constants_match_slirp_oracle(self):
        """The collector's allowlist mirrors the oracle's emulated network and external host."""
        spec = importlib.util.spec_from_file_location("network_slirp_oracle", SCRIPT.parent / "network_slirp_oracle.py")
        sys.path.insert(0, str(SCRIPT.parent))
        try:
            oracle = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(oracle)
        finally:
            sys.path.remove(str(SCRIPT.parent))
        self.assertEqual(str(evidence.PCAP_NET), oracle.NET)
        self.assertEqual(evidence.PCAP_GUEST_MAC, oracle.GUEST_MAC)
        self.assertEqual({str(a) for a in evidence.PCAP_EXTERNAL}, {oracle.INTERNET_PEER})

    def test_d1_compact_directory_excludes_bundles_firmware_and_disks(self):
        marker = b"private-fixture-bytes"
        for name in ("bundle.zip", "bios.bin", "VGA.rom", "OVMF_CODE.fd", "disk.img", "boot.iso"):
            self.write("build/" + name, marker)
        self.write("build/disguised.log", b"PK\x03\x04" + marker)
        self.write("build/preview-result.json", b'{"ok":true}')
        receipt = self.collect(status="success", required_paths="build/preview-result.json")
        self.assertEqual([entry["path"] for entry in receipt["retained"]], ["build/preview-result.json"])
        files = {p.relative_to(self.output).as_posix(): p.read_bytes()
                 for p in self.output.rglob("*") if p.is_file()}
        self.assertEqual(set(files), {"_meta/receipt.json", "build/preview-result.json"})
        self.assertFalse(any(marker in data for data in files.values()))
        self.assertNotIn(marker.decode(), self.console.getvalue())

    def test_large_binary_is_never_opened_or_hashed(self):
        """Skip raw binary inputs before opening or hashing their contents."""
        binary = self.write("build/volume.img", b"")
        with binary.open("r+b") as handle:
            handle.truncate(64 * 1024 * 1024)
        with patch.object(evidence, "_read_report", side_effect=AssertionError("binary opened")):
            receipt = self.collect()
        self.assertEqual(receipt["retained"], [])
        self.assertEqual(receipt["omitted"][0]["size_bytes"], 64 * 1024 * 1024)
        self.assertNotIn("sha256", receipt["omitted"][0])

    def test_oversized_json_is_omitted_never_silently_truncated(self):
        """Omit an oversized JSON report explicitly and leave its source bytes intact."""
        raw = b'{"data":"' + b"a" * evidence.MAX_FILE_BYTES + b'"}\n'
        original = self.write("build/large.json", raw)
        receipt = self.collect()
        self.assertFalse((self.output / "build/large.json").exists())
        self.assertEqual(original.read_bytes(), raw)
        self.assertEqual(receipt["omitted"][0]["reason"], "per-file-byte-limit")
        self.assertEqual(receipt["retained"], [])

    def test_total_byte_budget_includes_receipt(self):
        """Keep report bytes and the receipt within the total storage budget."""
        for index in range(9):
            self.write(f"build/log-{index}.txt", b"x" * evidence.MAX_FILE_BYTES)
        receipt = self.collect()
        files = [path for path in self.output.rglob("*") if path.is_file()]
        self.assertLessEqual(sum(path.stat().st_size for path in files), evidence.MAX_TOTAL_BYTES)
        self.assertTrue(all(path.stat().st_size <= evidence.MAX_FILE_BYTES for path in files))
        self.assertIn("total-byte-limit", receipt["omitted_reason_counts"])
        self.assertEqual(sum(item["size_bytes"] for item in receipt["retained"]), receipt["retained_bytes"])

    def test_custom_file_budget_keeps_total_and_required_report_limits(self):
        """Larger reports cannot consume the receipt reserve or mask a missing report."""
        for index in range(3):
            self.write(f"build/report-{index}.txt", b"x" * (3 * 1024 * 1024))
        with self.assertRaisesRegex(evidence.EvidenceError, "Required evidence path"):
            self.collect(max_file_bytes=4 * 1024 * 1024, required_paths="build/report-2.txt",
                         status="success")
        receipt = json.loads((self.output / "_meta/receipt.json").read_text())
        self.assertEqual(receipt["retained_bytes"], 6 * 1024 * 1024)
        self.assertEqual(receipt["omitted_reason_counts"], {"total-byte-limit": 1})
        self.assertEqual(receipt["limits"]["total_bytes_including_receipt"], evidence.MAX_TOTAL_BYTES)
        self.assertLessEqual((self.output / "_meta/receipt.json").stat().st_size, evidence.MAX_FILE_BYTES)

    def test_custom_file_budget_is_bounded_and_integral(self):
        """Reject invalid overrides before creating output or reading report bytes."""
        for limit in (-1, 0, True, 1.5, "4194304", evidence.MAX_TOTAL_BYTES):
            with self.subTest(limit=limit), self.assertRaises(evidence.EvidenceError):
                self.collect(max_file_bytes=limit)
        self.assertFalse(self.output.exists())

    def test_custom_file_budget_rechecks_growth_after_stat(self):
        """A file that grows during collection must not escape its selected limit."""
        self.write("build/report.xml", "<coverage/>")
        with patch.object(evidence, "_read_report", return_value=b"x" * 2049):
            receipt = self.collect(max_file_bytes=2048)
        self.assertEqual(receipt["retained"], [])
        self.assertEqual(receipt["omitted_reason_counts"], {"grew-over-per-file-limit": 1})

    def test_file_count_budget_includes_receipt(self):
        """Reserve a file slot for the receipt and count omitted excess reports."""
        for index in range(503):
            self.write(f"build/result-{index:04}.json", "{}\n")
        receipt = self.collect()
        files = [path for path in self.output.rglob("*") if path.is_file()]
        self.assertLessEqual(len(files), evidence.MAX_FILES)
        self.assertEqual(len(receipt["retained"]), 499)
        self.assertEqual(receipt["omitted_reason_counts"]["file-count-limit"], 4)

    def test_console_commands_cr_and_ansi_are_inert(self):
        """Neutralize runner commands and terminal controls without altering stored bytes."""
        attacks = "::error::injected\n##[error]old syntax\r::warning::cr\n##[add-mask]mask\n\x1b[31mred\n"
        self.write("build/00-attacks.log", attacks)
        self.collect()
        console = self.console.getvalue()
        self.assertIn(": :error: :injected", console)
        self.assertIn("# #[error]old syntax", console)
        self.assertIn("# #[add-mask]mask", console)
        self.assertIn("\\u000d: :warning: :cr", console)
        self.assertIn("\\u001b[31mred", console)
        self.assertNotIn("::error::", console)
        self.assertNotIn("##[error]", console)
        self.assertNotIn("\r", console)
        self.assertNotIn("\x1b", console)
        self.assertTrue(all(line.startswith("[ci-evidence] | ") for line in console.splitlines()))
        self.assertEqual((self.output / "build/00-attacks.log").read_bytes(), attacks.encode())

    def test_console_preview_budget_and_truncation_are_explicit(self):
        """Bound console output and label truncated JSON while retaining exact files."""
        for index in range(24):
            self.write(f"build/large-{index:02}.json", '{"data":"' + "x" * 20_000 + '"}\n')
        receipt = self.collect()
        console = self.console.getvalue()
        self.assertLessEqual(len(console.encode("utf-8")), evidence.MAX_CONSOLE_BYTES)
        self.assertIn("CONSOLE LIMIT", console)
        self.assertIn("TRUNCATED JSON PREVIEW", console)
        self.assertTrue(all(line.startswith("[ci-evidence] | ") for line in console.splitlines()))
        self.assertEqual(len(receipt["retained"]), 24)
        self.assertEqual(json.loads((self.output / "build/large-00.json").read_text()), {"data": "x" * 20_000})

    def test_long_log_tail_is_labeled_without_changing_stored_bytes(self):
        """Label a long log's tail excerpt while retaining the complete compact copy."""
        content = "BEGIN\n" + "x" * 20_000 + "\nEND\n"
        self.write("build/serial.txt", content)
        self.collect()
        self.assertIn("LOG/TEXT TAIL", self.console.getvalue())
        self.assertIn("display truncated", self.console.getvalue())
        self.assertNotIn("| BEGIN", self.console.getvalue())
        self.assertIn("| END", self.console.getvalue())
        self.assertEqual((self.output / "build/serial.txt").read_bytes(), content.encode())

    def test_safe_read_refuses_symlink_substituted_after_selection(self):
        """Refuse a report replaced by a symlink between selection and reading."""
        self.write("build/report.json", '{}')
        outside = self.base / "outside.json"
        outside.write_text('{"outside":true}')
        (self.root / "build/report.json").unlink()
        (self.root / "build/report.json").symlink_to(outside)
        with self.assertRaises(OSError):
            evidence._read_report(self.root, "build/report.json")

    def test_collection_errors_are_not_ignored_or_stale_files_reused(self):
        """Reject stale output directories and propagate report read failures."""
        self.write("build/result.json", '{}')
        self.output.mkdir()
        (self.output / "old.txt").write_text("old evidence")
        with self.assertRaises(evidence.EvidenceError):
            self.collect()
        self.assertEqual((self.output / "old.txt").read_text(), "old evidence")
        other = self.base / "fresh"
        with patch.object(evidence, "_read_report", side_effect=OSError("permission denied")):
            with self.assertRaises(OSError):
                self.collect(output=other)

    def test_cli_outputs_and_errors(self):
        """Expose CLI output paths and a nonzero exit when output reuse is refused."""
        self.write("build/report.json", '{"passed":false}\n')
        command = [
            sys.executable, "-B", str(SCRIPT), "collect", "--name", "cli-evidence",
            "--paths", "build/", "--output", str(self.output), "--status", "failure",
        ]
        env = dict(os.environ, **self.env)
        result = subprocess.run(command, cwd=self.root, env=env, capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"path={self.output}\n", Path(self.env["GITHUB_OUTPUT"]).read_text())
        retry = subprocess.run(command, cwd=self.root, env=env, capture_output=True, text=True, check=False)
        self.assertEqual(retry.returncode, 2)
        self.assertIn("stale evidence is refused", retry.stderr)


if __name__ == "__main__":
    unittest.main()
