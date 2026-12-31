#!/usr/bin/env python3
"""Host counterexamples for the evidence gate, never native display/input proof."""
from contextlib import ExitStack
import copy
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from unittest.mock import Mock

import run_display_probe as d
import run_fpu as f


def serial():
    lines = list(d.BOOT) + ["DISPINPUT:MANIFEST:PASS"]
    for generation in (1, 2):
        lines += [f"DISPINPUT:DISPLAY_READY:{generation:020d}", f"DISPINPUT:INPUT_READY:{generation:020d}"]
        lines += [f"DISPINPUT:FRAME_{phase}:{generation:020d}" for phase in d.FRAME_PHASES]
        for index, byte in enumerate(d.INPUT_BYTES):
            status = 0x21 if index >= 2 else 0x01
            lines += [f"DISPINPUT:SEQ:{index + 1:020d}", f"DISPINPUT:RAW:{status * 256 + byte:020d}"]
        if generation == 1:
            lines += ["DISPINPUT:REUSE:PASS"]
    values = dict(BLITS=2, PIXELS=512, DISPLAY_DENIED=22, CAP_DENIED=46, POINTER_DENIED=72,
                  OUTPUT_UNCHANGED=101, RESETS=2, READY=2, SAMPLES=22, RESET_PENDING=8,
                  RESET_DISCARDED=0, CLOSED=4, OLD_DENIED=2, EXITS=6, SLOT_REUSES=3,
                  DISPLAY_EPOCH=2, INPUT_EPOCH=2, INPUT_TICKET=2, TIMER_IRQS=41,
                  LIVE_PROCESSES=0, FRAMES_RECOVERED=1, FRAME_BEGINS=12, FRAME_STAGES=10,
                  FRAME_PRESENTS=4, FRAME_ABORTS=2, FRAME_DENIED=10, FRAME_OLD_DENIED=1, FRAME_PHASES=10, FRAME_CLOSES=2)
    lines += [f"DISPINPUT:{name}:{values[name]:020d}" for name in d.FIELDS] + list(d.END)
    return "\n".join(lines) + "\n"


def frames():
    pixels = bytearray(800 * 600 * 3)
    result = []
    for generation in (1, 2):
        left, top = (64, 64) if generation == 1 else (112, 80)
        for y in range(8):
            for x in range(32):
                at = ((top + y) * 800 + left + x) * 3
                pixels[at:at + 3] = bytes((0x20 + generation * 0x20 + x * 3, 0x30 + y * 0x13, 0x70 + x + y))
        result.append(b"P6\n800 600\n255\n" + pixels)
    return result


def batch_frames(generation):
    final = frames()[generation - 1]
    width, height, pixels = d.ppm(final)
    changed = bytearray(pixels)
    for y in range(8):
        for x in range(32):
            at = ((64 + y) * width + 64 + x) * 3
            changed[at:at + 3] = bytes((0x11 + x, 0x88 + y, 0xcc))
    visible = f"P6\n{width} {height}\n255\n".encode() + changed
    return [final, final, final, visible, final]


def user_elf(index):
    """Minimal structurally valid ELF for host hash/embedding counterexamples."""
    data = bytearray(8192 + 1024)
    data[:16] = b"\x7fELF\x02\x01\x01" + bytes(9)
    struct.pack_into("<HHIQQQIHHH", data, 16, 2, 62, 1, 0x40000000, 64, 0, 0, 64, 56, 2)
    for i, (offset, address, flags, size) in enumerate(((4096, 0x40000000, 5, 8), (8192, 0x40020000, 6, 1024))):
        struct.pack_into("<IIQQQQQQ", data, 64 + i * 56, 1, flags, offset, address, address, size, size, 4096)
    data[4096:4104] = bytes([index + 1]) * 8
    return bytes(data)


class ProbeTests(unittest.TestCase):
    def test_serial_log_is_qemu_owned_for_both_qmp_transports(self):
        for transport, qmp in (("pipe", "stdio"), ("unix", "unix:qmp.sock,server=on,wait=off")):
            with self.subTest(transport=transport):
                args = d.qemu_arguments("/qemu", "pc-q35-8.2", transport)
                self.assertEqual(args[args.index("-serial") + 1], "file:serial.txt")
                self.assertEqual(args[args.index("-qmp") + 1], qmp)

    def test_screendump_uses_cwd_relative_artifacts(self):
        requests = d.qmp_requests(Path("/tmp/display-run"))
        filenames = [request["arguments"]["filename"] for request in requests if request["execute"] == "screendump"]
        self.assertEqual(filenames, [name for generation in (1, 2) for name in (
            f"generation-{generation}-begun.ppm", f"generation-{generation}-staged.ppm", f"generation-{generation}-aborted.ppm",
            f"generation-{generation}-presented.ppm", f"generation-{generation}.ppm")])

    def test_actual_rust_peer_release_never_touches_retired_mappings(self):
        source = Path(__file__).resolve().parents[1] / "kernel/src/m2/m3/display_fixture.rs"
        before = source.read_text()
        marker = "if evidence().close_checked && s.processes[0].status == Status::Dead {"
        self.assertEqual(before.count(marker), 1)

        def braced(text, start):
            opening = text.index("{", start)
            depth = 1
            end = opening + 1
            while depth:
                self.assertLess(end, len(text), "Unclosed peer-release source block")
                depth += (text[end] == "{") - (text[end] == "}")
                end += 1
            return opening, end

        start = before.index(marker)
        _, end = braced(before, start)
        block = before[start:end]
        guard = "if s.processes[slot].status != Status::Dead {"
        self.assertEqual(block.count(guard), 1)
        guard_start = block.index(guard)
        opening, guard_end = braced(block, guard_start)
        # Remove only the guard in memory, retaining the actual put/outer logic.
        unguarded = block[:guard_start] + block[opening + 1:guard_end - 1] + block[guard_end:]
        harness = r"""
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status { Running, Dead }
#[derive(Clone, Copy)]
struct Process { status: Status, mapped: bool }
struct State { processes: [Process; 3], writes: Vec<usize> }
struct Evidence { close_checked: bool }
static CHECKED: AtomicBool = AtomicBool::new(true);
const CONTROL: u64 = 88;
fn evidence() -> Evidence { Evidence { close_checked: CHECKED.load(Ordering::Relaxed) } }
fn put(s: &mut State, slot: usize, offset: u64, value: u64) {
    assert!(s.processes[slot].status != Status::Dead && s.processes[slot].mapped, "DEAD_MAPPING");
    assert_eq!((offset, value), (CONTROL, 1));
    s.writes.push(slot);
}
fn release(s: &mut State) { __ACTUAL_SOURCE__ }
fn state(zero: Status, first: Status, second: Status) -> State {
    State { processes: [zero, first, second].map(|status| Process { status, mapped: status != Status::Dead }), writes: Vec::new() }
}
fn poll(s: &mut State, expected: &[usize], polls: &mut usize) {
    s.writes.clear();
    release(s);
    assert_eq!(s.writes, expected);
    *polls += 1;
}
fn main() {
    use Status::{Dead, Running};
    let mut polls = 0;
    for (checked, zero, first, second, expected) in [
        (true, Dead, Running, Running, &[1, 2][..]),
        (true, Dead, Dead, Running, &[2][..]),
        (true, Dead, Running, Dead, &[1][..]),
        (true, Dead, Dead, Dead, &[][..]),
        (false, Dead, Dead, Dead, &[][..]),
        (true, Running, Dead, Dead, &[][..]),
    ] {
        CHECKED.store(checked, Ordering::Relaxed);
        poll(&mut state(zero, first, second), expected, &mut polls);
    }
    CHECKED.store(true, Ordering::Relaxed);
    for order in [[1, 2], [2, 1]] {
        let mut s = state(Dead, Running, Running);
        poll(&mut s, &[1, 2], &mut polls);
        s.processes[order[0]] = Process { status: Dead, mapped: false };
        poll(&mut s, &[order[1]], &mut polls);
        poll(&mut s, &[order[1]], &mut polls);
        s.processes[order[1]] = Process { status: Dead, mapped: false };
        poll(&mut s, &[], &mut polls);
        poll(&mut s, &[], &mut polls);
    }
    println!("cases=6 cleanup_orders=2 polls={polls}");
}
"""
        with tempfile.TemporaryDirectory(prefix="display-peer-release-") as temp:
            directory = Path(temp)
            results = []
            for name, actual in (("fixed", block), ("unguarded", unguarded)):
                rust = directory / f"{name}.rs"
                binary = directory / name
                rust.write_text(harness.replace("__ACTUAL_SOURCE__", actual))
                compiled = subprocess.run(["rustup", "run", "1.101.0", "rustc", "--edition=2021",
                                           str(rust), "-o", str(binary)], capture_output=True, text=True, timeout=60)
                self.assertEqual(compiled.returncode, 0, compiled.stderr)
                results.append(subprocess.run([str(binary)], capture_output=True, text=True, timeout=10))
        fixed, unguarded = results
        self.assertEqual(fixed.returncode, 0, fixed.stderr)
        self.assertEqual(fixed.stdout.strip(), "cases=6 cleanup_orders=2 polls=16")
        self.assertNotEqual(unguarded.returncode, 0)
        self.assertIn("DEAD_MAPPING", unguarded.stderr)
        self.assertEqual(source.read_text(), before)
        print(f"peer-release actual-source sha256={hashlib.sha256(before.encode()).hexdigest()} "
              f"block_sha256={hashlib.sha256(block.encode()).hexdigest()} "
              f"{fixed.stdout.strip()} fixed_exit={fixed.returncode} unguarded_exit={unguarded.returncode}")

    def test_batch_ack_uses_real_keys_movement_and_button_packets(self):
        requests = d.qmp_requests(Path("/private/run"))
        events = [request["arguments"]["events"] for request in requests
                  if request["execute"] == "input-send-event"]
        self.assertEqual(len(events), 10)
        for offset in (0, 5):
            self.assertEqual(events[offset:offset + 2], [
                [{"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": "a"}}}],
                [{"type": "key", "data": {"down": False, "key": {"type": "qcode", "data": "a"}}}]])
            self.assertEqual(events[offset + 2], [
                {"type": "rel", "data": {"axis": "x", "value": 7}},
                {"type": "rel", "data": {"axis": "y", "value": -3}}])
            self.assertEqual(events[offset + 3], [{"type": "btn", "data": {"down": True, "button": "left"}}])
            self.assertEqual(events[offset + 4], [{"type": "btn", "data": {"down": False, "button": "left"}}])

    def checkout(self, root):
        stack = ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(patch.object(d, "ROOT", root))
        stack.enter_context(patch.object(f, "ROOT", root))

    def build_fixture(self, root):
        (root / "boot/loader/src").mkdir(parents=True)
        (root / "boot/loader/src/graphics.rs").write_text("host-only loader identity fixture")
        build = root / "build"
        (build / "users/display-probe").mkdir(parents=True)
        (build / "esp/EFI/BOOT").mkdir(parents=True)
        apps = []
        binaries = []
        for index, name in enumerate(d.NAMES):
            path = build / f"users/display-probe/{name}.elf"
            data = user_elf(index)
            path.write_bytes(data)
            binaries.append(data)
            apps.append({"name": name, "sha256": d.sha256(path), "elf": d.inspect_user(path)})
        artifact = {"passed": True, "native_runtime_performed": False, "apps": apps}
        (build / "esp/kernel.elf").write_bytes(b"kernel" + b"".join(binaries))
        (build / "esp/EFI/BOOT/BOOTX64.EFI").write_bytes(b"loader")
        manifest = {"kernel_feature": "native-display-probe", "loader_feature": "framebuffer",
                    "source_fingerprint_version": 3, "source_sha256": "a" * 64,
                    "sdk_runtime": False, "document_session": False, "display_probe": artifact,
                    "kernel": {"sha256": d.sha256(build / "esp/kernel.elf")},
                    "loader": {"sha256": d.sha256(build / "esp/EFI/BOOT/BOOTX64.EFI")}}
        (build / "manifest.json").write_text(json.dumps(manifest))
        (build / "users/display-probe/build-report.json").write_text(json.dumps(artifact))
        return build, d.validate_build(build, "a" * 64)

    def execution_fixture(self, build, bound):
        directory = build / "run/actual"
        directory.mkdir(parents=True)
        frozen = {}
        for name in bound["expected"]:
            path = directory / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((build / name).read_bytes())
            frozen[name] = d.sha256(path)
        for name in ("OVMF_CODE.fd", "OVMF_VARS.template.fd", "VGA.rom"):
            (directory / name).write_bytes(name.encode())
            frozen[name] = d.sha256(directory / name)
        (directory / "inputs").mkdir()
        for name in d.NAMES:
            path = directory / f"inputs/{name}.elf"
            path.write_bytes((build / f"users/display-probe/{name}.elf").read_bytes())
            frozen[f"inputs/{name}.elf"] = d.sha256(path)
        for name, value in (("build-manifest.json", bound["manifest"]), ("build-report.json", bound["artifact"])):
            path = directory / "inputs" / name
            path.write_text(json.dumps(value))
            frozen["inputs/" + name] = d.sha256(path)
        (directory / "serial.txt").write_text(serial())
        trace = [{"request": request, "response": {"return": {}, "id": request["id"]}}
                 for request in d.qmp_requests(directory)]
        (directory / "qmp-trace.json").write_text(json.dumps(trace))
        for generation in (1, 2):
            for phase, raw in zip(d.FRAME_PHASES, batch_frames(generation)):
                filename = (f"generation-{generation}.ppm" if phase == "RESTORED"
                            else f"generation-{generation}-{phase.lower()}.ppm")
                (directory / filename).write_bytes(raw)
        report = {"raw_qemu_exit": 33, "timed_out": False, "stdout": serial(), "cwd": str(directory),
                  "profile": "pc-q35-8.2/qemu64/TCG/1CPU/256MiB/VGA/PS2", "development_profile": d.DEV_PROFILE, "frozen_artifacts": frozen,
                  "loader_geometry_contract": d.geometry_contract(),
                  "command": d.qemu_arguments("/qemu", "pc-q35-8.2", "pipe")}
        return directory, report

    def test_complete_transcript_and_live_raw_sequences(self):
        result = d.validate_sequence("UEFI banner\n" + serial())
        self.assertEqual(result["counters"]["SAMPLES"], 22)
        self.assertEqual(result["raw_samples"][1][-1], {"sequence": 11, "status": 0x21, "byte": 0})

    def test_forged_missing_duplicate_extra_or_replayed_markers_fail(self):
        text = serial()
        bad = (text.replace("DISPINPUT:REUSE:PASS\n", ""), text + "M1:PASS\n", text + "UNKNOWN\n",
               "DISPINPUT:INPUT:PASS\n" + text, text.replace("M2:PASS", "M2:FAIL"),
               text.replace("DISPINPUT:INPUT_READY:00000000000000000002", "DISPINPUT:INPUT_READY:00000000000000000001"),
               text.replace("DISPINPUT:SEQ:00000000000000000008", "DISPINPUT:SEQ:00000000000000000007", 1),
               text.replace("DISPINPUT:RAW:00000000000000000286", "DISPINPUT:RAW:00000000000000008478", 1),
               text.replace("DISPINPUT:SEQ:00000000000000000001", "DISPINPUT:SEQ:1", 1))
        for changed in bad:
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                d.validate_sequence(changed)

    def test_incomplete_native_counters_and_unsigned_overflow_fail(self):
        for name, value in (("EXITS", "00000000000000000005"), ("OUTPUT_UNCHANGED", "00000000000000000098"),
                            ("INPUT_TICKET", "00000000000000000001"), ("TIMER_IRQS", "00000000000000000000"),
                            ("POINTER_DENIED", "18446744073709551616"), ("READY", "-0000000000000000002")):
            line = next(line for line in serial().splitlines() if line.startswith(f"DISPINPUT:{name}:"))
            with self.subTest(name=name), self.assertRaises(ValueError):
                d.validate_sequence(serial().replace(line, f"DISPINPUT:{name}:{value}"))

    def test_actual_pixels_reject_partial_store_stride_swap_geometry_and_hidden_damage(self):
        first, second = frames()
        self.assertTrue(d.validate_frames(first, second)["outside_second_tile_unchanged"])
        width, height, pixels = d.ppm(second)
        header = f"P6\n{width} {height}\n255\n".encode()
        for at, color in ((((80 * 800 + 112) * 3), b"\xee\xee\xee"),
                          (((64 * 800 + 64) * 3), b"\x01\x02\x03"), (0, b"\x01\x02\x03"),
                          (((81 * 800 + 112) * 3), pixels[(80 * 800 + 112) * 3:(80 * 800 + 112) * 3 + 3])):
            changed = bytearray(pixels)
            changed[at:at + 3] = color
            with self.subTest(at=at), self.assertRaises(ValueError):
                d.validate_frames(first, header + changed)
        for changed in (second[:-1], second.replace(b"800 600", b"799 600", 1), b"P6\n1921 600\n255\n" + pixels):
            with self.assertRaises(ValueError):
                d.validate_frames(first, changed)
        # A complete PPM at the old mistaken geometry is still forbidden;
        # this development gate never falls back to any available resolution.
        with self.assertRaises(ValueError):
            d.validate_frames(first, b"P6\n1280 720\n255\n" + bytes(1280 * 720 * 3))

    def test_qmp_cannot_substitute_other_keys_input_or_success_responses(self):
        directory = Path("/private/run")
        trace = [{"request": request, "response": {"return": {}, "id": request["id"]}} for request in d.qmp_requests(directory)]
        d.validate_qmp_trace(trace, directory)
        for index, field, value in ((2, "request", {"execute": "send-key", "id": 3, "arguments": {"keys": [{"type": "qcode", "data": "b"}]}}),
                                    (0, "response", {"return": {}, "id": True}),
                                    (3, "response", {"error": {}, "id": 4})):
            changed = copy.deepcopy(trace)
            changed[index][field] = value
            with self.subTest(index=index), self.assertRaises(ValueError):
                d.validate_qmp_trace(changed, directory)
        for changed in (trace[:-1], trace + [trace[-1]]):
            with self.assertRaises(ValueError):
                d.validate_qmp_trace(changed, directory)

    def test_batch_phases_must_be_complete_ordered_and_bound_to_lifetime(self):
        text = serial()
        for phase in d.FRAME_PHASES:
            marker = f"DISPINPUT:FRAME_{phase}:00000000000000000001\n"
            for replacement in ("", marker * 2, marker.replace("00000000000000000001", "00000000000000000002")):
                with self.subTest(phase=phase, replacement=replacement), self.assertRaises(ValueError):
                    d.validate_sequence(text.replace(marker, replacement, 1))
        first = "DISPINPUT:FRAME_STAGED:00000000000000000001"
        second = "DISPINPUT:FRAME_ABORTED:00000000000000000001"
        with self.assertRaises(ValueError):
            d.validate_sequence(text.replace(first, "TEMP").replace(second, first).replace("TEMP", second))
        for name in ("FRAME_BEGINS", "FRAME_STAGES", "FRAME_PRESENTS", "FRAME_ABORTS", "FRAME_DENIED", "FRAME_OLD_DENIED", "FRAME_PHASES", "FRAME_CLOSES"):
            line = next(line for line in text.splitlines() if line.startswith(f"DISPINPUT:{name}:"))
            with self.subTest(counter=name), self.assertRaises(ValueError):
                d.validate_sequence(text.replace(line, f"DISPINPUT:{name}:{0:020d}"))

    def test_expanded_input_requires_every_pointer_refusal(self):
        for count in range(18, 24):
            text = serial()
            for name, value in (("POINTER_DENIED", count), ("OUTPUT_UNCHANGED", count + 29)):
                before = next(line for line in text.splitlines() if line.startswith(f"DISPINPUT:{name}:"))
                text = text.replace(before, f"DISPINPUT:{name}:{value:020d}")
            with self.subTest(count=count), self.assertRaises(ValueError):
                d.validate_sequence(text)

    def test_batch_pixels_reject_early_partial_aborted_stale_and_unrestored_output(self):
        for generation in (1, 2):
            batch = batch_frames(generation)
            self.assertTrue(d.validate_batch_frames(*batch)["present_exact"])
            # Premature stores, failed abort and missing restoration must all fail.
            for phase in (0, 1, 2, 4):
                changed = list(batch)
                changed[phase] = batch[3]
                with self.subTest(generation=generation, phase=phase), self.assertRaises(ValueError):
                    d.validate_batch_frames(*changed)
            # Replayed/no-op present, partial tile and unrelated framebuffer damage.
            for at in (0, (64 * 800 + 64) * 3, (71 * 800 + 95) * 3):
                width, height, pixels = d.ppm(batch[3])
                damaged = bytearray(pixels)
                damaged[at:at + 3] = b"\x01\x02\x03"
                changed = list(batch)
                changed[3] = f"P6\n{width} {height}\n255\n".encode() + damaged
                with self.subTest(generation=generation, at=at), self.assertRaises(ValueError):
                    d.validate_batch_frames(*changed)
            with self.assertRaises(ValueError):
                d.validate_batch_frames(batch[0], batch[1], batch[2], batch[0], batch[4])

    def test_stage_time_damage_cannot_hide_in_every_later_capture(self):
        baseline, staged, aborted, presented, restored = batch_frames(1)
        corrupted = []
        for raw in (staged, aborted, presented, restored):
            width, height, pixels = d.ppm(raw)
            pixels = bytearray(pixels)
            pixels[:3] = b"\x01\x02\x03"
            corrupted.append(f"P6\n{width} {height}\n255\n".encode() + pixels)
        with self.assertRaises(ValueError):
            d.validate_batch_frames(baseline, *corrupted)

    def test_build_requires_current_profile_paired_loader_three_exact_embedded_elfs_and_two_esp_files(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp); self.checkout(root)
            build, bound = self.build_fixture(root)
            for change in ({"loader_feature": "graphics-g0"}, {"source_sha256": "b" * 64},
                           {"kernel_feature": "native-system"}, {"sdk_runtime": True}, {"source_fingerprint_version": True}):
                (build / "manifest.json").write_text(json.dumps(bound["manifest"] | change))
                with self.subTest(change=change), self.assertRaises(ValueError):
                    d.validate_build(build, "a" * 64)
            (build / "manifest.json").write_text(json.dumps(bound["manifest"]))
            (build / "esp/hidden").write_bytes(b"extra")
            with self.assertRaises(ValueError): d.validate_build(build, "a" * 64)
            (build / "esp/hidden").unlink()
            app = build / "users/display-probe/input-probe.elf"
            app.write_bytes(user_elf(7))
            with self.assertRaises(ValueError): d.validate_build(build, "a" * 64)

    def test_changed_embedded_program_cannot_pass_even_with_rehashed_kernel(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp); self.checkout(root)
            build, bound = self.build_fixture(root)
            (build / "esp/kernel.elf").write_bytes(b"kernel" + user_elf(0) + user_elf(1))
            manifest = copy.deepcopy(bound["manifest"])
            manifest["kernel"]["sha256"] = d.sha256(build / "esp/kernel.elf")
            (build / "manifest.json").write_text(json.dumps(manifest))
            with self.assertRaises(ValueError): d.validate_build(build, "a" * 64)

    def test_execution_false_pass_wrong_ram_network_timeout_serial_and_snapshot_are_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp); self.checkout(root)
            build, bound = self.build_fixture(root)
            directory, report = self.execution_fixture(build, bound)
            self.assertEqual(d.validate_execution(report, bound, directory, "/qemu", "pc-q35-8.2", "pipe")["counters"]["EXITS"], 6)
            wrong_ram = list(report["command"]); wrong_ram[wrong_ram.index("256M")] = "8G"
            for change in ({"raw_qemu_exit": True}, {"timed_out": True}, {"raw_qemu_exit": 0},
                           {"stdout": serial() + "M1:PASS\n"}, {"command": wrong_ram},
                           {"development_profile": "display-input-any-geometry"},
                           {"loader_geometry_contract": d.geometry_contract() | {"width": 1280}},
                           {"command": report["command"] + ["-net", "user"]}):
                with self.subTest(change=change), self.assertRaises(ValueError):
                    d.validate_execution(report | {"passed": True} | change, bound, directory, "/qemu", "pc-q35-8.2", "pipe")
            (directory / "inputs/display-probe.elf").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                d.validate_execution(report, bound, directory, "/qemu", "pc-q35-8.2", "pipe")

    def test_linked_reports_and_linked_build_outputs_refuse_before_tools_or_external_writes(self):
        for kind in ("symlink", "hardlink"):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as temp:
                base = Path(temp); root = base / "checkout"; root.mkdir(); self.checkout(root)
                build = root / "build"; build.mkdir()
                outside = base / "keep"; outside.write_bytes(b"preserve")
                path = build / "display-probe-report.json"
                if kind == "symlink": path.symlink_to(outside)
                else: os.link(outside, path)
                with patch.object(d, "source_hash") as source, patch.object(d, "environment") as env, self.assertRaises(ValueError):
                    d.run_display_probe(build_directory=build, qmp_transport="pipe", vga_rom=outside)
                source.assert_not_called(); env.assert_not_called()
                self.assertEqual(outside.read_bytes(), b"preserve")
                path.unlink()
                output = build / "users/display-probe/display-probe.elf"; output.parent.mkdir(parents=True)
                if kind == "symlink": output.symlink_to(outside)
                else: os.link(outside, output)
                with patch.object(d, "BUILD", build), patch.object(d, "TARGET", root / "target"), patch.object(d, "run_logged") as tool, self.assertRaises(ValueError):
                    d.build_users()
                tool.assert_not_called()
                self.assertEqual(outside.read_bytes(), b"preserve")

    def test_timeout_with_raw_exit33_still_publishes_failed_report(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp); self.checkout(root)
            build, _ = self.build_fixture(root)
            qemu = root / "test-tool"; qemu.write_bytes(b"not executed")
            code = root / "code.fd"; code.write_bytes(b"code")
            variables = root / "vars.fd"; variables.write_bytes(b"vars")
            rom = root / "vga.rom"; rom.write_bytes(b"rom")
            process = Mock(returncode=33)
            process.poll.side_effect = [None, 33]
            with patch.object(d, "source_hash", return_value="a" * 64), patch.object(d, "environment", return_value={"PATH": "/test"}), \
                    patch.object(d.shutil, "which", return_value=str(qemu)), patch.object(d, "firmware", return_value=(code, variables)), \
                    patch.object(d.subprocess, "check_output", side_effect=["QEMU emulator version test", "c" * 40]), \
                    patch.object(d.subprocess, "Popen", return_value=process), \
                    patch.object(d, "QmpPipe", side_effect=TimeoutError(f"absent QMP greeting in {build}")):
                result = d.run_display_probe(build_directory=build, run_root=build / ".." / build.name / "runs",
                                             qmp_transport="pipe", vga_rom=rom)
            self.assertIs(result["passed"], False)
            self.assertIs(result["timed_out"], True)
            self.assertEqual(result["raw_qemu_exit"], 33)
            saved = json.loads((build / "display-probe-report.json").read_text())
            self.assertIs(saved["passed"], False)
            self.assertEqual(saved["build_directory"], ".")
            self.assertEqual(saved["cwd"], saved["run_directory"])
            self.assertEqual(Path(saved["cwd"]).parent, Path("runs"))
            self.assertEqual(build / saved["cwd"], Path(result["cwd"]))
            self.assertNotIn(str(root), json.dumps(saved))
            self.assertEqual(saved["command"][0], qemu.name)
            self.assertEqual(saved["qemu_entry_sha256"], d.sha256(qemu))
            self.assertEqual(saved, json.loads((build / saved["cwd"] / "result.json").read_text()))
            process.kill.assert_called_once()

    def test_stale_prior_pass_is_retired_before_a_bad_new_manifest(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp); self.checkout(root)
            build, bound = self.build_fixture(root)
            (build / "display-probe-report.json").write_text('{"passed":true}')
            (build / "manifest.json").write_text(json.dumps(bound["manifest"] | {"loader_feature": "graphics-g0"}))
            with patch.object(d, "source_hash", return_value="a" * 64), patch.object(d, "environment") as env, self.assertRaises(ValueError):
                d.run_display_probe(build_directory=build, qmp_transport="pipe", vga_rom=root / "unopened-rom")
            env.assert_not_called()
            saved = json.loads((build / "display-probe-report.json").read_text())
            self.assertIs(saved["passed"], False)
            self.assertNotIn(str(root), json.dumps(saved))


if __name__ == "__main__":
    unittest.main()
