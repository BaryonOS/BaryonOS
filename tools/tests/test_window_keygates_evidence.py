"""Synthetic host provenance tests; no VM or native gate execution."""
from contextlib import ExitStack, redirect_stdout
import io
import json
from pathlib import Path
import sys
import tempfile
from unittest import TestCase, main
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_key_gates as gates


class WindowKeygatesEvidence(TestCase):
    def setUp(self):
        parent = Path(gates.__file__).resolve().parents[1] / "build/e267"
        parent.mkdir(parents=True, exist_ok=True)
        temporary = tempfile.TemporaryDirectory(dir=parent, prefix="synthetic-")
        self.addCleanup(temporary.cleanup)
        self.build = Path(temporary.name)
        self.esp = self.build / "esp"
        (self.esp / "EFI/BOOT").mkdir(parents=True)
        (self.esp / "kernel.elf").write_bytes(b"synthetic kernel, not executable")
        (self.esp / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"synthetic loader, not executable")
        self.manifest = {
            "kernel_feature": gates.FEATURE, "source_sha256": "a" * 64,
            "kernel": {"sha256": gates.sha256(self.esp / "kernel.elf")},
            "loader": {"sha256": gates.sha256(self.esp / "EFI/BOOT/BOOTX64.EFI")},
        }
        (self.build / "manifest.json").write_text(json.dumps(self.manifest))
        self.rom = self.build / "synthetic-rom.bin"
        self.rom.write_bytes(b"synthetic firmware, not executable")
        # In-memory checker input only, never represented as an emulator log.
        self.synthetic_output = b"\n".join([
            *(f"WINDOW:GATES:RUN:{i}".encode() for i in range(gates.RUNS)),
            *(f"KEYS:OPEN:{i}".encode() for i in range(20)),
            b"WINDOW:STACK_ERASED:SLOT:1", b"WINDOW:GATES:PASS", b"",
        ])

    def run_main(self, *, after=None, before=None, transcript=None):
        original_stage = gates.net.stage

        def stage(directory, bios, vga):
            original_stage(directory, bios, vga)
            if before:
                before(directory)

        def vm(_case, command, directory, _env, _timeout, checker):
            self.assertIn("if=virtio,index=0,format=raw,readonly=on,file=fat:esp", command)
            self.assertEqual(checker, gates.check)
            self.directory = directory
            if after:
                after(directory)
            return {"serial": self.synthetic_output if transcript is None else transcript,
                    "control_error": None, "alive": True, "settle_completed": True,
                    "duration_s": 1.0, "returncode": 0}

        with ExitStack() as stack:
            for target, name, value in (
                (gates, "BUILD", self.build), (gates.net, "BUILD", self.build),
                (gates, "source_hash", lambda: self.manifest["source_sha256"]),
                (gates, "environment", lambda: {"PATH": ""}),
                (gates.net, "firmware", lambda: (self.rom, self.rom)),
                (gates.net, "stage", stage),
                (gates.v, "create_image", lambda path, *_: path.write_bytes(b"synthetic volume")),
            ):
                stack.enter_context(patch.object(target, name, value))
            mocked = stack.enter_context(patch.object(gates.net, "stopped_boot", side_effect=vm))
            stack.enter_context(patch.object(sys, "argv", ["key-gates", "--bios-rom", str(self.rom),
                                                         "--vga-rom", str(self.rom)]))
            stack.enter_context(redirect_stdout(io.StringIO()))
            if before:
                with self.assertRaises(ValueError) as refused:
                    gates.main()
                mocked.assert_not_called()
                return refused.exception
            status = gates.main()
            mocked.assert_called_once()
        report = json.loads((self.build / f"{gates.FEATURE}-report.json").read_text())
        return status, report

    def test_report_binds_private_boot_even_after_global_build_overwrite(self):
        def overwrite_global(_directory):
            (self.esp / "kernel.elf").write_bytes(b"later unrelated global kernel")
            (self.esp / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"later unrelated global loader")
            (self.build / "manifest.json").write_text("{}")

        status, report = self.run_main(after=overwrite_global)
        self.assertEqual(status, 0)
        self.assertTrue(report["passed"] and report["staged_unchanged"])
        self.assertEqual(report["staged_artifacts"], gates.staged_artifacts(self.directory))
        self.assertEqual(report["staged_artifacts"]["esp/kernel.elf"], self.manifest["kernel"]["sha256"])
        self.assertEqual(report["staged_artifacts"]["esp/EFI/BOOT/BOOTX64.EFI"], self.manifest["loader"]["sha256"])
        self.assertNotEqual(report["staged_artifacts"]["esp/kernel.elf"], gates.sha256(self.esp / "kernel.elf"))

    @staticmethod
    def damage(directory, name, action):
        path = directory / name
        if action == "mutate":
            path.write_bytes(path.read_bytes() + b" ")
        else:
            path.unlink()
            if action == "symlink":
                path.symlink_to(directory / "volume.img")

    def test_each_private_input_mutation_missing_or_symlink_prevents_pass(self):
        for name in ("esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI", "build-manifest.json"):
            for action in ("mutate", "missing", "symlink"):
                with self.subTest(name=name, action=action):
                    status, report = self.run_main(after=lambda directory: self.damage(directory, name, action))
                    self.assertEqual(status, 1)
                    self.assertFalse(report["passed"] or report["staged_unchanged"])
                    self.assertEqual(report["error"], "staged boot artifacts changed")

    def test_bad_staged_artifact_refuses_before_launch(self):
        for name in ("esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI", "build-manifest.json"):
            for action in ("mutate", "missing", "symlink"):
                with self.subTest(name=name, action=action):
                    def damage_selected(directory):
                        self.damage(directory, name, action)
                        selected = directory / name
                        if action == "symlink":
                            self.assertTrue(selected.is_symlink())
                        elif action == "missing":
                            self.assertFalse(selected.exists())
                        else:
                            self.assertTrue(selected.read_bytes().endswith(b" "))
                    refused = self.run_main(before=damage_selected)
                    if name == "build-manifest.json":
                        expected = {
                            "mutate": "staged build manifest changed before launch",
                            "missing": "Missing/nonregular FPU artifact",
                            "symlink": "Symlink in FPU artifact path",
                        }[action]
                    elif action == "mutate":
                        expected = f"ESP {name.removeprefix('esp/')} differs from the inspected build manifest"
                    else:
                        expected = ("Linked or special ESP entry" if action == "symlink"
                                    else "ESP must contain exactly the inspected loader and kernel")
                    self.assertEqual(str(refused), expected)

    def test_original_locked_wait_failure_survives_with_or_without_artifact_failure(self):
        failure = b"WINDOW:FAIL:GATES_STUCK:RUN:00000000000000000023:LOCKED:WAIT:COMP_BOOTSTRAP"
        for damaged in (False, True):
            with self.subTest(damaged=damaged):
                after = (lambda directory: self.damage(directory, "esp/kernel.elf", "mutate")) if damaged else None
                status, report = self.run_main(after=after, transcript=failure + b"\n" + self.synthetic_output)
                self.assertEqual(status, 1)
                self.assertFalse(report["passed"])
                self.assertEqual(report["staged_unchanged"], not damaged)
                self.assertEqual(report["error"], failure.decode())


if __name__ == "__main__":
    main()
