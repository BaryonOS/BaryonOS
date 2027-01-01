"""A fault-injected disposable store never replaces another QEMU drive."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_product_boot as runner


class Halves(unittest.TestCase):
    def test_every_case_runs_in_exactly_one_half(self):
        every = sorted((runner.CASES | runner.CHAINS).keys() - {runner.ENFORCING})
        first, second = (runner.chosen(None, half) for half in (1, 2))
        self.assertEqual(sorted(first + second), every)
        self.assertLessEqual(len(first) - len(second), 1)
        self.assertEqual(sorted(runner.chosen(None, None)), every)
        self.assertEqual(runner.chosen(["absent"], None), ["absent"])
        for other in (["--case", "absent"], ["--enforcing"]):
            with patch.object(sys, "argv", ["run", "--half", "1", *other]), patch("sys.stderr"), \
                    self.assertRaises(SystemExit):
                runner.main()


class StoreDrive(unittest.TestCase):
    def test_default_and_exact_store_replacement_preserve_all_other_arguments(self):
        base = ["qemu", "-drive", "if=pflash,file=vars.fd", "-drive", "if=none,id=store,file=store.img",
                "-drive", "if=none,id=store-other,file=other.img"]
        override = "if=none,id=store,driver=blkdebug,image.file.filename=store.img"
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "esp-strict").mkdir()
            code = root / "code.fd"
            code.touch()
            with patch.object(runner, "ROOT", root), patch.object(runner, "OUT", root), \
                    patch.object(runner, "firmware", return_value=(code, None)), \
                    patch.object(runner.ru, "qemu_command", side_effect=lambda *_: base.copy()), \
                    patch.object(runner.ru, "execute", return_value=(33, "out", "", False, None, None)) as execute:
                for selected in (None, override):
                    runner.boot("host", "strict", root, "qemu", {}, store=selected)
                    expected = base.copy()
                    expected[4] = selected or base[4]
                    self.assertEqual(execute.call_args.args[0], expected)
                    self.assertEqual(execute.call_args.kwargs, dict(timeout=runner.TIMEOUT))
                for command in (base[:3], base + ["-drive", "id=store,file=duplicate.img"],
                                ["qemu", "-drive", "if=none,id=store-other,file=store.img"]):
                    with patch.object(runner.ru, "qemu_command", return_value=command), self.assertRaises(ValueError):
                        runner.boot("host", "strict", root, "qemu", {}, store=override)
                for invalid in ("if=none,id=other", "id=store,file=host.img", "if=none,id=store,id=store",
                                "if=none,id=store,id=other"):
                    with self.assertRaises(ValueError):
                        runner.boot("host", "strict", root, "qemu", {}, store=invalid)
                self.assertEqual(execute.call_count, 2)


class SeedPreparation(unittest.TestCase):
    def test_seed_uses_the_same_healthy_kernel_and_test_loader_as_full_preparation(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            kernel = root / "x86_64-unknown-none/release/os-kernel"
            kernel.parent.mkdir(parents=True)
            esp = root / "esp"
            esp.mkdir()

            def build(loader, feature, label):
                (esp / "loader").write_text(loader + " TEST:LOADER_ANCHORS")
                kernel.write_text(feature or loader)
                return {"loader_feature": loader}

            def sign(env, operation, *args):
                image = Path(args[args.index("--image") + 1])
                Path(args[args.index("--out") + 1]).write_bytes(image.read_bytes())

            out = root / "out"
            with patch.object(runner, "OUT", out), patch.object(runner, "TARGET", root), \
                    patch.object(runner, "BUILD", root), patch.object(runner, "DESKTOP_IMAGE", 64), \
                    patch("build.build", side_effect=build) as compile_image, \
                    patch.object(runner.ru, "update_tool", side_effect=sign):
                runner.prepare({})
                self.assertEqual(compile_image.call_count, len(runner.LOADERS) + 1)
                self.assertEqual((out / "k2.elf").read_text(), "test-panic")
                self.assertEqual((out / "k1.elf").read_text(), "enroll-file-test")
                self.assertEqual((out / "esp-test/loader").read_text(), "signed-boot-test TEST:LOADER_ANCHORS")
                self.assertEqual((out / "r3.bin").stat().st_size, 64)
                needed = {p: (out / p).read_bytes() for p in ("k1.elf", "m1.bin", "esp-test/loader")}
                compile_image.reset_mock()
                runner.prepare({}, seed_only=True)
                self.assertEqual(compile_image.call_count, 2)
                self.assertEqual({p: (out / p).read_bytes() for p in needed}, needed)
                self.assertEqual({p.name for p in out.iterdir()}, {"esp-test", "esp-product", "k1.elf", "m1.bin"})
                compile_image.side_effect = None
                compile_image.return_value = {"loader_feature": "wrong"}
                with self.assertRaisesRegex(ValueError, "unexpected build profile"):
                    runner.prepare({}, seed_only=True)
                compile_image.side_effect = build
                (esp / "kernel.elf").touch()
                with self.assertRaisesRegex(ValueError, "unsigned kernel"):
                    runner.prepare({}, seed_only=True)
