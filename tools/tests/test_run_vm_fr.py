"""Host checks for the VM-FR machine-shape probe; no QEMU execution."""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_vm_fr

ROOT = Path(__file__).resolve().parents[2]
RUN_REL = "build/run/vm-fr-test"
SOCKET_REL = "build/tpm/test/ctrl.sock"


def option_values(args, option):
    return [args[i + 1] for i, value in enumerate(args) if value == option]


class VmFrProfile(unittest.TestCase):
    def setUp(self):
        self.args = run_vm_fr.qemu_args("qemu-system-x86_64", RUN_REL, SOCKET_REL)

    def test_machine_shape_matches_full_test_release(self):
        text = (ROOT / "docs/FULL-TEST-RELEASE.md").read_text(encoding="utf-8")
        profile = " ".join(text[text.index("`VM-FR` is the planned"):text.index("`HW-FR` and `HW-AI`")].split())
        for phrase in (f"`{run_vm_fr.MACHINE}`", f"`{run_vm_fr.CPU}`", "one vCPU/TCG",
                       f"{run_vm_fr.MEMORY_MIB >> 10} GiB RAM",
                       f"sparse {run_vm_fr.SYSTEM_DISK_BYTES >> 30} GiB disk",
                       "virtio-blk/rng/net/snd", "TPM 2.0 CRB uses separate swTPM state"):
            self.assertIn(phrase, profile)
        self.assertEqual(option_values(self.args, "-machine"), [run_vm_fr.MACHINE])
        self.assertEqual(option_values(self.args, "-cpu"), [run_vm_fr.CPU])
        self.assertEqual(option_values(self.args, "-smp"), ["1"])
        self.assertEqual(option_values(self.args, "-accel"), ["tcg,thread=single"])
        self.assertEqual(option_values(self.args, "-m"), ["8192M"])

    def test_full_hd_changes_only_installer_video_memory(self):
        args = ("qemu-system-x86_64", RUN_REL, SOCKET_REL)
        with self.assertRaises(ValueError):
            run_vm_fr.qemu_args(*args, full_hd=True)
        for memory in run_vm_fr.MEMORY_CHOICES:
            expected = run_vm_fr.qemu_args(*args, memory, installer=True)
            self.assertEqual(expected.count("VGA,vgamem_mb=4"), 1)
            expected[expected.index("VGA,vgamem_mb=4")] = "VGA,vgamem_mb=16"
            self.assertEqual(run_vm_fr.qemu_args(*args, memory, installer=True, full_hd=True), expected)

    def test_installer_replaces_only_boot_media_and_console(self):
        for memory in run_vm_fr.MEMORY_CHOICES:
            with self.subTest(memory=memory):
                default = run_vm_fr.qemu_args("qemu-system-x86_64", RUN_REL, SOCKET_REL, memory)
                actual = run_vm_fr.qemu_args("qemu-system-x86_64", RUN_REL, SOCKET_REL, memory, installer=True)
                serial = default.index("-serial")
                self.assertEqual(default[serial + 1], "stdio")
                default[serial + 1:serial + 2] = [f"file:{RUN_REL}/serial.txt", "-qmp", "stdio"]
                boot = default.index(f"if=virtio,index=0,format=raw,readonly=on,file=fat:{RUN_REL}/esp")
                default[boot:boot + 1] = [
                    f"if=none,id=medium,format=raw,file={RUN_REL}/medium.img",
                    "-device", "qemu-xhci,id=usb,addr=0x9",
                    "-device", "usb-storage,id=stick,bus=usb.0,drive=medium,removable=on,bootindex=0",
                ]
                self.assertEqual(actual, default)
                self.assertIn("virtio-blk-pci,drive=system,addr=0x5,disable-legacy=on,serial=NOS-VMFR-SYSTEM", actual)

    def test_memory_option_is_pinned(self):
        args = run_vm_fr.qemu_args("qemu-system-x86_64", RUN_REL, SOCKET_REL, 2048)
        self.assertEqual(option_values(args, "-m"), ["2048M"])
        self.assertEqual([a for a in args if a != "2048M"], [a for a in self.args if a != "8192M"])
        self.assertEqual(run_vm_fr.MEMORY_CHOICES, (2048, 8192))
        for bad in ("1024", "4096", "x"):
            with self.subTest(bad), self.assertRaises(SystemExit):
                run_vm_fr.main(["--memory-mib", bad])

    def test_device_set(self):
        devices = [value.split(",")[0] for value in option_values(self.args, "-device")]
        self.assertEqual(devices, ["isa-debug-exit", "VGA", "virtio-blk-pci", "virtio-rng-pci",
                                   "virtio-net-pci", "virtio-sound-pci", "tpm-crb"])
        self.assertEqual(option_values(self.args, "-tpmdev"), ["emulator,id=tpm0,chardev=tpmsock"])
        self.assertEqual(option_values(self.args, "-chardev"), [f"socket,id=tpmsock,path={SOCKET_REL}"])

    def test_no_egress_and_only_disposable_files(self):
        self.assertEqual(option_values(self.args, "-netdev"), ["user,id=net0,restrict=on"])
        self.assertNotIn("-nic", self.args)
        self.assertIn("-nodefaults", self.args)
        files = [part.split("=", 1)[1].removeprefix("fat:")
                 for value in option_values(self.args, "-drive")
                 for part in value.split(",") if part.startswith("file=")]
        self.assertEqual(len(files), 4)
        for path in files:
            self.assertTrue(path.startswith(RUN_REL + "/"), path)

    def test_system_disk_is_sparse_and_never_reused(self):
        with tempfile.TemporaryDirectory() as directory:
            disk = Path(directory) / "system.img"
            run_vm_fr.create_system_disk(disk)
            info = disk.stat()
            self.assertEqual(info.st_size, 32 << 30)
            self.assertLess(info.st_blocks * 512, 1 << 20)
            with self.assertRaises(FileExistsError):
                run_vm_fr.create_system_disk(disk)

    def test_failed_probe_keeps_launch_path_out_of_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            build = root / "out"
            (build / "esp").mkdir(parents=True)
            qemu = str(root / "bin/qemu-system-x86_64")
            with patch.multiple(run_vm_fr, ROOT=root, BUILD=build), \
                    patch.object(run_vm_fr.shutil, "which", return_value=qemu), \
                    patch.object(run_vm_fr, "firmware", return_value=(Path(__file__),) * 2), \
                    patch.object(run_vm_fr, "backend") as backend, \
                    patch.object(run_vm_fr.subprocess, "check_output", return_value="version"), \
                    patch.object(run_vm_fr.subprocess, "run") as launch, patch("builtins.print") as output:
                backend.return_value.__enter__.return_value = build / "ctrl.sock"
                launch.return_value = run_vm_fr.subprocess.CompletedProcess([], 1, b"", b"error")
                self.assertEqual(run_vm_fr.main([]), 1)
            self.assertEqual(launch.call_args.args[0][0], qemu)
            report, = build.glob("run/*/report.json")
            saved = json.loads(report.read_text())
            self.assertFalse(saved["pass"])
            self.assertEqual(saved["command"][0], Path(qemu).name)
            self.assertEqual(saved["serial"], (report.parent / "serial.txt").relative_to(root).as_posix())
            self.assertNotIn(str(root), str(output.call_args))

    def test_verdict(self):
        good = "BOOT:EBS_OK\nKERNEL:ENTRY\nBOOTINFO:OK\nM1:PASS\n"
        self.assertEqual(run_vm_fr.verdict(33, good, False), (True, None))
        self.assertEqual(run_vm_fr.verdict(35, "M1:FAIL:IMAGE_RANGE\n", False),
                         (False, "M1:FAIL:IMAGE_RANGE"))
        self.assertEqual(run_vm_fr.verdict(None, good, True), (False, "timeout"))
        self.assertEqual(run_vm_fr.verdict(0, good, False), (False, "exit 0"))


if __name__ == "__main__":
    unittest.main()
