"""HOST_ONLY counterexamples for the oracles of tools/run_nvme.py; no native evidence."""
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_nvme as gate


def serial(case: str) -> list[str]:
    return ["BdsDxe: starting", *gate.BOOT, *gate.expected_lines(case), *gate.END]


class Nvme(unittest.TestCase):
    def test_only_the_exact_lines_pass(self):
        for case in gate.CASES:
            good = serial(case)
            gate.check_serial(case, "\n".join(good), 33, False)
            for exit_code, timed_out in ((35, False), (None, True), (33, True)):
                with self.assertRaises(ValueError):
                    gate.check_serial(case, "\n".join(good), exit_code, timed_out)
            for at in range(1, len(good)):
                for bad in (good[:at] + good[at + 1:], good[:at] + [good[at]] + good[at:]):
                    with self.assertRaises(ValueError):
                        gate.check_serial(case, "\n".join(bad), 33, False)

    def test_an_accepted_wrong_disk_fails(self):
        accepted = "\n".join(serial("port-512"))
        for case in (*gate.REFUSED, "flush-error", "two-disks"):
            with self.assertRaises(ValueError):
                gate.check_serial(case, accepted, 33, False)

    def test_the_image_changes_only_where_the_kernel_writes(self):
        for case, sector in (("bus-512", 512), ("bus-4096", 4096)):
            with self.subTest(case=case):
                before = gate.image(case)
                after = gate.expected_image(case, before)
                first, end = gate.FIRST * 512, (gate.FIRST + 17) * 512
                token = gate.TOKEN
                self.assertEqual(token % sector, sector - 512)
                self.assertEqual(before[token:token + 16], b"BARYON-INSTALL-1")
                self.assertEqual(after[token:token + 512], bytes(512))
                for region in (slice(first), slice(end, token), slice(token + 512, None)):
                    self.assertEqual(before[region], after[region])
                written = [after[at:at + 512] for at in range(first, end, 512)]
                rounds = [1, 1, 1, 2, 1, 1, 3, 3, 3, 3, 1, 1, 1, 1, 1, 1, 4]
                self.assertEqual(written, [gate.pattern(gate.FIRST + at, round_) for at, round_ in enumerate(rounds)])
        for case in gate.REFUSED:
            before = gate.image(case)
            self.assertIs(gate.expected_image(case, before), before)

    def test_each_refused_image_differs_in_one_way(self):
        good = gate.image("port-512")
        header = struct.Struct("<8sIIIIQQQQ16sQIII")
        fields = header.unpack_from(good, 512)
        self.assertEqual((fields[0], fields[5], fields[9]), (b"EFI PART", 1, gate.GUID))
        self.assertEqual(header.unpack_from(gate.image("other-disk"), 512)[9], b"synthetic-disk-2")
        self.assertEqual(len(gate.image("other-size")), 2 * len(good))
        self.assertEqual(gate.image("other-sectors")[4096:4104], b"EFI PART")
        damaged = gate.image("damaged-table")
        self.assertEqual([at for at in (*range(1024), *range(len(good) - 512, len(good)))
                          if damaged[at] != good[at]], [552, len(good) - 512 + 40])
        self.assertNotIn(b"EFI PART", gate.image("no-table"))

    def test_only_the_controller_name_changes_on_an_identical_disk(self):
        self.assertEqual(gate.image("other-controller"), gate.image("port-512"))
        original, changed = (gate.qemu_arguments(case, "qemu", "build/run/x", "pc-q35-8.2")
                             for case in ("port-512", "other-controller"))
        self.assertNotEqual(original, changed)
        self.assertEqual([arg.replace("synthetic2", "synthetic") for arg in changed], original)

    def test_the_disk_is_an_image_of_the_run(self):
        for case in gate.CASES:
            args = gate.qemu_arguments(case, "qemu", "build/run/x", "pc-q35-8.2")
            files = [arg for arg in args if "filename" in arg or "file=" in arg]
            self.assertTrue(all("build/run/x/" in arg for arg in files))
            count = sum(arg.startswith("nvme,") for arg in args)
            self.assertEqual(count, {"no-device": 0, "two-disks": 2}.get(case, 1))
            self.assertEqual(any("root-port" in arg for arg in args), case not in ("bus-512", "bus-4096", "no-device"))


if __name__ == "__main__":
    unittest.main()
