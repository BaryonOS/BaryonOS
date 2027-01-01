"""HOST_ONLY counterexamples for the oracles of tools/run_hda.py; no native evidence."""
from pathlib import Path
import json
import re
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_hda as gate

EXIT = {"fault": 35, "power-off": 0, "restart": 0}


def serial(case: str) -> list[str]:
    boot = [gate.INTEL if line == gate.NO_INTEL and case != "no-iommu" else line for line in gate.BOOT]
    longest = [f"{gate.LONGEST}{gate.LIMIT_US:x}"] * (case in (*gate.WHOLE, "halfway"))
    return ["BdsDxe: starting", *boot, *gate.expected_lines(case), *longest, *gate.END * (case not in (*EXIT, *gate.SERVICE)),
            *(gate.FINAL[key] for key in gate.FINAL if key == case)]


class Hda(unittest.TestCase):
    def test_setup_failure_is_reported_without_starting_a_guest(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            build = root / "build"
            build.mkdir()
            (build / "manifest.json").write_text(json.dumps({"kernel_feature": "wrong"}))
            with (patch.object(gate, "ROOT", root), patch.object(gate, "BUILD", build),
                  patch.object(gate, "source_hash", return_value="frozen"),
                  patch.object(gate, "fixture_machine", return_value="pc-q35-8.2"),
                  patch.object(gate, "run_bounded") as run):
                result = gate.run_case("normal", 120)
                run.assert_not_called()
            saved = json.loads((build / "hda-normal-report.json").read_text())
            self.assertEqual(saved, result)
            self.assertFalse(result["passed"])
            self.assertIn("build native-hda from the current source first", result["error"])
            self.assertNotIn("raw_qemu_exit", result)

    def test_test_case_flags_do_not_alias(self):
        source = (gate.ROOT / "kernel/src/m2/hda_probe.rs").read_text()
        flags = re.findall(r"^const (\w+): u32 = 1(?: << (\d+))?;", source, re.MULTILINE)
        values = {name: 1 << int(bit or 0) for name, bit in flags}
        self.assertIn("NO_MEMORY", values)
        self.assertIn("SERVICE_GONE", values)
        self.assertEqual(len(values), len(set(values.values())), values)

    def test_actual_case_decoder_keeps_the_existing_fixture_addresses(self):
        source = (gate.ROOT / "kernel/src/m2/hda_probe.rs").read_text()
        first = source[source.index("const FIRST:"):source.index("/// The IOMMU records")]
        marks = source[source.index("fn marks()"):source.index("/// Reads which case this is.")]
        constants = "\n".join(re.findall(r"^const \w+: u32 = 1(?: << \d+)?;", source, re.MULTILINE))
        fixture = r'''
use std::sync::atomic::{AtomicU8, Ordering};
static MARKER: AtomicU8 = AtomicU8::new(255);
const EDU: u32 = 0x11e8_1234;
struct PciAddress { segment: u16, bus: u8, device: u8, function: u8 }
struct Mechanism1;
impl Mechanism1 {
    unsafe fn new() -> Self { Self }
    fn read_u32(&self, place: PciAddress, offset: u16) -> Result<u32, ()> {
        assert_eq!((place.segment, place.bus, place.function, offset), (0, 0, 0, 0));
        Ok(if place.device == MARKER.load(Ordering::Relaxed) { EDU } else { 0 })
    }
}
fn main() {
    assert_eq!(marks(), 0);
    MARKER.store(FIRST + 10, Ordering::Relaxed);
    let expected = if cfg!(feature = "native-hda-beside") { NO_MEMORY } else { SERVICE_GONE };
    assert_eq!(marks(), expected);
    assert_eq!(marks() & (NO_MEMORY ^ SERVICE_GONE), expected);
    MARKER.store(FIRST + 3, Ordering::Relaxed);
    assert_eq!(marks(), ASTRAY);
}
'''
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            (path / "probe.rs").write_text(first + constants + marks + fixture)
            for features in ((), ("native-hda-beside",), ("native-hda-beside", "test-h03-audio-hda")):
                command = ["rustc", "+1.101.0", "--edition=2021", "probe.rs", "-o", "probe"]
                for feature in features:
                    command.extend(["--cfg", f'feature="{feature}"'])
                built = subprocess.run(command, cwd=path, capture_output=True, text=True)
                self.assertEqual(built.returncode, 0, built.stderr)
                ran = subprocess.run([str(path / "probe")], cwd=path, capture_output=True, text=True)
                self.assertEqual(ran.returncode, 0, ran.stderr)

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
