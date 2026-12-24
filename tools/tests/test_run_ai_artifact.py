"""HOST_ONLY serial-parser counterexamples for run_ai_artifact; generated text is no native evidence."""
import hashlib
from pathlib import Path
import struct
import sys
import tempfile
import unittest
import unittest.mock
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_ai_artifact as gate
from common import DEVICE_EXECUTION_MARKER, EXPECTED_ACPI_MARKER

DIGEST = "ab" * 32
FLIPPED = "ef" * 32


def fixture(digest=DIGEST, flipped=FLIPPED, private=300, free=49062, edit=None, load=False):
    boot = list(gate.BOOT)
    at = boot.index("KS-02:PASS") + 1
    boot[at:at] = [EXPECTED_ACPI_MARKER, DEVICE_EXECUTION_MARKER]
    values = {"AIART:HOLDER_PRIVATE_FRAMES:#": f"AIART:HOLDER_PRIVATE_FRAMES:{private:020d}",
              "AIART:FREE_FRAMES:#": f"AIART:FREE_FRAMES:{free:020d}"}
    lines = [values.get(line, line) for line in gate.expected_lines(digest, flipped, load)]
    if edit:
        edit(lines)
    return "\n".join(["noise before handoff"] + boot + lines) + "\n"


class Pattern(unittest.TestCase):
    def test_pattern_and_layout_constants(self):
        self.assertEqual(gate.pattern(0), 0xA5A5_5A5A_C3C3_3C3C)
        self.assertEqual(gate.pattern(1), 0x9E37_79B9_7F4A_7C15 ^ 0xA5A5_5A5A_C3C3_3C3C)
        self.assertEqual(gate.LENGTH, 3071 * 4096 + 8)
        self.assertEqual(-(-gate.LENGTH // 4096), gate.PAGES)
        self.assertGreaterEqual(gate.PAGES, gate.USER_QUOTA)
        self.assertEqual(gate.TABLES, 7)
        self.assertEqual(gate.READ_CALLS, 193)

    def test_digest_is_sha256_of_the_little_endian_words(self):
        small = struct.pack("<3Q", gate.pattern(0), gate.pattern(1), gate.pattern(2))
        self.assertEqual(gate.artifact_bytes(24), small)
        self.assertEqual(gate.reference_digest(24), hashlib.sha256(small).hexdigest())
        with self.assertRaises(ValueError):
            gate.artifact_bytes(12)

    def test_disposable_image_contains_only_the_pinned_artifact_extent(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "artifact.img"
            info = gate.create_artifact_disk(path)
            image = path.read_bytes()
            start = gate.ARTIFACT_FIRST_SECTOR * gate.SECTOR_BYTES
            self.assertEqual(image[:start], bytes(start))
            self.assertEqual(image[start:start + 16], struct.pack("<2Q", gate.pattern(0), gate.pattern(1)))
            self.assertEqual(image[start + gate.LENGTH - 8:start + gate.LENGTH],
                             struct.pack("<Q", gate.pattern(gate.LENGTH // 8 - 1)))
            self.assertEqual(image[start + gate.LENGTH:], bytes((-gate.LENGTH) % gate.SECTOR_BYTES))
            self.assertEqual(info["artifact_sha256"], hashlib.sha256(image[start:start + gate.LENGTH]).hexdigest())
            self.assertEqual(info["artifact_sha256"], gate.reference_digest())
            self.assertEqual(info["sector_count"], 24_569)
            self.assertEqual(info["capacity_sectors"], 24_573)
            self.assertEqual(info["bytes"], len(image))
            self.assertEqual(len(image), info["capacity_sectors"] * gate.SECTOR_BYTES)
            self.assertEqual(len(image) % gate.SECTOR_BYTES, 0)

    def test_artifact_image_never_overwrites_an_existing_path(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "artifact.img"
            path.write_bytes(b"existing")
            with self.assertRaises(FileExistsError):
                gate.create_artifact_disk(path)
            self.assertEqual(path.read_bytes(), b"existing")

    def test_generation_1_differs_in_exactly_one_bit_and_generation_2_is_the_reference(self):
        good, flipped = gate.artifact_bytes(), gate.artifact_bytes(flip_word=gate.FLIP_WORD)
        diff = [i for i, (x, y) in enumerate(zip(good, flipped)) if x != y]
        self.assertEqual(diff, [gate.LENGTH - 8])
        self.assertEqual(good[diff[0]] ^ flipped[diff[0]], 1)
        self.assertGreaterEqual(diff[0], 65536)
        first, second = gate.generation_digests()
        self.assertEqual(second, gate.reference_digest())
        self.assertEqual(first, hashlib.sha256(flipped).hexdigest())
        self.assertNotEqual(first, second)


class SerialParser(unittest.TestCase):
    def test_complete_fixture_only_tests_the_parser(self):
        observed = gate.validate_sequence(fixture(), DIGEST, FLIPPED)
        self.assertEqual(observed["holder_private_frames"], 300)
        self.assertEqual(observed["free_frames_after_cleanup"], 49062)

    def test_failed_reordered_truncated_or_extra_output_is_rejected(self):
        def swap(lines):
            i = lines.index("AIART:WRITE_FAULTS:PASS")
            lines[i], lines[i + 1] = lines[i + 1], lines[i]
        bad = [fixture().replace("AIART:PASS", "AIART:FAIL:X"),
               fixture(edit=swap),
               fixture(edit=lambda lines: lines.pop()),
               fixture(edit=lambda lines: lines.append("AIART:PASS")),
               fixture(edit=lambda lines: lines.remove("AIART:DUAL_RIGHT_REFUSED:PASS")),
               fixture(edit=lambda lines: lines.remove("AIART:APP_GRANT_REFUSED:PASS")),
               fixture(edit=lambda lines: lines.remove("AIART:KAT:PASS")),
               fixture().replace("AIART:DIGEST:REFERENCE:", "AIART:DIGEST:TEST_STUB:"),
               fixture().replace("KERNEL:PANIC", "x") + "PANIC\n"]
        for stdout in bad:
            with self.assertRaises(ValueError):
                gate.validate_sequence(stdout, DIGEST, FLIPPED)

    def test_wrong_values_are_rejected(self):
        replacements = [
            (f"AIART:LINK:LINKS:{1:020d}", f"AIART:LINK:LINKS:{2:020d}"),
            (f"AIART:FAULT:CODE:{7:020d}", f"AIART:FAULT:CODE:{6:020d}"),
            (f"AIART:FAULT:CR2:{gate.BASE:020d}", f"AIART:FAULT:CR2:{gate.BASE + 4096:020d}"),
            (f"AIART:ZERO_PAGES:{gate.PAGES:020d}", f"AIART:ZERO_PAGES:{gate.PAGES - 1:020d}"),
            (f"AIART:READ_PLAN_PAGES:{17:020d}", f"AIART:READ_PLAN_PAGES:{16:020d}"),
            (f"AIART:UNLINKS:{5:020d}", f"AIART:UNLINKS:{4:020d}"),
            (f"AIART:UNLINK:CAUSE=CLOSE:LINKS:{0:020d}", f"AIART:UNLINK:CAUSE=CLOSE:LINKS:{1:020d}"),
            (f"AIART:SCANNED_WORDS:{gate.LENGTH // 8:020d}", f"AIART:SCANNED_WORDS:{0:020d}"),
        ]
        for old, new in replacements:
            stdout = fixture()
            self.assertIn(old, stdout)
            with self.assertRaises(ValueError):
                gate.validate_sequence(stdout.replace(old, new, 1), DIGEST, FLIPPED)

    def test_digest_quota_and_free_frames_are_checked(self):
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(digest="cd" * 32), DIGEST, FLIPPED)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(private=gate.USER_QUOTA), DIGEST, FLIPPED)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(free=0), DIGEST, FLIPPED)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(), "AB" * 32, FLIPPED)

    def test_verifier_digests_must_match_the_host_recomputation(self):
        stdout = fixture()
        self.assertIn(f"AIART:VERIFIER_DIGEST:{FLIPPED}", stdout)
        self.assertIn(f"AIART:VERIFIER_DIGEST:{DIGEST}", stdout)
        for bad in (stdout.replace(f"AIART:VERIFIER_DIGEST:{FLIPPED}", f"AIART:VERIFIER_DIGEST:{'00' * 32}"),
                    stdout.replace(f"AIART:VERIFIER_DIGEST:{DIGEST}", f"AIART:VERIFIER_DIGEST:{FLIPPED}"),
                    stdout.replace(f"AIART:VERIFIER_DIGEST:{FLIPPED}", f"AIART:VERIFIER_DIGEST:{DIGEST}")):
            with self.assertRaises(ValueError):
                gate.validate_sequence(bad, DIGEST, FLIPPED)
        with self.assertRaises(ValueError):
            gate.validate_sequence(fixture(flipped=DIGEST), DIGEST, DIGEST)

    def test_fill_markers_belong_to_the_load_profile_only(self):
        gate.validate_sequence(fixture(load=True), DIGEST, FLIPPED, load=True)
        for marker in ("AIART:FILL_REFUSED_WITHOUT_RIGHT:PASS", *gate.FILLING,
                       "AIART:BLOCK_RIGHTS_AND_RANGE:PASS", "AIART:BLOCK_WRITE_FLUSH_DENIED:PASS",
                       f"AIART:BLOCK_READS:{gate.ARTIFACT_READS:020d}"):
            with self.subTest(marker=marker):
                self.assertNotIn(marker, fixture())
                self.assertIn(marker, fixture(load=True))
                for stdout, load in ((fixture(), True), (fixture(load=True), False),
                                     (fixture(load=True, edit=lambda lines: lines.remove(marker)), True)):
                    with self.assertRaises(ValueError):
                        gate.validate_sequence(stdout, DIGEST, FLIPPED, load=load)

    def test_failure_before_the_guarded_run_removes_an_earlier_result(self):
        with tempfile.TemporaryDirectory() as temp:
            stale = Path(temp) / "native-ai-artifact-result.json"
            stale.write_text('{"passed": true}\n')
            with unittest.mock.patch.object(gate, "BUILD", Path(temp)), unittest.mock.patch.object(gate, "ROOT", Path(temp).resolve()), \
                    unittest.mock.patch.object(gate, "private_path", side_effect=lambda path, **_: path), \
                    unittest.mock.patch.object(gate, "source_hash", return_value="0" * 64), \
                    unittest.mock.patch.object(gate, "validate_build", side_effect=ValueError("stale build")):
                with self.assertRaises(ValueError):
                    gate.run_ai_artifact()
            self.assertFalse(stale.exists())


class ReadonlyImage(unittest.TestCase):
    DISK = {"sha256": "11" * 32, "artifact_sha256": DIGEST}
    GUEST = {"artifact_image_readonly": True, "artifact_run_directory_bound": True, "artifact_image_path_bound": True,
             "artifact_image_initial_sha256": "11" * 32, "artifact_image_final_sha256": "11" * 32}

    def test_bound_unchanged_host_image_is_accepted(self):
        gate.check_artifact_image(dict(self.GUEST), dict(self.DISK), DIGEST)

    def test_missing_unbound_changed_or_foreign_image_is_rejected(self):
        for key, value in (("artifact_image_readonly", None), ("artifact_run_directory_bound", False),
                           ("artifact_image_path_bound", False), ("artifact_image_final_sha256", "22" * 32),
                           ("artifact_image_initial_sha256", "22" * 32)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                gate.check_artifact_image({**self.GUEST, key: value}, dict(self.DISK), DIGEST)
        both = {**self.GUEST, "artifact_image_initial_sha256": "22" * 32, "artifact_image_final_sha256": "22" * 32}
        with self.assertRaises(ValueError):
            gate.check_artifact_image(both, dict(self.DISK), DIGEST)
        with self.assertRaises(ValueError):
            gate.check_artifact_image({}, dict(self.DISK), DIGEST)
        with self.assertRaises(ValueError):
            gate.check_artifact_image(dict(self.GUEST), {**self.DISK, "artifact_sha256": FLIPPED}, DIGEST)

    def test_host_image_fits_the_readonly_fixture_size(self):
        import run
        with tempfile.TemporaryDirectory() as temp:
            info = gate.create_artifact_disk(Path(temp) / "artifact.img")
        self.assertEqual(info["bytes"], run.ARTIFACT_IMAGE_BYTES)


if __name__ == "__main__":
    unittest.main()


def weights_fixture(admitted=70000, pool_free=70000, free=40000, edit=None):
    boot = list(gate.BOOT)
    at = boot.index("KS-02:PASS") + 1
    boot[at:at] = [EXPECTED_ACPI_MARKER, DEVICE_EXECUTION_MARKER]
    values = {"AIART:WEIGHTS:ADMITTED:": admitted, "AIART:WEIGHTS:POOL_FREE:": pool_free, "AIART:FREE_FRAMES:": free}
    lines = [line[:-1] + f"{values.get(line[:-1], 7):020d}" if line.endswith(":#") else line
             for line in gate.weights_lines(DIGEST, FLIPPED)]
    if edit:
        edit(lines)
    return "\n".join(boot + lines) + "\n"


class WeightsProfile(unittest.TestCase):
    """L01 R4c: the kernel-filled weight-pool profile (host parser only, no native evidence)."""

    def test_layout_mirrors_the_kernel_constants(self):
        self.assertEqual(gate.WEIGHT_LENGTH, 65534 * 4096 + 8)
        self.assertEqual(gate.WEIGHT_TABLES, 129)
        self.assertEqual(gate.WEIGHT_READ_CALLS, 4097)
        self.assertLessEqual(-(-gate.WEIGHT_LENGTH // gate.READ_CHUNK), 4096)  # kernel READALL bound

    def test_weights_digest_matches_the_artifact_bytes(self):
        for length, flip in ((24, None), (24, 2), (4096 * 3 + 8, 1536)):
            with self.subTest(length=length, flip=flip):
                self.assertEqual(gate.weights_digest(length, flip),
                                 hashlib.sha256(gate.artifact_bytes(length, flip)).hexdigest())

    def test_complete_weights_fixture_only_tests_the_parser(self):
        observed = gate.validate_sequence(weights_fixture(), DIGEST, FLIPPED, weights=True)
        self.assertEqual(observed["weights_admitted"], 70000)
        self.assertEqual(observed["read_calls"], 4097)

    def test_weights_counterexamples_are_rejected(self):
        def drop(marker):
            return lambda lines: lines.remove(marker)
        bad = [weights_fixture(admitted=gate.WEIGHT_PAGES - 1, pool_free=gate.WEIGHT_PAGES - 1),
               weights_fixture(pool_free=69999), weights_fixture(free=0),
               weights_fixture(edit=drop("AIART:WEIGHTS_MAP_UNVERIFIED_REFUSED:PASS")),
               weights_fixture(edit=drop("AIART:WEIGHTS_REJECTED_NOT_MAPPED:PASS")),
               weights_fixture(edit=drop(f"AIART:UNMAP:LINKS:{0:020d}")),
               weights_fixture().replace(f"AIART:WEIGHTS:VERIFIER_DIGEST:{FLIPPED}", f"AIART:WEIGHTS:VERIFIER_DIGEST:{DIGEST}"),
               weights_fixture().replace(f"QUOTA:{gate.WEIGHT_PAGES:020d}", f"QUOTA:{gate.WEIGHT_PAGES + 1:020d}"),
               weights_fixture(edit=lambda lines: lines.append("M1:PASS"))]
        for stdout in bad:
            with self.assertRaises(ValueError):
                gate.validate_sequence(stdout, DIGEST, FLIPPED, weights=True)
        with self.assertRaises(ValueError):  # the base parser never accepts the weights sequence
            gate.validate_sequence(weights_fixture(), DIGEST, FLIPPED)

    def test_load_and_weights_are_exclusive(self):
        with self.assertRaises(ValueError):
            gate.run_ai_artifact(load=True, weights=True)


class PinnedImageCommand(unittest.TestCase):
    """The load profile's fd-pinned QEMU command is bound exactly, or refused."""

    def check(self, report: dict) -> str:
        import run_fpu
        run_fpu.BUILD.mkdir(parents=True, exist_ok=True)  # a fresh checkout has no build/ yet
        with tempfile.TemporaryDirectory(dir=run_fpu.BUILD) as build:
            run = Path(build) / "run" / "native-ai-artifact-load-x"
            run.mkdir(parents=True)
            base = {"raw_qemu_exit": 33, "timed_out": False, "passed": True, "expected_exit": 33,
                    "artifact_binding_passed": True, "required_markers": ["A"],
                    "forbidden_markers": list(run_fpu.FORBIDDEN), "source_fingerprint_version": 3,
                    "source_sha256": "f", "run_directory": str(run),
                    "profile": "development-package; m/qemu64/TCG/1CPU/256MiB",
                    "qemu_version": "QEMU emulator version 8", "artifact_image_readonly": True,
                    "artifact_image_path_bound": True, "artifact_run_directory_bound": True}
            qemu = "/nonexistent/bin/qemu-system-x86_64"
            d, i = report.pop("fds", ("3", "7"))
            command = [qemu, "-machine", "m", "-accel", "tcg,thread=single", "-cpu", "qemu64", "-smp", "1",
                       "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none", "-serial", "stdio",
                       "-nic", "none", "-no-reboot",
                       "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file=/proc/self/fd/{d}/OVMF_CODE.fd",
                       "-drive", f"if=pflash,unit=1,format=raw,file=/proc/self/fd/{d}/OVMF_VARS.fd",
                       "-drive", f"if=virtio,index=0,format=raw,readonly=on,file=fat:/proc/self/fd/{d}/esp",
                       "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04"]
            if i is not None:
                command += ["-drive", f"if=none,id=artifact-test,format=raw,readonly=on,file=/proc/self/fd/{i}",
                            "-device", "virtio-blk-pci,drive=artifact-test,id=artifactblk,addr=0x5,"
                            "disable-legacy=on,num-queues=1,queue-size=8,serial=NOS-ARTIFACT-TEST"]
            base.update(command=command)
            base.update(report)
            with self.assertRaises(ValueError) as caught:
                run_fpu.check_guest_run(base, {"expected": {}}, "f", "m", qemu, Path(build), ("A",),
                                        artifact_image=True)
            return str(caught.exception)

    def test_exact_pinned_command_passes_the_command_check(self):
        # Passes the command check and fails only later, on the fixture's absent guest artifacts.
        self.assertEqual(self.check({}), "Unexpected guest artifact set")

    def test_missing_image_equal_fds_or_unbound_flags_are_refused(self):
        for report in ({"fds": ("3", None)}, {"fds": ("3", "3")}, {"artifact_image_path_bound": False},
                       {"artifact_run_directory_bound": None}):
            self.assertIn("not bound", self.check(report))
