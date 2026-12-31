"""HOST_ONLY session-candidate PCI slot plan for xHCI and virtio-snd; not native evidence."""
from pathlib import Path
import re
import sys
import unittest
from unittest.mock import patch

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


NIC = re.compile(r"virtio-net-pci,([^\"'\n]*)")
LITERAL_ADDR = re.compile(r"(?:^|,)addr=(?:0x)?([0-9a-f]+)(?:\.0)?(?:,|$)")


def nic_slots(source):
    """Slot of every virtio-net-pci device literal in `source`; `None` when its addr is
    missing or not a literal hex value (a template or variable), so the guard cannot skip it.
    A bare "virtio-net-pci," literal is a prefix match in a validator, not a device line."""
    slots = []
    for options in NIC.findall(source):
        if options:
            match = LITERAL_ADDR.search(options)
            slots.append(int(match.group(1), 16) if match else None)
    return slots


class SessionSlotPlan(unittest.TestCase):
    def test_new_devices_take_their_fixed_free_slots(self):
        slots = device_slots(run.session_av_devices("run"))
        self.assertEqual(slots, {"qemu-xhci": 0x9, "virtio-sound-pci": 0x8})
        self.assertEqual(run.SESSION_FIXED_SLOTS[0x9], "xHCI")
        self.assertEqual(run.SESSION_FIXED_SLOTS[0x8], "virtio-snd")

    def test_session_devices_never_take_the_nic_slot(self):
        # The kernel virtio-net driver is fixed at 00:07.0; every NIC line in the
        # runners must use it, and the session AV devices must stay off it.
        self.assertEqual(run.SESSION_FIXED_SLOTS[run.SESSION_NET_SLOT], "virtio-net")
        self.assertNotIn(run.SESSION_NET_SLOT, device_slots(run.session_av_devices("run")).values())
        sites = {}
        for path in sorted((REPOSITORY / "tools").glob("*.py")):
            for slot in nic_slots(path.read_text()):
                sites.setdefault(path.name, set()).add(slot)
        self.assertTrue({"run_system.py", "network_slirp_oracle.py"} <= set(sites), sites)
        self.assertEqual({slot for found in sites.values() for slot in found}, {run.SESSION_NET_SLOT})

    def test_nic_guard_flags_lines_without_a_literal_addr(self):
        source = """
            "-device", "virtio-net-pci,netdev=net0,addr=0x7,disable-legacy=on",
            "-device", "virtio-net-pci,netdev=net1,addr=09",
            "-device", f"virtio-net-pci,netdev=net2,addr={slot}",
            "-device", "virtio-net-pci,netdev=net3",
            '-device', 'virtio-net-pci,netdev=net4,mac=02:00:00:00:00:07,addr=0x7',
            device = [item for item in command if item.startswith("virtio-net-pci,")]
        """
        self.assertEqual(nic_slots(source), [0x7, 0x9, None, None, 0x7])

    def test_no_collision_with_the_window_session_line(self):
        source = (REPOSITORY / "tools/run_window_session.py").read_text()
        existing = {int(n, 16) for n in re.findall(r"addr=0x([0-9a-f]+),", source)}
        self.assertEqual(existing, {0x5, 0x6})
        self.assertFalse(existing & set(device_slots(run.session_av_devices("run")).values()))

    def test_snd_slot_matches_kernel_fixture(self):
        source = (REPOSITORY / "kernel/src/m2/snd.rs").read_text()
        fixture = re.search(r"const FIXTURE: PciAddress = PciAddress \{[^}]*device: (\d+),", source)
        self.assertEqual(int(fixture.group(1)), run.SESSION_SND_SLOT)

    def test_kvm_gets_the_split_that_the_table_for_interrupts_needs(self):
        for accel, split in (("kvm", ["-machine", "kernel-irqchip=split"]), ("tcg,thread=single", [])):
            with self.subTest(accel), patch.object(run, "qemu_accel", return_value=accel):
                self.assertEqual(run.intel_iommu_args(), [*split, "-device", run.intel_iommu()])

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
