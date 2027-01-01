"""HOST_ONLY counterexamples for the oracles of tools/run_hda.py; no native evidence."""
from pathlib import Path
import struct
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_hda as gate

EXIT = {"fault": 35, "power-off": 0, "restart": 0}


def serial(case: str) -> list[str]:
    boot = [gate.INTEL if line == gate.NO_INTEL and case != "no-iommu" else line for line in gate.BOOT]
    longest = [f"{gate.LONGEST}{gate.LIMIT_US:x}"] * (case in (*gate.WHOLE, "halfway"))
    return ["BdsDxe: starting", *boot, *gate.expected_lines(case), *longest, *gate.END * (case not in (*EXIT, *gate.SERVICE)),
            *(gate.FINAL[key] for key in gate.FINAL if key == case)]


class Hda(unittest.TestCase):
    def test_only_the_exact_lines_pass(self):
        for case in gate.CASES:
            good, code = serial(case), EXIT.get(case, 33)
            gate.check_serial(case, "\n".join(good), code, False)
            for exit_code, timed_out in ((1, False), (None, True), (code, True)):
                with self.assertRaises(ValueError):
                    gate.check_serial(case, "\n".join(good), exit_code, timed_out)
            for at in range(1, len(good)):
                for bad in (good[:at] + good[at + 1:], good[:at] + [good[at]] + good[at:]):
                    with self.assertRaises(ValueError):
                        gate.check_serial(case, "\n".join(bad), code, False)

    def test_a_long_tick_fails(self):
        slow = [f"{gate.LONGEST}{gate.LIMIT_US + 1:x}" if line.startswith(gate.LONGEST) else line for line in serial("normal")]
        with self.assertRaises(ValueError):
            gate.check_serial("normal", "\n".join(slow), 33, False)

    def test_only_the_whole_sound_passes(self):
        sound, silence = gate.PATTERN, gate.SILENT * 480
        for case in gate.WHOLE:
            gate.check_sound(case, silence + sound + silence)
            for bad in (b"", silence, sound[:-4], sound[4:], sound[:4000] + silence + sound[4000:], sound + sound[:4],
                        sound[:400] + sound[404:], sound[:400] + sound[396:]):
                with self.assertRaises(ValueError):
                    gate.check_sound(case, bad)

    def test_only_a_header_without_both_sizes_is_completed(self):
        def wav(riff, size, sound):
            return (b"RIFF" + struct.pack("<I", riff) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 2, 48_000, 192_000, 4, 16)
                    + b"data" + struct.pack("<I", size) + sound)
        for good in (wav(0, 0, b""), wav(0, 0, b"abcd" * 9), wav(72, 36, b"abcd" * 9)):
            self.assertEqual(gate.recording(good), good[44:])
        for bad in (wav(0, 36, b"abcd" * 9), wav(72, 0, b"abcd" * 9), wav(0, 0, b"abc"), b"", b"RIFF" + bytes(40)):
            with self.assertRaises(ValueError):
                gate.recording(bad)

    def test_a_sound_that_goes_on_after_the_end_fails(self):
        half, period = gate.PATTERN[:100 * 1920], 1920
        for case in gate.PART:
            gate.check_sound(case, half)
            gate.check_sound(case, half[:-4 * period] + gate.SILENT * 960)
            for bad in (half + half[-4 * period:], gate.PATTERN, half[:-20 * period], b""):
                with self.assertRaises(ValueError):
                    gate.check_sound(case, bad)

    def test_a_card_that_may_not_play_is_silent(self):
        for case in set(gate.CASES) - {*gate.WHOLE, *gate.PART, *gate.SERVICE}:
            gate.check_sound(case, b"")
            with self.assertRaises(ValueError):
                gate.check_sound(case, gate.PATTERN[:4])

    def test_only_the_sound_of_the_process_passes_and_it_ends(self):
        own, silence = gate.PATTERN_A[:1920], bytes(1920)
        more = b"".join(gate.struct.pack("<I", at | 1 << 16) for at in range(480))
        gate.check_sound("service-late", own + silence * 20)
        gate.check_sound("service-gone", own + more * 7)
        for case, bad in (("service-late", own), ("service-late", own * 2 + silence * 20), ("service-late", silence * 20),
                          ("service-gone", own), ("service-gone", own + more * 7 + silence * 20),
                          ("service-gone", own + more * 40), ("service-gone", own + silence + more)):
            with self.assertRaises(ValueError):
                gate.check_sound(case, bad)

    def test_no_product_can_be_built_with_the_trial(self):
        source = (gate.ROOT / "kernel/src/main.rs").read_text(encoding="utf-8")
        rule = source[:source.index('compile_error!("native-hda exclusively')].rsplit("#[cfg(", 1)[1]
        self.assertIn('all(\n    feature = "native-hda",\n    any(', rule)
        for product in ("framebuffer", "native-window-session"):
            self.assertIn(f'feature = "{product}",', rule)
        # A disk or USB only in the trial with both, and that one is also a trial of the disk.
        self.assertIn('not(feature = "native-hda-beside"),\n            any(feature = "native-xhci-probe", feature = "nvme-disk")', rule)
        self.assertIn('not(feature = "test-h03-audio-hda"),\n            any(feature = "milestone-m3", feature = "virtio-snd-transport")', rule)
        features = (gate.ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('native-hda-beside = ["native-hda", "native-nvme-probe"]\n', features)
        self.assertEqual(features.count("native-hda-beside"), 1)


if __name__ == "__main__":
    unittest.main()
