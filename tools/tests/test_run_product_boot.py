"""A fault-injected disposable store never replaces another QEMU drive."""
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_product_boot as runner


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
