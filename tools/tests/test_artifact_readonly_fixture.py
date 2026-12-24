"""R3c TEST image: confinement, exclusive fixture and read-only backend."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run


class ArtifactReadonlyFixtureTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.build = self.root / "build"
        self.input_dir = self.build / "run" / "input"
        self.input_dir.mkdir(parents=True)
        self.image = self.input_dir / "image.raw"
        with self.image.open("wb") as f:
            f.truncate(run.ARTIFACT_IMAGE_BYTES)
        self.root_patch = unittest.mock.patch.object(run, "ROOT", self.root)
        self.build_patch = unittest.mock.patch.object(run, "BUILD", self.build)
        self.root_patch.start()
        self.build_patch.start()
        self.addCleanup(self.root_patch.stop)
        self.addCleanup(self.build_patch.stop)

    def snapshot(self, image):
        directory = os.open(self.root, os.O_RDONLY | os.O_DIRECTORY)
        try:
            descriptor, digest = run.snapshot_artifact_image(image, directory)
            os.close(descriptor)
            return digest
        finally:
            os.close(directory)

    def test_regular_image_is_snapshotted(self):
        digest = self.snapshot(self.image)
        self.assertEqual(digest, run.sha256(self.image))
        self.assertEqual((self.root / "artifact-image.raw").stat().st_size, run.ARTIFACT_IMAGE_BYTES)

    def test_escaping_symlink_hardlink_and_wrong_size_refused(self):
        outside = self.root / "outside.raw"
        outside.write_bytes(b"outside")
        file_link = self.input_dir / "file-link"
        file_link.symlink_to(self.image)
        directory_link = self.build / "run" / "dir-link"
        directory_link.symlink_to(self.input_dir, target_is_directory=True)
        fifo = self.input_dir / "fifo"
        os.mkfifo(fifo)
        hard_link = self.input_dir / "hard-link"
        os.link(self.image, hard_link)
        for path in (outside, file_link, directory_link / "image.raw", self.image, self.input_dir, fifo):
            with self.subTest(path=path), self.assertRaises((ValueError, OSError)):
                self.snapshot(path)
        hard_link.unlink()
        self.image.write_bytes(b"small")
        with self.assertRaises(ValueError):
            self.snapshot(self.image)

    def test_build_ancestor_symlink_is_refused(self):
        relocated = self.root / "relocated"
        self.build.rename(relocated)
        self.build.symlink_to(relocated, target_is_directory=True)
        with self.assertRaises((ValueError, OSError)):
            self.snapshot(self.image)

    def test_growing_input_is_rejected_with_bounded_snapshot(self):
        original_read = os.read
        extended = False
        def grow_once(fd, count):
            nonlocal extended
            chunk = original_read(fd, count)
            if not extended:
                extended = True
                with self.image.open("ab") as f:
                    f.write(b"extra")
            return chunk
        with unittest.mock.patch.object(run.os, "read", side_effect=grow_once), self.assertRaises(ValueError):
            self.snapshot(self.image)
        self.assertLessEqual((self.root / "artifact-image.raw").stat().st_size, run.ARTIFACT_IMAGE_BYTES)

    def test_conflicting_fixture_is_refused_before_qemu(self):
        for kwargs in ({"m5_case": "read"}, {"volume_variant": "empty"},
                       {"xhci_case": "fault"}, {"s3_case": "cycles"},
                       {"tpm_socket": "socket"}, {"cpus": 2}):
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                run.run_guest(artifact_readonly_image=self.image, **kwargs)

    def test_ai_memory_profile_is_artifact_only(self):
        # B-R4-5: only the explicit weights profile may omit the artifact image.
        for kwargs, reason in (
            ({}, "1536 MiB is reserved"),
            ({"m5_case": "read"}, "1536 MiB is reserved"),
            ({"xhci_case": "fault"}, "xHCI DMA cases require"),
            ({"s3_case": "cycles"}, "ACPI S3 requires"),
        ):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, reason):
                run.run_guest(memory_mib=run.AI_MEMORY_MIB, **kwargs)

    def test_ai_memory_profile_stays_single_cpu(self):
        # native-smp stays excluded until the retained-range bounds from #939 are extended.
        for kwargs, reason in (
            ({"cpus": 2}, "artifact image requires the isolated single-CPU"),
            ({"tcg_threads": "multi"}, "artifact image requires the isolated single-CPU"),
            ({"virtio_rng": True}, "virtio-rng is an opt-in of the TPM loader fixture only"),
        ):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, reason):
                run.run_guest(artifact_readonly_image=self.image,
                              memory_mib=run.AI_MEMORY_MIB, **kwargs)

    def test_weights_profile_memory_stays_single_cpu(self):
        # L01 R4c: the kernel-filled weights profile may use 1536 MiB without an image, on one CPU only.
        for kwargs in ({"cpus": 2}, {"tcg_threads": "multi"}):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, "1536 MiB"):
                run.run_guest("native-ai-artifact-weights", memory_mib=run.AI_MEMORY_MIB, **kwargs)

    def test_weights_profile_memory_refuses_other_fixtures(self):
        # The weights label alone must not admit 1536 MiB for TPM, M5, RTC, ACPI, reboot or volume runs.
        for kwargs in ({"tpm_socket": "socket"}, {"m5_case": "read"}, {"m5_seed": 1},
                       {"rtc_base": "2026-01-01T00:00:00"}, {"acpi_tables": ("t",)},
                       {"reboot_on_reset": True}, {"volume_variant": "seeded"}):
            with self.subTest(kwargs=kwargs), self.assertRaisesRegex(ValueError, "1536 MiB"):
                run.run_guest("native-ai-artifact-weights", memory_mib=run.AI_MEMORY_MIB, **kwargs)

    def test_other_memory_sizes_refused_with_artifact_image(self):
        for memory in (128, 512, 1024, 1535, 1537, 2048, True, "1536", 1536.0):
            with self.subTest(memory=memory), self.assertRaises(ValueError):
                run.run_guest(artifact_readonly_image=self.image, memory_mib=memory)

    def test_ai_memory_profile_reaches_qemu_and_report(self):
        esp = self.build / "esp"
        esp.mkdir()
        (esp / "kernel.elf").write_bytes(b"kernel")
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        calls = []
        def execute(args, **kwargs):
            if args[0] == "git":
                return subprocess.CompletedProcess(args, 0, stdout="head\n", stderr="")
            calls.append(args)
            return subprocess.CompletedProcess(args, 33, stdout=b"OK\n", stderr=b"")
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             unittest.mock.patch.object(run, "source_hash", return_value="source"), \
             unittest.mock.patch.object(run.subprocess, "check_output", return_value="qemu test"), \
             unittest.mock.patch.object(run.subprocess, "run", side_effect=execute):
            report = run.run_guest(artifact_readonly_image=self.image, required_markers=("OK",),
                                   memory_mib=run.AI_MEMORY_MIB)
        args = calls[0]
        self.assertEqual(args[args.index("-m") + 1], "1536M")
        self.assertEqual(args[args.index("-smp") + 1], "1")
        self.assertIn("/1CPU/1536MiB", report["profile"])
        self.assertTrue(report["passed"])

    def test_traversal_label_refused_before_directory_creation(self):
        esp = self.build / "esp"
        esp.mkdir()
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        before = set(self.root.rglob("*"))
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             self.assertRaises(ValueError):
            run.run_guest("../escape", artifact_readonly_image=self.image)
        self.assertEqual(set(self.root.rglob("*")), before)

    def test_run_dir_symlink_refused_before_any_directory_creation(self):
        outside = self.root / "outside"
        outside.mkdir()
        (self.build / "run").rename(self.build / "old-run")
        (self.build / "run").symlink_to(outside, target_is_directory=True)
        esp = self.build / "esp"
        esp.mkdir()
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             self.assertRaises((ValueError, OSError)):
            run.run_guest(artifact_readonly_image=self.image)
        self.assertEqual(list(outside.iterdir()), [])

    def test_snapshot_descriptor_survives_path_swap(self):
        directory = os.open(self.root, os.O_RDONLY | os.O_DIRECTORY)
        try:
            descriptor, digest = run.snapshot_artifact_image(self.image, directory)
            try:
                (self.root / "artifact-image.raw").rename(self.root / "original.raw")
                (self.root / "artifact-image.raw").write_bytes(b"replacement")
                self.assertEqual(run._fd_sha256(descriptor), digest)
                self.assertNotEqual(run.sha256(self.root / "artifact-image.raw"), digest)
            finally:
                os.close(descriptor)
        finally:
            os.close(directory)

    def test_guest_command_is_readonly_and_mutation_fails_report(self):
        esp = self.build / "esp"
        esp.mkdir()
        (esp / "kernel.elf").write_bytes(b"kernel")
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        calls = []
        def execute(args, **kwargs):
            if args[0] == "git":
                return subprocess.CompletedProcess(args, 0, stdout="head\n", stderr="")
            calls.append((args, kwargs))
            descriptor = kwargs["pass_fds"][0]
            with open(f"/proc/self/fd/{descriptor}", "r+b") as f:
                f.write(b"tamper")
            return subprocess.CompletedProcess(args, 33, stdout=b"OK\n", stderr=b"")
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             unittest.mock.patch.object(run, "source_hash", return_value="source"), \
             unittest.mock.patch.object(run.subprocess, "check_output", return_value="qemu test"), \
             unittest.mock.patch.object(run.subprocess, "run", side_effect=execute):
            report = run.run_guest(artifact_readonly_image=self.image, required_markers=("OK",))
        drive = next(x for x in calls[0][0] if x.startswith("if=none,id=artifact-test"))
        self.assertIn("readonly=on", drive)
        self.assertIn(f"file=/proc/self/fd/{calls[0][1]['pass_fds'][0]}", drive)
        self.assertTrue(any("drive=artifact-test" in x and "addr=0x5" in x for x in calls[0][0]))
        self.assertFalse(report["passed"])
        self.assertNotEqual(report["artifact_image_initial_sha256"], report["artifact_image_final_sha256"])

    def test_image_path_swap_fails_even_if_pinned_bytes_unchanged(self):
        esp = self.build / "esp"
        esp.mkdir()
        (esp / "kernel.elf").write_bytes(b"kernel")
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        def execute(args, **kwargs):
            if args[0] == "git":
                return subprocess.CompletedProcess(args, 0, stdout="head\n", stderr="")
            image = next(self.build.glob("run/smoke-*/artifact-image.raw"))
            image.rename(image.with_name("moved.raw"))
            image.write_bytes(b"replacement")
            return subprocess.CompletedProcess(args, 33, stdout=b"OK\n", stderr=b"")
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             unittest.mock.patch.object(run, "source_hash", return_value="source"), \
             unittest.mock.patch.object(run.subprocess, "check_output", return_value="qemu test"), \
             unittest.mock.patch.object(run.subprocess, "run", side_effect=execute):
            report = run.run_guest(artifact_readonly_image=self.image, required_markers=("OK",))
        self.assertEqual(report["artifact_image_initial_sha256"], report["artifact_image_final_sha256"])
        self.assertFalse(report["artifact_image_path_bound"])
        self.assertFalse(report["passed"])

    def test_run_directory_swap_fails_and_does_not_write_outside(self):
        esp = self.build / "esp"
        esp.mkdir()
        (esp / "kernel.elf").write_bytes(b"kernel")
        code, variables = self.root / "code.fd", self.root / "vars.fd"
        code.write_bytes(b"code")
        variables.write_bytes(b"vars")
        outside = self.root / "outside"
        outside.mkdir()
        def execute(args, **kwargs):
            if args[0] == "git":
                return subprocess.CompletedProcess(args, 0, stdout="head\n", stderr="")
            run_path = next(self.build.glob("run/smoke-*"))
            run_path.rename(self.build / "run" / "relocated")
            run_path.symlink_to(outside, target_is_directory=True)
            return subprocess.CompletedProcess(args, 33, stdout=b"OK\n", stderr=b"")
        with unittest.mock.patch.object(run, "environment", return_value={"PATH": "/bin"}), \
             unittest.mock.patch.object(run.shutil, "which", return_value="/bin/qemu-system-x86_64"), \
             unittest.mock.patch.object(run, "firmware", return_value=(code, variables)), \
             unittest.mock.patch.object(run, "qemu_machine", return_value="pc-q35-8.2"), \
             unittest.mock.patch.object(run, "source_hash", return_value="source"), \
             unittest.mock.patch.object(run.subprocess, "check_output", return_value="qemu test"), \
             unittest.mock.patch.object(run.subprocess, "run", side_effect=execute):
            report = run.run_guest(artifact_readonly_image=self.image, required_markers=("OK",))
        self.assertFalse(report["passed"])
        self.assertFalse(report["artifact_run_directory_bound"])
        self.assertEqual(list(outside.iterdir()), [])

    @unittest.skipUnless(shutil.which("qemu-io"), "qemu-io unavailable")
    def test_qemu_readonly_backend_refuses_write(self):
        before = run.sha256(self.image)
        descriptor = os.open(self.image, os.O_RDONLY)
        try:
            result = subprocess.run(["qemu-io", "-r", "-f", "raw", "-c", "write 0 512",
                                     f"/proc/self/fd/{descriptor}"], pass_fds=(descriptor,),
                                    capture_output=True, text=True, check=False)
        finally:
            os.close(descriptor)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("read-only", result.stderr.lower())
        self.assertEqual(before, run.sha256(self.image))


if __name__ == "__main__":
    unittest.main()
