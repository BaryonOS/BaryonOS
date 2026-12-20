"""Tests for tools/evidence_paths.py (#713).

Every account name, path and address below is synthetic and assembled at run time,
so this file itself never contains a literal that looks like personal data
(owner decision of 2 December 2026).
"""

import bz2
import contextlib
import gzip
import hashlib
import io
import itertools
import json
import lzma
import os
import subprocess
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
    def test_bad_references_do_not_disclose_outside_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            for fn in (ep.build_reference, ep.inside_run):
                with self.assertRaisesRegex(ValueError, "^unexpected evidence source path$"):
                    fn(root / "private", root / "build")

    def test_multiple_qemu_search_paths_do_not_change_launch_arguments(self):
        args = ["/opt/qemu", "-L", "/one/share", "-L", "/two/roms", "-L/three/lib"]
        self.assertEqual(ep.qemu_report_command(args), ["qemu", "-L", "share", "-L", "roms", "-Llib"])
        self.assertEqual(args[-1], "-L/three/lib")
        self.assertEqual(args[2], "/one/share")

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

    def test_log_with_nul_is_scrubbed_and_other_bytes_kept(self):
        # B1 on #890: serial and firmware captures can contain a stray NUL.
        scrubber = self.linux()
        log = b"log\x00 " + LINUX_HOME.encode() + b"/projects/x/build/run\n\x00tail"
        self.assertEqual(scrubber.data(log), b"log\x00 <home>/projects/x/build/run\n\x00tail")

    def test_log_with_invalid_utf8_is_scrubbed_and_other_bytes_kept(self):
        scrubber = self.linux()
        log = b"\xff\xc3( " + LINUX_ROOT.encode() + b"/a \x80\xfe\n"
        self.assertEqual(scrubber.data(log), b"\xff\xc3( <repo>/a \x80\xfe\n")

    def test_known_binary_formats_are_byte_identical(self):
        scrubber = self.linux()
        path = LINUX_ROOT.encode()
        pe = bytearray(b"MZ" + bytes(0x3A) + (0x40).to_bytes(4, "little"))
        pe += b"PE\x00\x00" + path
        blobs = [
            b"\x7fELF\x02\x01\x01" + path,
            bytes(pe),
            b"\x1f\x8b\x08\x00" + path,
            b"PK\x03\x04" + path,
            b"\x89PNG\r\n\x1a\n" + path,
            b"RIFF\x10\x00\x00\x00WEBPVP8 " + path,
            b"\xfd7zXZ\x00" + path,
            b"\x28\xb5\x2f\xfd" + path,
            b"BZh91AY&SY" + path,
            b"QFI\xfb" + path,
        ]
        for blob in blobs:
            with self.subTest(magic=blob[:4]):
                self.assertTrue(ep.is_binary(blob))
                self.assertIs(scrubber.data(blob), blob)

    def test_text_that_starts_like_a_magic_prefix_is_still_scrubbed(self):
        scrubber = self.linux()
        for prefix in (b"MZ ", b"BZh "):
            log = prefix + LINUX_ROOT.encode() + b"/a"
            self.assertEqual(scrubber.data(log), prefix + b"<repo>/a")

    def test_utf16_text_preserves_order_and_non_path_bytes(self):
        for codec in ("utf-16-le", "utf-16-be"):
            with self.subTest(codec=codec):
                source = ("\ufeffλ " + LINUX_ROOT + "/x\r\n").encode(codec)
                self.assertEqual(self.linux().data(source), "\ufeffλ <repo>/x\r\n".encode(codec))
                clean = "\ufeffclean λ".encode(codec)
                self.assertEqual(self.linux().data(clean), clean)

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

    def test_raw_serial_log_hash_is_rebound(self):
        serial = b"\x00\xffOVMF " + LINUX_ROOT.encode() + b"/build/run/x/vars.fd\nM1:PASS\n"
        binary = b"\x7fELF" + b"safe test payload"
        sums = f"{sha(serial)}  serial.txt\n{sha(binary)}  kernel.elf\n".encode()
        out = ep.scrub_archive({"serial.txt": serial, "kernel.elf": binary, "SUMS": sums}, self.scrubber)
        published = out.files
        self.assertEqual(published["serial.txt"], b"\x00\xffOVMF <repo>/build/run/x/vars.fd\nM1:PASS\n")
        self.assertIs(published["kernel.elf"], binary)
        self.assertEqual(published["SUMS"].decode().split()[0], sha(published["serial.txt"]))
        self.assertNotIn(sha(serial).encode(), b"".join(published.values()))

    def test_never_publish_host_identity_in_opaque_evidence(self):
        for raw in (LINUX_ROOT.encode(), LINUX_HOME.encode("utf-16-le"),
                    WIN_ROOT.encode("utf-16-be"), WSL_OTHER.encode()):
            for payload in (b"\x7fELF" + raw, gzip.compress(raw, mtime=0)):
                with self.subTest(size=len(payload)):
                    with self.assertRaises(ValueError) as error:
                        ep.scrub_archive({"capture": payload}, self.scrubber)
                    self.assertNotIn(USER, str(error.exception))

    def test_clean_gzip_is_identical_and_invalid_or_large_streams_fail(self):
        clean = gzip.compress(b"session passed", mtime=0)
        self.assertIs(ep.scrub_archive({"log.gz": clean}, self.scrubber).files["log.gz"], clean)
        with unittest.mock.patch.object(ep, "MAX_EXPANDED_LOG", 16):
            for blob in (clean[:-3], clean + clean, gzip.compress(clean, mtime=0)):
                with self.assertRaises(ValueError):
                    ep.scrub_archive({"log.gz": blob}, self.scrubber)

    def test_gzip_checks_decoded_utf16_without_nul_bytes(self):
        value = "測試識別"
        scrubber = ep.Scrubber(root=LINUX_ROOT, denylist=[value])
        for encoding in ("utf-16-le", "utf-16-be"):
            raw = ("\ufeff" + value).encode(encoding)
            self.assertNotIn(b"\x00", raw)
            with self.subTest(encoding=encoding), self.assertRaises(ValueError):
                ep.scrub_archive({"log.gz": gzip.compress(raw, mtime=0)}, scrubber)

    def test_compression_cannot_hide_malformed_utf16(self):
        for bom in (b"\xff\xfe", b"\xfe\xff"):
            for payload in (bom + b"x", gzip.compress(bom + b"x", mtime=0)):
                with self.subTest(payload=payload), self.assertRaisesRegex(ValueError, "UTF-16"):
                    ep.scrub_archive({"log": payload}, self.scrubber)

    def test_immutable_filename_cannot_retain_a_superseded_digest(self):
        raw = LINUX_ROOT.encode()
        name = f"logs/{sha(raw).upper()}.txt"
        sums = f"{sha(raw)}  {name}".encode()
        with self.assertRaisesRegex(ValueError, "file name"):
            ep.scrub_archive({name: raw, "SUMS": sums}, self.scrubber)

    def test_denylist_collision_must_not_damage_or_publish_a_checksum(self):
        raw = LINUX_ROOT.encode()
        for digest in (sha(b"unchanged"), sha(b"<repo>")):
            scrubber = ep.Scrubber(root=LINUX_ROOT, denylist=[digest[5:17]])
            with self.subTest(digest=digest), self.assertRaisesRegex(ValueError, "digest"):
                ep.scrub_archive({"raw": raw, "other": b"unchanged",
                                  "SUMS": f"{sha(raw)}  raw\n{sha(b'unchanged')}  other".encode()}, scrubber)

    def test_opaque_manifests_must_not_retain_superseded_hashes(self):
        raw = ("\ufeff" + LINUX_ROOT + "/run").encode("utf-16-le")
        log_manifest = (sha(raw) + "  serial.txt").encode()
        nested = (sha(log_manifest) + "  manifest").encode("utf-16-le")
        for blob in (gzip.compress(log_manifest, mtime=0), gzip.compress(nested, mtime=0),
                     b"\x7fELF" + log_manifest):
            with self.subTest(size=len(blob)), self.assertRaises(ValueError):
                ep.scrub_archive({"serial.txt": raw, "manifest": log_manifest, "opaque": blob}, self.scrubber)

    def test_nul_terminated_checksum_is_rebound_before_opaque_validation(self):
        raw = LINUX_ROOT.encode()
        manifest = (sha(raw) + "  serial.txt\x00").encode()
        out = ep.scrub_archive({"serial.txt": raw, "SUMS": manifest}, self.scrubber)
        self.assertEqual(out.files["SUMS"], (sha(out.files["serial.txt"]) + "  serial.txt\x00").encode())

    def test_unmarked_interleaved_manifest_cannot_keep_a_raw_digest(self):
        raw = LINUX_ROOT.encode()
        for codec in ("utf-16-le", "utf-16-be"):
            manifest = (sha(raw) + "  serial.txt").encode(codec)
            with self.subTest(codec=codec), self.assertRaises(ValueError):
                ep.scrub_archive({"serial.txt": raw, "SUMS": manifest}, self.scrubber)

    def test_unsupported_archive_formats_are_not_published(self):
        raw = LINUX_ROOT.encode()
        for data in (bz2.compress(raw), lzma.compress(raw), b"PK\x03\x04payload", b"\x28\xb5\x2f\xfdpayload"):
            with self.subTest(size=len(data)), self.assertRaises(ValueError):
                ep.scrub_archive({"capture": data}, self.scrubber)

    def test_opaque_utf16_unicode_accounts_and_uppercase_hashes(self):
        raw = LINUX_ROOT.encode()
        for codec in ("utf-16-le", "utf-16-be"):
            path = (S + "home" + S + "üfixture").encode(codec)
            for data in (path, gzip.compress(path, mtime=0), b"\x7fELF!" + path):
                with self.subTest(codec=codec, size=len(data)), self.assertRaises(ValueError):
                    ep.scrub_archive({"capture": data}, self.scrubber)
        for codec in ("utf-8", "utf-16"):
            manifest = (sha(raw).upper() + "  serial.txt").encode(codec)
            out = ep.scrub_archive({"serial.txt": raw, "SUMS": manifest}, self.scrubber)
            self.assertEqual(out.files["SUMS"].decode(codec).split()[0].lower(), sha(out.files["serial.txt"]))
            with self.assertRaises(ValueError):
                ep.scrub_archive({"serial.txt": raw, "capture": gzip.compress(manifest, mtime=0)}, self.scrubber)

    def test_utf16_hash_references_are_rebound(self):
        for codec in ("utf-16-le", "utf-16-be"):
            raw = ("\ufeff" + LINUX_ROOT + "/run").encode(codec)
            sums = ("\ufeff" + sha(raw) + "  serial.txt").encode(codec)
            out = ep.scrub_archive({"serial.txt": raw, "SUMS": sums}, self.scrubber)
            expected = "\ufeff<repo>/run".encode(codec)
            self.assertEqual(out.files["serial.txt"], expected)
            self.assertEqual(out.files["SUMS"], ("\ufeff" + sha(expected) + "  serial.txt").encode(codec))

    def test_unchanged_archive_is_returned_as_is(self):
        files = {"a.txt": b"M1:PASS\n", "b.json": json.dumps({"sha": sha(b"M1:PASS\n")}).encode()}
        out = ep.scrub_archive(files, self.scrubber)
        self.assertEqual(out.files, files)
        self.assertEqual((out.changed, out.rebound), ([], 0))


class TreeAndCli(unittest.TestCase):
    def test_scrub_tree_rejects_links_before_writing_and_keeps_mode(self):
        scrubber = ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            outside = base / "outside.txt"
            outside.write_text(LINUX_HOME + "\n")
            tree = base / "evidence"
            (tree / "0-normal").mkdir(parents=True)
            report = tree / "0-normal" / "result.json"
            report.write_text(json.dumps({"run_directory": LINUX_ROOT + "/build/run/a"}))
            os.chmod(report, 0o600)
            link = tree / "link.txt"
            link.symlink_to(outside)
            before = report.read_bytes()
            with self.assertRaises(ValueError):
                ep.scrub_tree(tree, scrubber)
            self.assertEqual(report.read_bytes(), before)
            self.assertEqual(outside.read_text(), LINUX_HOME + "\n")
            link.unlink()
            result = ep.scrub_tree(tree, scrubber)
            self.assertEqual(result.changed, ["0-normal/result.json"])
            self.assertEqual(json.loads(report.read_text())["run_directory"], "<repo>/build/run/a")
            self.assertEqual(report.stat().st_mode & 0o777, 0o600)
            self.assertEqual(outside.read_text(), LINUX_HOME + "\n")
            link.symlink_to(outside)
            with self.assertRaises(ValueError):
                ep.scrub_tree(link, scrubber)

    def test_shared_file_cannot_rewrite_local_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            tree = base / "stage"
            tree.mkdir()
            source = base / "raw"
            source.write_bytes(LINUX_ROOT.encode())
            os.link(source, tree / "log")
            with self.assertRaises(ValueError):
                ep.scrub_tree(tree, ep.Scrubber(root=LINUX_ROOT))
            self.assertEqual(source.read_bytes(), LINUX_ROOT.encode())

    def test_ambiguous_interleaved_and_malformed_text_refused_before_writes(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)
            source = tree / "first"
            source.write_bytes(LINUX_ROOT.encode())
            for value in (LINUX_ROOT.encode("utf-16-le"), LINUX_ROOT.encode("utf-16-be"),
                          b"\xff\xfeA", b"\xfe\xffA", b"\x7fELF" + LINUX_HOME.encode()):
                with self.subTest(length=len(value)):
                    (tree / "second").write_bytes(value)
                    with self.assertRaises(ValueError):
                        ep.scrub_tree(tree, ep.Scrubber(root=LINUX_ROOT))
                    self.assertEqual(source.read_bytes(), LINUX_ROOT.encode())

    def test_check_reports_failure_without_echoing_path_or_value(self):
        with tempfile.TemporaryDirectory() as tmp, \
                unittest.mock.patch.object(ep.Scrubber, "for_host",
                                  return_value=ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)):
            path = Path(tmp) / (USER + ".json")
            path.write_text(LINUX_ROOT + "/build")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                status = ep.main(["check", str(path)])
            self.assertEqual(status, 1)
            self.assertNotIn(USER, output.getvalue())
            for blob in (gzip.compress(LINUX_ROOT.encode(), mtime=0), b"\x7fELF" + LINUX_ROOT.encode()):
                path.write_bytes(blob)
                with contextlib.redirect_stdout(output):
                    self.assertEqual(ep.main(["check", str(path)]), 1)
                self.assertNotIn(USER, output.getvalue())
                self.assertEqual(path.read_bytes(), blob)
            path.write_text("<repo>/build")
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(ep.main(["check", str(path)]), 0)

    def test_filter_for_logs_sent_to_an_ai_context(self):
        with unittest.mock.patch.object(ep.Scrubber, "for_host",
                               return_value=ep.Scrubber(root=LINUX_ROOT, home=LINUX_HOME)), \
                unittest.mock.patch("sys.stdin", io.TextIOWrapper(
                    io.BytesIO(f"error in {LINUX_ROOT}/tools/run.py\x00\n".encode() + b"\xff"))):
            raw = io.BytesIO()
            output = io.TextIOWrapper(raw)
            with contextlib.redirect_stdout(output):
                self.assertEqual(ep.main(["filter"]), 0)
            output.flush()
        self.assertEqual(raw.getvalue(), b"error in <repo>/tools/run.py\x00\n\xff")

    def test_for_host_uses_the_real_checkout(self):
        with unittest.mock.patch.dict(os.environ, {"HOME": LINUX_HOME}, clear=False):
            os.environ.pop("USERPROFILE", None)
            os.environ.pop("PRIVACY_SCAN_DENYLIST", None)
            scrubber = ep.Scrubber.for_host()
        self.assertEqual(scrubber.text(str(ep.ROOT / "build")), "<repo>/build")
        self.assertEqual(scrubber.text(LINUX_HOME + "/x"), "<home>/x")


class PrivateCapture(unittest.TestCase):
    def test_stage_cli_ignores_non_directory_candidates_in_either_location(self):
        with tempfile.TemporaryDirectory() as tmp:
            build = Path(tmp).resolve()
            reference = Path("run/sample")
            current = build / reference
            current.mkdir(parents=True)
            work = build / "run/older"
            work.mkdir()
            with contextlib.chdir(work):
                for other in (reference.parent, reference):
                    with self.subTest(other=other):
                        other.touch()
                        self.assertEqual(ep.stage_directory(reference, build), current)
                    other.unlink()
                    other.mkdir()
                current.rmdir()
                current.touch()
                self.assertEqual(ep.stage_directory(reference, build), work / reference)

    def test_stage_cli_refuses_two_eligible_targets_for_one_argument(self):
        with tempfile.TemporaryDirectory() as tmp:
            build = Path(tmp).resolve()
            reference = Path("run/sample")
            work = build / "run/older"
            previous = work / reference
            previous.mkdir(parents=True)
            current = build / reference
            with contextlib.chdir(work):
                self.assertEqual(ep.stage_directory(reference, build), previous)
                current.mkdir()
                with self.assertRaisesRegex(ValueError, "ambiguous"):
                    ep.stage_directory(reference, build)
                for path in (current, previous):
                    self.assertEqual(ep.stage_directory(path, build), path)
            with contextlib.chdir(build):
                self.assertEqual(ep.stage_directory(reference, build), current)

    def test_stage_cli_accepts_report_and_legacy_paths_only_within_the_selected_run_tree(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            root = Path.cwd()
            build = root / "custom"
            image = build / "run/sample"
            image.mkdir(parents=True)
            (root / "run/sample").mkdir(parents=True)
            emitted = Path(ep.build_reference(image, build))
            for value in (emitted, image, image.relative_to(root)):
                self.assertEqual(ep.stage_directory(value, build), image)
            for value in (root / emitted, Path("run/../run/sample"), build / "run"):
                with self.assertRaises(ValueError):
                    ep.stage_directory(value, build)

    def test_gate_records_portable_commands_without_changing_the_host_result(self):
        argv = [str(Path(LINUX_HOME) / "bin/python3"), "-B", "check.py"]
        result = subprocess.CompletedProcess(argv, 1, "Ran 2 tests\n", f"{LINUX_ROOT}/file\nFAILED\n")
        with unittest.mock.patch.object(ep.Scrubber, "for_host", return_value=ep.Scrubber(root=LINUX_ROOT)):
            report = ep.host_check_report(result)
        self.assertEqual(report["command"], ["python3", "-B", "check.py"])
        self.assertEqual(report["totals"], ["Ran 2 tests", "FAILED"])
        self.assertEqual(report["exit"], 1)
        self.assertNotIn(USER, json.dumps(report))
        self.assertTrue(result.stderr.startswith(LINUX_ROOT))
        self.assertTrue(result.args[0].startswith(LINUX_HOME))

    def test_validation_failure_never_publishes_raw_gate_files(self):
        import capture_keyring
        import capture_supervisor
        import capture_update
        import capture_volume

        tools = (capture_keyring, capture_supervisor, capture_update, capture_volume)
        for tool, legacy in itertools.product(tools, (False, True)):
            with self.subTest(tool=tool.__name__, legacy=legacy), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp).resolve()
                build = root / "build"
                run = build / "run" / "sample"
                run.mkdir(parents=True)
                name = tool.__name__.removeprefix("capture_")
                dest = root / "docs" / "verification" / "nested" / name
                stage = dict(run_directory=str(run) if legacy else "run/sample", case="normal", stage="normal")
                summary = dict(passed=True, status="completed", source_sha256="fixture", stages=[stage])
                (build / f"{name}-gate.json").write_text(json.dumps(summary))
                (run / "volume.after.img").write_bytes(b"fixture")
                (run / "result.json").write_text(json.dumps(dict(passed=True, source_sha256="fixture",
                                                                 after_sha256=sha(b"fixture"))))
                (run / "stderr.txt").write_bytes(b"")
                log = run / "serial.txt"
                raw = b"\x7fELF" + LINUX_ROOT.encode()
                log.write_bytes(raw)
                with unittest.mock.patch.multiple(tool, ROOT=root, BUILD=build), \
                        unittest.mock.patch.object(sys, "argv", ["capture", "--destination", str(dest)]), \
                        contextlib.redirect_stdout(io.StringIO()):
                    with self.assertRaises(ValueError):
                        tool.main()
                    self.assertFalse(dest.exists())
                    self.assertEqual(log.read_bytes(), raw)
                    log.unlink()
                    other = root / "outside.txt"
                    other.write_bytes(b"outside")
                    log.symlink_to(other)
                    with self.assertRaises(ValueError):
                        tool.main()
                    self.assertFalse(dest.exists())
                    log.unlink()
                    log.write_bytes(LINUX_ROOT.encode())
                    collision = ep.Scrubber(root=LINUX_ROOT, denylist=[sha(b"<repo>")[4:20]])
                    with unittest.mock.patch.object(ep.Scrubber, "for_host", return_value=collision):
                        with self.assertRaisesRegex(ValueError, "checksum"):
                            tool.main()
                    self.assertFalse(dest.exists())
                    self.assertEqual(tool.main(), 0)
                    published = (dest / "0-normal" / "serial.txt").read_bytes()
                    self.assertNotIn(USER.encode(), published)
                    self.assertIn(sha(published), (dest / "SHA256SUMS").read_text())
                    self.assertEqual(log.read_bytes(), LINUX_ROOT.encode())


class Adoption(unittest.TestCase):
    def test_summary_names_the_build_directory_inside_the_checkout(self):
        path = ep.ROOT / "build" / "example" / "gate.json"
        self.assertEqual(ep.report_location(path), "build/example/gate.json")

    def test_refused_power_gate_prints_a_build_relative_report(self):
        with tempfile.TemporaryDirectory() as build:
            result = subprocess.run(
                [sys.executable, "-B", str(TOOLS / "test_power_system.py")],
                env=dict(os.environ, NOS_BUILD_DIR=build, NOS_QEMU_MACHINE="unsupported"),
                capture_output=True, text=True, timeout=30,
            )
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertNotIn(build, result.stdout)
            name = result.stdout.splitlines()[0].split()[-1]
            base = Path(build).resolve()
            if base.is_relative_to(ep.ROOT):
                path = ep.ROOT / name
            else:
                self.assertEqual(name, "<build>/power-system-gate.json")
                path = base / Path(name).relative_to("<build>")
            self.assertEqual(path, base / "power-system-gate.json")
            report = json.loads(path.read_text(encoding="utf-8"))
            self.assertFalse(report["passed"])
            self.assertEqual(report["stages"], [])
            self.assertIn("power-s3 runs only", report["error"])

    def test_every_capture_tool_publishes_through_the_scrubber(self):
        tools = sorted(TOOLS.glob("capture_*.py"))
        self.assertGreaterEqual(len(tools), 10)
        for path in tools + [TOOLS / "run_secure_boot.py"]:
            with self.subTest(tool=path.name):
                self.assertIn("from evidence_paths import", path.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
