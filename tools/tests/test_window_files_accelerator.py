"""Files pilot evidence must match the QEMU argument of every start."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_window_files_projects as files


class FilesAcceleratorTests(unittest.TestCase):
    def test_only_the_requested_argument_pair_is_retained(self):
        for mode in ("tcg,thread=single", "kvm"):
            command = ["qemu", "-machine", "pc", "-accel", mode, "-drive", "private.img"]
            self.assertEqual(files.accelerator_args(command, mode), ["-accel", mode])

    def test_kvm_requires_one_explicit_selection_without_fallback(self):
        for args in ([], ["-accel"], ["-accel", "tcg,thread=single"], ["-accel", "kvm:tcg"],
                     ["-accel", "kvm", "-accel", "tcg"], ["-accel", "kvm", "-accel", "kvm"]):
            with self.subTest(args=args), self.assertRaises(ValueError):
                files.accelerator_args(["qemu", *args], "kvm")
