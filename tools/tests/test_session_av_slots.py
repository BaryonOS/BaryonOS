"""HOST_ONLY session-candidate PCI slot plan for xHCI and virtio-snd; not native evidence."""
from pathlib import Path
import re
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run

REPOSITORY = Path(__file__).resolve().parents[2]


def device_slots(args):
    slots = {}
    for flag, value in zip(args, args[1:]):
        if flag != "-device":
            continue
        match = re.search(r"addr=(?:0x)?([0-9a-f]+)(?:\.0)?(?:,|$)", value)
        if match:
            slots[value.split(",")[0]] = int(match.group(1), 16)
    return slots


class SessionSlotPlan(unittest.TestCase):
    def test_new_devices_take_their_fixed_free_slots(self):
        slots = device_slots(run.session_av_devices("run"))
        self.assertEqual(slots, {"qemu-xhci": 0x7, "virtio-sound-pci": 0x8})
        self.assertEqual(run.SESSION_FIXED_SLOTS[0x7], "xHCI")
        self.assertEqual(run.SESSION_FIXED_SLOTS[0x8], "virtio-snd")

    def test_no_collision_with_the_window_session_line(self):
        source = (REPOSITORY / "tools/run_window_session.py").read_text()
        existing = {int(n, 16) for n in re.findall(r"addr=0x([0-9a-f]+),", source)}
        self.assertEqual(existing, {0x5, 0x6})
        self.assertFalse(existing & set(device_slots(run.session_av_devices("run")).values()))

    def test_snd_slot_matches_kernel_fixture(self):
        source = (REPOSITORY / "kernel/src/m2/snd.rs").read_text()
        fixture = re.search(r"const FIXTURE: PciAddress = PciAddress \{[^}]*device: (\d+),", source)
        self.assertEqual(int(fixture.group(1)), run.SESSION_SND_SLOT)

    def test_usb_devices_hang_off_the_session_xhci(self):
        args = run.session_av_devices("run")
        usb = [value for flag, value in zip(args, args[1:]) if flag == "-device" and value.startswith("usb-")]
        self.assertEqual(len(usb), 2)
        self.assertTrue(all("bus=xhci.0" in value for value in usb))
        self.assertIn("path=run/out.wav", " ".join(args))

    def test_xhci_session_is_only_a_smoke_part_gate(self):
        import run_window_session
        with self.assertRaisesRegex(ValueError, "smoke"):
            run_window_session.run(timeout=60, bios_rom=Path("x"), vga_rom=Path("y"), xhci_session=True)


if __name__ == "__main__":
    unittest.main()
