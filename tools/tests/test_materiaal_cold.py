import copy
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import sys
import shutil
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import materiaal_cold as cold
import run_materiaal_cold as runner
import run_materiaal_preview as preview
import run_fpu
from tools.tests.test_materiaal_preview import reference_frames
from tools.tests.test_soak_check import image as volume_image
import run_settings


settings_image = run_settings.system_image


SETTINGS_RECORD = run_settings.encode_record(1, runner.SETTINGS_CONTRAST, None)
LIGHT_RECORD = run_settings.encode_record(1, runner.SETTINGS_LIGHT, None)
CONTRAST_RECORD = run_settings.encode_record(2, runner.SETTINGS_CONTRAST, runner.SETTINGS_LIGHT)


def shown(word, served=1):
    return f"WINDOW:SETTINGS:SERVED:{served:020d}\nWINDOW:SETTINGS:SHOWN:{word:020d}\n".encode()


def contrast_scene(*, dark=None, ink=True, editor=True, search=None):
    """Synthetic system-contrast product frame for the host observer, never a native screenshot.

    `dark` leaves one CONTRAST_REGIONS region in an Orbitaal dark surface; `search` draws the
    empty (False) or matched (True) Files result state in the app's contrast colors."""
    width, height = 1280, 720
    app = runner.APP_COLORS[True]
    pixels = bytearray(width * height * 3)

    def fill(x, y, w, h, color):
        for row in range(y, y + h):
            start = (row * width + x) * 3
            pixels[start:start + w * 3] = color * w

    for name, ((left, top, right, bottom), _, need) in runner.CONTRAST_REGIONS.items():
        if ink and need:
            if name == "header":
                left = 128
            elif name == "dock-power":
                left += 7
                right -= 7
            span = min(100, right - left - 4)
            fill(left + 2, (top + bottom) // 2, span, need // span + 1, b"\xff\xff\xff")
    # A native scene has more than a few colors: 16 outside every observed region.
    for x in range(16):
        fill(2 + x, 300, 1, 1, bytes((16 * x, 200, 100)))
    # Varied app controls: 64 grays on a strip of the Materiaal control area.
    for y in range(138, 146):
        for x in range(52, 884):
            at = (y * width + x) * 3
            pixels[at:at + 3] = bytes((x % 64,) * 3)
    for x, y, color in ((48 if editor else 60, 615, app["pane"]), (884, 615, app["pane"])):
        fill(x, y, 1, 1, color)
    if editor:
        for x, y, color in ((780, 148, app["bar"]), (870, 148, app["bar"]), (300, 350, app["surface"])):
            fill(x, y, 1, 1, color)
        fill(72, 344, 160, 32, b"\xff\xff\xff")
    if search is not None:
        fill(58, 220, 429, 130, app["pane"])
        if search:
            fill(58, 220, 429, 62, app["row_surface"])
            fill(58, 282, 429, 1, app["row_line"])
            fill(114, 226, 220, 24, b"\xff\xff\xff")
        else:
            fill(110, 260, 220, 24, b"\xff\xff\xff")
            fill(110, 292, 320, 24, b"\xb0\xbb\xd0")
    if dark is not None:
        (left, top, right, bottom), _, _ = runner.CONTRAST_REGIONS[dark]
        fill(left, top, right - left, bottom - top, b"\x0d\x10\x20")
    return b"P6\n1280 720\n255\n" + pixels


def settings_panel_frame(contrast, *, ink=True, light=False, motion=False):
    """Synthetic Settings panel palettes for the host observer, never native screenshots."""
    width, height = 1280, 720
    left, top, right, bottom = runner.SETTINGS_PANEL
    surface = b"\xff\xfd\xf9" if light else b"\0\0\0" if contrast else b"\x11\x14\x1d"
    # The desktop around the panel varies, like a native scene.
    pixels = bytearray(b"".join(bytes((x % 256, 90, 50)) for x in range(width)) * height)
    for y in range(top, bottom):
        pixels[(y * width + left) * 3:(y * width + right) * 3] = surface * (right - left)
    if not contrast:
        inset = b"\xff\xff\xff" if light else b"\x20\x24\x33"
        for i in range(4):
            for y in range(188 + i * 56, 232 + i * 56):
                start = (y * width + 448) * 3
                pixels[start:start + 648 * 3] = inset * 648
    if light:
        for i in range(4):
            start = ((201 + i * 56) * width + 458) * 3
            checked = i == 3 or (i == 1 and motion)
            size = 5 if checked else 10
            pixels[start:start + 3 * size] = b"\x50\x5b\x72" * size
        if ink:
            start = (260 * width + 484) * 3
            pixels[start:start + 60 * 3] = b"\x15\x1d\x31" * 60
            for y in range(261, 271):
                for x in (616, 621):
                    start = (y * width + x) * 3
                    pixels[start:start + 3] = b"\x15\x1d\x31"
    elif ink:
        for y in range(top + 10, top + 30):
            start = (y * width + left + 48) * 3
            pixels[start:start + 60 * 3] = (b"\xff\xff\xff" if contrast else b"\xf7\xf8\xff") * 60
    return b"P6\n1280 720\n255\n" + pixels


def parent_trace(directory):
    trace = []
    stages = []

    def add(request):
        index = len(trace) + 1
        trace.append({"request": {**request, "id": index},
                      "response": {"return": {}, "id": index}})

    add({"execute": "qmp_capabilities"})
    for phase, group in preview.interactive_groups(directory):
        for request in group:
            add(request)
            if request["execute"] == "screendump":
                add(request)
        stages.append({"phase": phase, "qmp_index": len(trace)})
    add({"execute": "quit"})
    return trace, stages


class ColdTraceTests(unittest.TestCase):
    def test_cold_cursor_preserves_all_reviewed_steps_and_rejects_changed_geometry(self):
        directory = Path("/owned/cold")
        groups = cold.cold_groups(directory)
        moves = groups[0][1][:-1]
        self.assertEqual(len(moves), 4)
        cursor = {"x": 0, "y": 0}
        for move in moves:
            self.assertEqual(move["execute"], "input-send-event")
            for event in move["arguments"]["events"]:
                self.assertEqual(event["type"], "rel")
                value = event["data"]["value"]
                self.assertLessEqual(abs(value), 96)
                cursor[event["data"]["axis"]] += value
        self.assertEqual(cursor, {"x": 296, "y": 122})
        self.assertEqual(groups[0][1][-1], {
            "execute": "screendump", "arguments": {"filename": str(directory / "list.ppm")},
        })
        altered = copy.deepcopy(preview.interactive_groups(directory))
        altered[1][1][2]["arguments"]["events"][0]["data"]["value"] -= 1
        extra_move = copy.deepcopy(preview.interactive_groups(directory))
        extra_move[1][1].insert(4, {
            "execute": "input-send-event", "arguments": {"events": [
                {"type": "rel", "data": {"axis": "x", "value": 1}},
            ]},
        })
        for changed in (altered, extra_move):
            with patch.object(preview, "interactive_groups", return_value=changed):
                with self.assertRaisesRegex(ValueError, "cursor placement contract"):
                    cold.cold_groups(directory)

    def test_exact_input_with_repeated_observations_is_accepted(self):
        directory = Path("/owned/parent")
        trace, stages = parent_trace(directory)
        cold.replay_input_trace(trace, stages, directory)

    def test_rejects_altered_input_failed_response_and_missing_quit(self):
        directory = Path("/owned/parent")
        trace, stages = parent_trace(directory)
        bad_input = copy.deepcopy(trace)
        bad_input[3]["request"]["arguments"]["events"][0]["data"]["value"] += 1
        bad_response = copy.deepcopy(trace)
        bad_response[1]["response"]["id"] = True
        extra_input = copy.deepcopy(trace)
        extra_input[-1]["request"]["execute"] = "send-key"
        for bad in (bad_input, bad_response, extra_input, trace[:-1]):
            with self.subTest(bad=bad[-1]), self.assertRaises(ValueError):
                cold.replay_input_trace(bad, stages, directory)

    def test_rejects_stale_stage_and_early_quit(self):
        directory = Path("/owned/parent")
        trace, stages = parent_trace(directory)
        bad_stages = copy.deepcopy(stages)
        bad_stages[0]["qmp_index"] -= 1
        with self.assertRaises(ValueError):
            cold.replay_input_trace(trace, bad_stages, directory)
        with self.assertRaises(ValueError):
            cold.replay_input_trace(trace[:1] + trace[-1:], stages, directory)

    def test_full_frame_composition_does_not_ignore_any_actual_pixel(self):
        frames = reference_frames()
        header = len(b"P6\n800 600\n255\n")
        ready = bytearray(frames["ready"])
        listed = bytearray(frames["list"])
        status_at = header + (540 * 800 + 39) * 3
        margin_at = header + (540 * 800 + 760) * 3
        outside = header + (100 * 800 + 42) * 3
        ready[status_at] = 123
        listed[status_at] = 124
        listed[outside] = 125
        ready[margin_at] = 126
        listed[margin_at] = 127
        frames.update(ready=bytes(ready), list=bytes(listed))
        composed = cold.cold_list_frame(frames)
        self.assertEqual(composed[status_at], 123)
        self.assertEqual(composed[outside], 125)
        self.assertEqual(composed[margin_at], 127)
        for offset in (0 + header, status_at, margin_at, outside, len(composed) - 1):
            changed = bytearray(composed)
            changed[offset] ^= 1
            self.assertFalse(preview.matching_reference_frame(changed, composed))


class ColdParentTests(unittest.TestCase):
    def test_complete_replay_and_refusal_of_source_disk_and_frame_tampering(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            (root / "esp/EFI/BOOT").mkdir(parents=True)
            kernel, loader = b"kernel", b"loader"
            (root / "esp/kernel.elf").write_bytes(kernel)
            (root / "esp/EFI/BOOT/BOOTX64.EFI").write_bytes(loader)
            serial = "\n".join((*preview.BOOT, *preview.READY)).encode()
            (root / "serial.txt").write_bytes(serial)
            frames = reference_frames()
            for phase, frame in frames.items():
                (root / (phase + ".ppm")).write_bytes(frame)
            preview.volume_disk.create_image(root / "volume.before.img", "empty")
            before = (root / "volume.before.img").read_bytes()
            after = b"independently-decoded-fixture"
            for file in ("volume.img", "volume.after.img"):
                (root / file).write_bytes(after)
            manifest = {
                "kernel": {"sha256": hashlib.sha256(kernel).hexdigest()},
                "loader": {"sha256": hashlib.sha256(loader).hexdigest()},
            }
            reference = {
                "report_sha256": "a" * 64, "apps": [], "frames": frames,
                "qemu_implementation_sha256": "b" * 64,
            }
            firmware = {}
            for file, field in (
                ("OVMF_CODE.fd", "ovmf_code_sha256"),
                ("OVMF_VARS.template.fd", "ovmf_vars_template_sha256"),
                ("bios-256k.bin", "seabios_bios_sha256"),
                ("VGA.rom", "seabios_vga_sha256"),
            ):
                (root / file).write_bytes(file.encode())
                firmware[field] = preview.sha256(root / file)
            (root / "OVMF_VARS.fd").write_bytes(b"mutable guest firmware state")
            trace, stages = parent_trace(root)
            for stage in stages:
                stage["screenshot_sha256"] = hashlib.sha256(frames[stage["phase"]]).hexdigest()
            report = {
                "passed": True, "raw_qemu_exit": 0, "source_sha256": "c" * 64,
                "source_fingerprint_version": 3, "kernel_feature": "native-system-materiaal",
                "kernel_sha256": manifest["kernel"]["sha256"],
                "loader_sha256": manifest["loader"]["sha256"], "machine": "pc-q35-10.0",
                "firmware": firmware, "qemu_sha256": "d" * 64,
                "qemu_implementation_sha256": "b" * 64,
                "interactive_reference": {
                    "report_sha256": "a" * 64, "apps": [], "source_sha256": "c" * 64,
                },
                "interactive": {
                    "pixel_masks": [], "stages": stages, "disk": {"decoded": True},
                    "before_sha256": hashlib.sha256(before).hexdigest(),
                    "after_sha256": hashlib.sha256(after).hexdigest(),
                },
                "qmp_trace": trace, "serial_sha256": hashlib.sha256(serial).hexdigest(),
            }
            path = root / "result.json"
            path.write_text(json.dumps(report))
            with (
                patch.object(run_fpu, "ROOT", root),
                patch.object(preview.probe, "disk_oracle", return_value={"decoded": True}),
            ):
                def replay():
                    return cold.replay_parent(
                        root, manifest, reference, "c" * 64, "pc-q35-10.0", firmware, "d" * 64
                    )

                self.assertEqual(replay()["disk"], after)
                relative, _ = parent_trace(Path("."))
                portable = {**report, "run_directory": f"preview-run/{root.name}", "qmp_trace": relative}
                path.write_text(json.dumps(portable))
                self.assertEqual(replay()["disk"], after)
                relative[1]["request"]["arguments"]["filename"] = "../ready.ppm"
                path.write_text(json.dumps(portable))
                with self.assertRaisesRegex(ValueError, "Altered hardware input"):
                    replay()
                path.write_text(json.dumps(report))
                for file in ("OVMF_CODE.fd", "OVMF_VARS.template.fd", "bios-256k.bin", "VGA.rom"):
                    original = (root / file).read_bytes()
                    (root / file).write_bytes(original + b"tampered")
                    with self.subTest(firmware=file), self.assertRaisesRegex(ValueError, "firmware"):
                        replay()
                    (root / file).write_bytes(original)
                (root / "OVMF_VARS.fd").write_bytes(b"changed mutable state")
                self.assertEqual(replay()["disk"], after)
                for changes in (
                    {"source_sha256": "e" * 64}, {"raw_qemu_exit": False},
                    {"kernel_sha256": "f" * 64}, {"machine": "pc-q35-8.2"},
                ):
                    path.write_text(json.dumps({**report, **changes}))
                    with self.subTest(changes=changes), self.assertRaises(ValueError):
                        replay()
                path.write_text(json.dumps(report))
                (root / "volume.img").write_bytes(after + b"x")
                with self.assertRaisesRegex(ValueError, "disk"):
                    replay()
                (root / "volume.img").write_bytes(after)
                (root / "ready.ppm").write_bytes(frames["editor"])
                with self.assertRaisesRegex(ValueError, "frame"):
                    replay()

    def test_preparation_failure_removes_old_cold_success_without_vm(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            report = root / "cold-result.json"
            report.write_text('{"passed":true}')
            with (
                patch.object(run_fpu, "ROOT", root),
                patch.object(preview, "validate_build", side_effect=ValueError("Invalid build")),
                patch.object(runner.subprocess, "Popen") as start,
            ):
                with self.assertRaisesRegex(ValueError, "Invalid build"):
                    runner.run_cold(
                        build_directory=root, parent_run=root, reference_run=root,
                        bios_rom=root / "bios", vga_rom=root / "vga", machine="pc-q35-10.0",
                    )
                self.assertFalse(report.exists())
                start.assert_not_called()


class ColdLifecycleTests(unittest.TestCase):
    """Host mocks only; never native/cold execution evidence."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.build = self.root / "build"
        (self.build / "esp/EFI/BOOT").mkdir(parents=True)
        (self.build / "esp/kernel.elf").write_bytes(b"kernel")
        (self.build / "esp/EFI/BOOT/BOOTX64.EFI").write_bytes(b"loader")
        self.files = {}
        for name in ("code", "vars", "bios", "vga", "qemu"):
            self.files[name] = self.root / name
            self.files[name].write_bytes(name.encode())
        self.manifest = {
            "source_sha256": "a" * 64,
            "kernel": {"sha256": preview.sha256(self.build / "esp/kernel.elf")},
            "loader": {"sha256": preview.sha256(self.build / "esp/EFI/BOOT/BOOTX64.EFI")},
        }
        self.frames = reference_frames()
        self.expected = {"list": cold.cold_list_frame(self.frames),
                         "reopened": self.frames["reopened"]}
        self.reference = {
            "frames": self.frames, "report_sha256": "b" * 64,
            "apps": [],
            "qemu_implementation_sha256": preview.sha256(self.files["qemu"]),
        }
        self.parent = {
            "directory": self.root / "parent", "report_sha256": "c" * 64,
            "disk": b"HOST_ONLY_MOCK_DISK",
        }
        self.process = Mock()
        self.process.returncode = None
        self.process.poll.side_effect = lambda: self.process.returncode
        self.process.wait.side_effect = self.wait
        self.process.terminate.side_effect = lambda: setattr(self.process, "returncode", -15)
        self.exit_code = 0
        self.quit = False
        self.control = Mock()
        self.control.trace = []
        self.control.command.side_effect = self.command
        self.oracle_calls = 0
        self.directory = None
        stack = ExitStack()
        self.addCleanup(stack.close)
        for target, name, value in (
            (run_fpu, "ROOT", self.root),
            (preview, "validate_build", Mock(return_value=(self.build, self.manifest))),
            (preview, "ROOT", self.root),
            (preview, "source_hash", Mock(return_value="a" * 64)),
            (preview, "environment", Mock(return_value={"PATH": ""})),
            (runner.shutil, "which", Mock(return_value=str(self.files["qemu"]))),
            (preview, "firmware", Mock(return_value=(self.files["code"], self.files["vars"]))),
            (runner.subprocess, "check_output", Mock(return_value="HOST_ONLY")),
            (runner.subprocess, "Popen", Mock(side_effect=self.start)),
            (preview, "QmpPipe", Mock(return_value=self.control)),
            (runner.os, "readlink", Mock(return_value=str(self.files["qemu"]))),
            (preview, "load_reference", Mock(return_value=self.reference)),
            (cold, "replay_parent", Mock(return_value=self.parent)),
            (preview, "inspect_stopped_disk", Mock(side_effect=self.inspect)),
            (runner.time, "sleep", Mock()),
        ):
            stack.enter_context(patch.object(target, name, value))

    def start(self, command, **kwargs):
        self.directory = kwargs["cwd"]
        (self.directory / "serial.txt").write_bytes("\n".join((*preview.BOOT, *preview.READY)).encode())
        self.assertEqual((self.directory / "OVMF_VARS.fd").read_bytes(), b"vars")
        self.assertEqual((self.directory / "volume.img").read_bytes(), self.parent["disk"])
        return self.process

    def command(self, execute, arguments=None):
        index = len(self.control.trace) + 1
        request = {"execute": execute, "id": index}
        if arguments is not None:
            request["arguments"] = arguments
        self.control.trace.append({"request": request, "response": {"return": {}, "id": index}})
        if execute == "screendump":
            path = self.directory / arguments["filename"]
            path.write_bytes(self.expected[path.stem])
        elif execute == "quit":
            self.quit = True

    def wait(self, **kwargs):
        if self.process.returncode == -15:
            return -15
        self.assertTrue(self.quit)
        self.process.returncode = self.exit_code
        return self.exit_code

    def inspect(self, process, directory):
        self.assertTrue(self.quit)
        self.assertEqual(process.poll(), 0)
        self.oracle_calls += 1
        (directory / "volume.after.img").write_bytes((directory / "volume.img").read_bytes())
        return {"disk": {"HOST_ONLY": True}, "before_sha256": "d" * 64, "after_sha256": "d" * 64}

    def run_cold(self):
        self.control.trace = [
            {"request": {"execute": "qmp_capabilities", "id": 1},
             "response": {"return": {}, "id": 1}}
        ]
        return runner.run_cold(
            build_directory=self.build, parent_run=self.parent["directory"],
            reference_run=self.root / "reference", bios_rom=self.files["bios"],
            vga_rom=self.files["vga"], machine="pc-q35-10.0",
        )

    def test_exact_cold_frames_and_disk_only_after_quit_zero(self):
        result = self.run_cold()
        self.assertTrue(result["passed"])
        self.assertNotIn(str(self.root), json.dumps(result))
        self.assertEqual(self.build / result["run_directory"], self.directory)
        self.assertEqual(result["parent_run"], "parent")
        command = runner.subprocess.Popen.call_args.args[0]
        self.assertEqual(command[0], str(self.files["qemu"]))
        self.assertEqual(result["command"], ["qemu", *command[1:]])
        self.assertEqual(self.oracle_calls, 1)
        self.assertEqual([stage["phase"] for stage in result["stages"]], ["list", "reopened"])
        self.assertTrue(result["volume_unchanged"])
        self.assertEqual(cold.replay_parent.call_count, 2)
        self.assertEqual(preview.load_reference.call_count, 2)
        self.process.terminate.assert_not_called()

    def test_invalid_parent_does_not_start_vm(self):
        cold.replay_parent.side_effect = ValueError("Invalid parent")
        with self.assertRaisesRegex(ValueError, "Invalid parent"):
            self.run_cold()
        runner.subprocess.Popen.assert_not_called()
        self.assertFalse(json.loads((self.build / "cold-result.json").read_text())["passed"])

    def test_nonzero_exit_never_inspects_disk(self):
        self.exit_code = 33
        with self.assertRaisesRegex(ValueError, "raw0"):
            self.run_cold()
        self.assertEqual(self.oracle_calls, 0)
        self.assertEqual(json.loads((self.build / "cold-result.json").read_text())["raw_qemu_exit"], 33)

    def check_late_guest_failure(self, marker):
        original_command = self.command

        def late_failure(execute, arguments=None):
            original_command(execute, arguments)
            if execute == "screendump" and Path(arguments["filename"]).stem == "reopened":
                with (self.directory / "serial.txt").open("ab") as serial:
                    serial.write(("\n" + marker + "\n").encode())

        self.control.command.side_effect = late_failure
        with self.assertRaises(ValueError):
            self.run_cold()
        report = json.loads((self.build / "cold-result.json").read_text())
        self.assertFalse(report["passed"])
        self.assertEqual(report["raw_qemu_exit"], 0)
        self.assertEqual(self.oracle_calls, 0)

    def test_late_guest_panic_after_final_frame_cannot_pass(self):
        self.check_late_guest_failure("PANIC:late failure")

    def test_late_guest_fail_after_final_frame_cannot_pass(self):
        self.check_late_guest_failure("MATERIAAL:FAIL:late failure")

    def test_changed_disk_after_quit_is_rejected(self):
        original = self.inspect

        def changed(process, directory):
            result = original(process, directory)
            (directory / "volume.after.img").write_bytes(b"changed")
            return result

        preview.inspect_stopped_disk.side_effect = changed
        with self.assertRaisesRegex(ValueError, "changed writable"):
            self.run_cold()
        self.assertFalse(json.loads((self.build / "cold-result.json").read_text())["passed"])

    def test_changed_source_after_exit_is_rejected(self):
        preview.source_hash.side_effect = ["a" * 64, "e" * 64]
        with self.assertRaisesRegex(ValueError, "source, parent, reference"):
            self.run_cold()
        self.assertFalse(json.loads((self.build / "cold-result.json").read_text())["passed"])

    def test_wrong_emulator_identity_cannot_send_input(self):
        self.reference["qemu_implementation_sha256"] = "e" * 64
        with self.assertRaisesRegex(ValueError, "implementation differs"):
            self.run_cold()
        self.control.command.assert_not_called()
        self.process.terminate.assert_called_once()

    def test_mutated_frozen_executable_is_rejected(self):
        original = self.inspect

        def mutate(process, directory):
            result = original(process, directory)
            (directory / "esp/kernel.elf").write_bytes(b"modified")
            return result

        preview.inspect_stopped_disk.side_effect = mutate
        with self.assertRaisesRegex(ValueError, "frozen executable"):
            self.run_cold()
        self.assertFalse(json.loads((self.build / "cold-result.json").read_text())["passed"])

    def test_unmatched_list_stops_before_reopen_and_terminates_own_vm(self):
        ticks = iter([0, 0, 0, 0, 0, 0, 1000, 1000, 1000, 1000])
        with (
            patch.object(runner.time, "monotonic", side_effect=lambda: next(ticks, 1000)),
            patch.object(preview, "matching_reference_frame", return_value=False),
        ):
            with self.assertRaises(TimeoutError):
                self.run_cold()
        self.assertFalse(self.quit)
        self.assertFalse(any(item["request"]["execute"] == "send-key" for item in self.control.trace))
        self.assertEqual(self.oracle_calls, 0)
        self.process.terminate.assert_called_once()


class ProductBundleTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.bundle = self.root / "bundle"
        self.bundle.mkdir()
        self.addCleanup(patch.stopall)
        patch.object(run_fpu, "ROOT", self.root).start()
        files = {}
        for name in runner.PRODUCT_INPUTS:
            path = self.bundle / name
            path.parent.mkdir(parents=True, exist_ok=True)
            raw = runner.volume_disk.empty_image_bytes() if name == "volume.empty.img" else name.encode()
            path.write_bytes(raw)
            files[name] = {"sha256": hashlib.sha256(raw).hexdigest(), "size_bytes": len(raw)}
        self.manifest = {
            "schema_version": 1, "source_commit": "a" * 40, "source_fingerprint_version": 3,
            "source_sha256": "b" * 64, "kernel_feature": "native-window-session", "loader_feature": "desktop-mode",
            "session": {"width": 1280, "height": 720, "initial_processes": 8},
            "qemu": {"machine": "pc-q35-8.2", "required_rng_backend": "rng-builtin",
                     "acceptance_acceleration": "tcg,thread=single", "minimum_version": "10.2.1"}, "files": files,
        }
        self.pins = {"expected_source": "a" * 40, "manifest_sha256": "0" * 64,
                     "kernel_sha256": files["esp/kernel.elf"]["sha256"],
                     "loader_sha256": files["esp/EFI/BOOT/BOOTX64.EFI"]["sha256"]}
        self.write_manifest()

    def use_profile(self, profile):
        # The packaged empty image follows the profile's kernel volume grant (#1198 part D).
        self.manifest["kernel_feature"] = profile
        if profile == "native-window-session-net":  # as in bundles from before the five apps
            self.manifest["session"].update(app_count=2, initial_processes=9)
        raw = runner.volume_disk.empty_image_bytes(runner.volume_disk.scope_for(profile))
        (self.bundle / "volume.empty.img").write_bytes(raw)
        self.manifest["files"]["volume.empty.img"]["sha256"] = hashlib.sha256(raw).hexdigest()

    def write_manifest(self):
        raw = json.dumps(self.manifest).encode()
        (self.bundle / "manifest.json").write_bytes(raw)
        self.pins["manifest_sha256"] = hashlib.sha256(raw).hexdigest()

    def validate(self):
        return runner.validate_product_bundle(self.bundle, **self.pins)

    def test_product_disk_must_match_the_pinned_executables_even_after_rehashing(self):
        kernel, loader = (name.encode() for name in runner.PRODUCT_BASE[:2])
        for payload in (kernel, kernel + b"other"):
            disk = runner.product_image(payload, loader)
            (self.bundle / "boot.img").write_bytes(disk)
            self.manifest["files"]["boot.img"] = {"sha256": hashlib.sha256(disk).hexdigest(), "size_bytes": len(disk)}
            self.write_manifest()
            if payload == kernel:
                self.assertEqual(self.validate(), self.manifest)
            else:
                with self.assertRaisesRegex(ValueError, "boot disk"):
                    self.validate()

    def add_codec_notice(self):
        name = "licenses/image-codec-NOTICE.md"
        path = self.bundle / name
        path.parent.mkdir(exist_ok=True)
        data = b"Synthetic decoder notices"
        path.write_bytes(data)
        self.manifest["files"][name] = {"sha256": hashlib.sha256(data).hexdigest(), "size_bytes": len(data)}

    def test_pins_bind_all_supported_product_profiles_without_running_launcher(self):
        for profile in runner.PRODUCT_FEATURES:
            self.use_profile(profile)
            if profile == "native-window-session-net":
                self.add_codec_notice()
                self.manifest["session"].update(classification="public-workspace-research",
                                                authentication_integrated=False, app_count=5, initial_processes=12)
            self.write_manifest()
            self.assertEqual(self.validate(), self.manifest)

    def test_product_loader_follows_the_profile(self):
        # #1209 slice 1: net bundles carry desktop-product, older ones desktop-mode; the
        # plain window session never takes the adaptive product loader.
        for profile, loader, accepted in (("native-window-session-net", "desktop-product", True),
                                          ("native-window-session-net", "desktop-mode", True),
                                          ("native-window-session", "desktop-product", False),
                                          ("native-window-session-net", "desktop-hidpi", False)):
            with self.subTest(profile=profile, loader=loader):
                self.use_profile(profile)
                self.manifest["loader_feature"] = loader
                self.write_manifest()
                if accepted:
                    self.assertEqual(self.validate(), self.manifest)
                else:
                    with self.assertRaisesRegex(ValueError, "probe builds are forbidden"):
                        self.validate()

    def test_apps_bundle_binds_five_apps_and_twelve_processes(self):
        self.use_profile("native-window-session-net")
        session = self.manifest["session"]
        session.update(classification="public-workspace-research", authentication_integrated=False,
                       app_count=5, initial_processes=12)
        self.write_manifest()
        with self.assertRaisesRegex(ValueError, "image-codec"):
            self.validate()
        self.add_codec_notice()
        self.write_manifest()
        self.assertEqual(self.validate(), self.manifest)
        for key, value in (("app_count", 2), ("app_count", 3), ("app_count", 5.0),
                           ("initial_processes", 9), ("initial_processes", 10),
                           ("classification", "other"), ("authentication_integrated", True)):
            old = session[key]
            session[key] = value
            self.write_manifest()
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                self.validate()
            session[key] = old

    def test_wrong_external_pins_cannot_be_replaced_with_manifest_claims(self):
        for key in self.pins:
            old = self.pins[key]
            self.pins[key] = "f" * len(old)
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.validate()
            self.pins[key] = old

    def test_probe_invalid_schema_geometry_and_rng_are_rejected(self):
        cases = (("kernel_feature", "native-window-session-probe"), ("schema_version", True),
                 ("source_fingerprint_version", True), ("source_sha256", "not-a-hash"),
                 ("loader_feature", "default"), ("session", {"width": 1280, "height": 600, "initial_processes": 8}),
                 ("qemu", {**self.manifest["qemu"], "required_rng_backend": "rng-random"}))
        for key, value in cases:
            old = self.manifest[key]
            self.manifest[key] = value
            self.write_manifest()
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.validate()
            self.manifest[key] = old

    def test_noncanonical_paths_and_duplicate_json_keys_are_rejected(self):
        for name in ("../escape", "/absolute", "esp/./alias", "esp//alias", "esp/../alias",
                     "esp\\alias", "C:/drive", "esp/file,readonly=off", "ESP/KERNEL.ELF", "manifest.json"):
            self.manifest["files"][name] = {"sha256": "c" * 64, "size_bytes": 1}
            self.write_manifest()
            with self.subTest(name=name), self.assertRaises(ValueError):
                self.validate()
            del self.manifest["files"][name]
        raw = json.dumps(self.manifest).encode().replace(b'"schema_version": 1', b'"schema_version": 1, "schema_version": 1')
        (self.bundle / "manifest.json").write_bytes(raw)
        self.pins["manifest_sha256"] = hashlib.sha256(raw).hexdigest()
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            self.validate()

    def legacy_format(self):
        """Turn the fixture into a pre-change SeaBIOS bundle (as FR-R02 C6 was packaged)."""
        for name in runner.FIRMWARE_FILES[runner.OVMF_ONLY]:
            (self.bundle / name).unlink()
            del self.manifest["files"][name]
        for name in (*runner.FIRMWARE_FILES[runner.LEGACY_SEABIOS], "licenses/SeaBIOS-COPYRIGHT"):
            raw = name.encode()
            (self.bundle / name).write_bytes(raw)
            self.manifest["files"][name] = {"sha256": hashlib.sha256(raw).hexdigest(), "size_bytes": len(raw)}
        self.write_manifest()

    def test_pre_change_seabios_bundle_is_still_verified_and_accepted(self):
        self.legacy_format()
        self.assertEqual(self.validate(), self.manifest)
        self.assertEqual(runner.bundle_firmware(self.manifest["files"]), runner.LEGACY_SEABIOS)
        path = self.bundle / "VGA.rom"
        path.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "differs from manifest"):
            self.validate()

    def test_mixed_or_half_firmware_formats_are_rejected(self):
        ovmf = runner.FIRMWARE_FILES[runner.OVMF_ONLY]
        for extra, drop in ((("VGA.rom",), ()), (("bios-256k.bin", "VGA.rom"), ()),
                            (("licenses/SeaBIOS-COPYRIGHT",), ()), ((), ovmf[:1]), ((), ovmf)):
            for name in extra:
                self.manifest["files"][name] = {"sha256": hashlib.sha256(name.encode()).hexdigest(),
                                                "size_bytes": len(name.encode())}
                (self.bundle / name).write_bytes(name.encode())
            saved = {name: self.manifest["files"].pop(name) for name in drop}
            self.write_manifest()
            with self.subTest(extra=extra, drop=drop), self.assertRaisesRegex(ValueError, "firmware format"):
                self.validate()
            for name in extra:
                del self.manifest["files"][name]
                (self.bundle / name).unlink()
            self.manifest["files"].update(saved)
        self.write_manifest()
        self.assertEqual(self.validate(), self.manifest)

    def test_changed_file_size_hash_and_extra_esp_payload_are_rejected(self):
        path = self.bundle / "OVMF_CODE.fd"
        original = path.read_bytes()
        for raw in (original + b"x", b"x" * len(original)):
            path.write_bytes(raw)
            with self.assertRaisesRegex(ValueError, "differs from manifest"):
                self.validate()
        path.write_bytes(original)
        (self.bundle / "esp/unlisted.efi").write_bytes(b"not declared")
        with self.assertRaisesRegex(ValueError, "undeclared"):
            self.validate()

    def test_links_and_nonempty_input_disk_are_rejected_even_with_matching_hashes(self):
        path = self.bundle / "OVMF_CODE.fd"
        raw = path.read_bytes()
        alias = self.root / "alias"
        os.link(path, alias)
        with self.assertRaisesRegex(ValueError, "Hardlinked"):
            self.validate()
        alias.unlink()
        path.unlink()
        alias.write_bytes(raw)
        path.symlink_to(alias)
        with self.assertRaisesRegex(ValueError, "Symlink"):
            self.validate()
        path.unlink()
        path.write_bytes(raw)
        seeded = volume_image((1, {0: runner.PRODUCT_TEXT}))
        (self.bundle / "volume.empty.img").write_bytes(seeded)
        self.manifest["files"]["volume.empty.img"]["sha256"] = hashlib.sha256(seeded).hexdigest()
        self.write_manifest()
        with self.assertRaisesRegex(ValueError, "canonical empty"):
            self.validate()

    def test_invalid_bundle_removes_old_pass_and_cannot_start_vm(self):
        build = self.root / "build"
        build.mkdir()
        (build / "product-cold-result.json").write_text('{"passed": true}')
        self.pins["manifest_sha256"] = "0" * 64
        with patch.object(runner.subprocess, "Popen") as launch, self.assertRaises(ValueError):
            runner.run_product_cold(build_directory=build, bundle=self.bundle, **self.pins)
        launch.assert_not_called()
        latest = json.loads((build / "product-cold-result.json").read_text())
        self.assertIs(latest["passed"], False)
        self.assertIn("manifest", latest["error"])
        self.assertNotIn(str(self.root), json.dumps(latest))
        self.assertEqual(json.loads((build / latest["run_directory"] / "result.json").read_text()), latest)

    def product_lifecycle(self, *, exit_code=0, persist=True, late_failure=False,
                          unfiltered_search=False, missing_search_match=False, settings=None):
        """Host harness counterexamples, explicitly not native execution evidence.

        `settings` selects the 676-sector settings profile: a dict with the SHOWN word of
        boot 2's read-back ("boot2"), whether boot 1 persists the record ("persist"), what
        boot 1 reports after the settings keys ("confirm": "served", "unserved" without a
        SERVED increase, or "none"), whether it shows the saved record before them ("early"),
        whether boots 2 and 3 repaint Light and Contrast ("light", "reopened_contrast") and
        which (boot, region) of the system contrast frames stays dark ("dark")."""
        if settings is not None:
            settings = {"boot2": runner.SETTINGS_BOOT_2[0], "persist": True, "confirm": "served",
                        "early": False, "reopened_contrast": True, "dark": None,
                        "boot3": runner.SETTINGS_BOOT_3[0], "served": 1, "light": True, **settings}
            self.use_profile("native-window-session-net")
            self.write_manifest()
        build = self.root / "build"
        emulator = self.root / "qemu"
        emulator.write_bytes(b"host lifecycle fixture, never executed")
        (self.root / "tools").mkdir()
        for name in ("run_materiaal_cold.py", "product_serial.py", "run_materiaal_preview.py", "run_graphics.py", "run_fpu.py",
                     "soak_check.py", "volume_disk.py", "common.py", "evidence_paths.py", "package_windows_qemu.py",
                     "run_settings.py", "run_volume.py", "hw_inventory_image.py"):
            (self.root / "tools" / name).write_bytes(name.encode())
        width, height = 1280, 720
        row = b"".join(bytes((x % 256, 90, 50)) for x in range(width))
        pixels = bytearray(row * height)
        for x, y, color in ((48, 615, b"\x0d\x10\x20"), (884, 615, b"\x0d\x10\x20"),
                            (780, 148, b"\xee\xf1\xf8"), (870, 148, b"\xee\xf1\xf8"),
                            (300, 350, b"\x12\x16\x2a")):
            at = (y * width + x) * 3
            pixels[at:at + 3] = color
        for y in range(344, 376):
            at = (y * width + 72) * 3
            pixels[at:at + 160 * 3] = b"\xee\xf1\xf8" * 160
        frame = b"P6\n1280 720\n255\n" + pixels

        # Distinct synthetic header crops. Each notification lags one frame.
        notices = {"copied": b"C", "offered": b"P"}
        notice_hashes = {stage: hashlib.sha256(mark * (160 * 22 * 3)).hexdigest()
                         for stage, mark in notices.items()}

        def search_frame(matched, *, light=False):
            # Synthetic pixel states test only the host observer. These are
            # deliberately not native screenshots or drawing-correctness data.
            state = bytearray(pixels)

            def fill(x, y, w, h, color):
                for row in range(y, y + h):
                    start = (row * width + x) * 3
                    state[start:start + w * 3] = color * w

            if light:
                fill(0, 0, 1280, 44, b"\xed\xf0\xf7")
                fill(24, 76, 888, 38, b"\xff\xfd\xf9")
                fill(928, 102, 328, 38, b"\xff\xfd\xf9")
                if not settings.get("stale_orbit"):
                    fill(0, 682, 1280, 38, b"\xff\xff\xff")
                if not settings.get("stale_files"):
                    fill(620, 550, 64, 8, b"\xff\xfd\xf9")
                    fill(58, 174, 50, 25, b"\xff\xfd\xf9")
                    fill(58, 174, 28, 12, b"\x15\x1d\x31")
                    if settings.get("stale_heading"):
                        fill(87, 174, 16, 12, b"\x11\x14\x1d")
                if not settings.get("stale_calculator"):
                    fill(984, 250, 64, 8, b"\xfb\xfc\xfe")
                    fill(932, 604, 320, 16, b"\xfb\xfc\xfe")
                    fill(956, 604, 272, 16, b"\xff\xff\xff")
                    if not settings.get("blank_history"):
                        fill(966, 608, 10, 8, b"\x11\x17\x26")
                    if settings.get("stale_history"):
                        fill(1180, 610, 16, 8, b"\x22\x26\x3a")
                    if settings.get("dark_history_inset"):
                        fill(1180, 610, 16, 8, b"\x08\x0a\x16")
                    if settings.get("stale_gutter"):
                        fill(932, 610, 16, 8, b"\x22\x26\x3a")
                    fill(955, 380, 260, 145, b"\xfb\xfc\xfe")
                    if not settings.get("blank_keys"):
                        fill(975, 396, 12, 12, b"\x11\x17\x26")
                    if settings.get("black_keys"):
                        fill(955, 380, 260, 145, b"\0\0\0")
                    if settings.get("stale_key_tile"):
                        fill(1100, 400, 16, 16, b"\x22\x26\x3a")
            for x in (60, 884):
                fill(x, 615, 1, 1, b"\xff\xfd\xf9" if light else b"\x11\x14\x1d")
            fill(58, 220, 429, 130, b"\x11\x14\x1d")
            if matched:
                fill(58, 220, 429, 62, b"\x20\x24\x33")
                fill(58, 282, 429, 1, b"\x39\x3d\x49")
                fill(114, 226, 220, 24, b"\xee\xf1\xf8")
            elif matched is False:
                fill(110, 260, 220, 24, b"\xee\xf1\xf8")
                fill(110, 292, 320, 24, b"\xb0\xbb\xd0")
            return b"P6\n1280 720\n255\n" + state

        processes, controls, commands = [], [], []
        tick = [0.0]

        def clock():
            tick[0] += 0.02
            return tick[0]

        def launch(command, **kwargs):
            number = len(processes) + 1
            cwd = kwargs["cwd"]
            boot = cwd / f"boot-{number}"
            serial = ProductSaveEvidenceTests.ready
            if settings is not None:
                serial += (shown(runner.SETTINGS_BOOT_1[0]) if number == 1
                           else shown(settings[f"boot{number}"], settings["served"]))
                if number == 1 and settings["early"]:
                    serial += shown(runner.SETTINGS_BOOT_1[1])
            (boot / "serial.txt").write_bytes(serial)
            self.assertEqual((boot / "OVMF_VARS.fd").read_bytes(), b"OVMF_VARS.template.fd")
            self.assertEqual(command[command.index("-qmp") + 1], "stdio")
            self.assertEqual(command[command.index("-nic") + 1], "none")
            self.assertIn("rng-builtin,id=rng0", command)
            self.assertFalse(any("/dev/" in word or "socket" in word or "hostfwd" in word for word in command))
            self.assertNotIn("-netdev", command)
            process = Mock(pid=123, returncode=None)
            process.poll.side_effect = lambda: process.returncode
            process.wait.side_effect = lambda **_: process.returncode
            process.terminate.side_effect = lambda: setattr(process, "returncode", -15)
            processes.append(process)
            commands.append(command)
            process.directory, process.boot, process.command = cwd, boot, command
            return process

        def control_for(process, deadline):
            number = len(controls) + 1
            ready_at = tick[0] + (settings.get("paint_delay", 0) if number == 3 else 0)
            control = Mock()
            control.trace = [{"request": {"execute": "qmp_capabilities", "id": 1},
                              "response": {"return": {}, "id": 1}}]
            sent = []

            def command(name, arguments=None):
                index = len(control.trace) + 1
                control.trace.append({"request": {"execute": name, "arguments": arguments, "id": index},
                                      "response": {"return": {}, "id": index}})
                if name == "screendump":
                    path = process.directory / arguments["filename"]
                    self.assertFalse(path.exists(), "raw screenshot must not be overwritten")
                    system = settings is not None and (number == 3 or path.name.startswith("desktop-contrast-"))
                    dark = settings["dark"][1] if system and settings["dark"] and settings["dark"][0] == number else None
                    if path.name.startswith("ready-") and tick[0] < ready_at:
                        path.write_bytes(frame)  # previous theme, before the contrast repaint
                        return {}
                    if system and not path.name.startswith("settings-"):
                        search = (path.name.startswith("search-match-") if path.name.startswith("search-")
                                  else None)
                        path.write_bytes(contrast_scene(dark=dark, search=search))
                    elif path.name.split("-")[0] in notices and path.stem.endswith("-0001"):
                        stage = path.name.split("-")[0]
                        if settings.get("missing_notice") == stage:
                            tick[0] += 901
                            path.write_bytes(frame)
                            return {}
                        state = bytearray(pixels)
                        for y in range(10, 32):
                            at = (y * width + 300) * 3
                            state[at:at + 480] = notices[stage] * 480
                        path.write_bytes(b"P6\n1280 720\n255\n" + state)
                    elif path.name.startswith("ready-"):
                        path.write_bytes(search_frame(None, light=settings is not None and number == 2))
                    elif path.name.startswith("search-empty-"):
                        path.write_bytes(search_frame(unfiltered_search))
                    elif path.name.startswith("search-match-"):
                        path.write_bytes(search_frame(not missing_search_match))
                    elif path.name.startswith("settings-light-"):
                        path.write_bytes(settings_panel_frame(False, light=number == 1 or settings["light"]))
                    elif path.name.startswith("settings-reopened-"):
                        path.write_bytes(settings_panel_frame(settings["reopened_contrast"]))
                    elif path.name.startswith("settings-"):
                        path.write_bytes(settings_panel_frame(path.name.startswith("settings-contrast-")))
                    else:
                        path.write_bytes(frame)
                if name == "send-key":
                    sent.append(arguments["keys"][0]["data"] if len(arguments["keys"]) == 1 else None)
                    # Each Settings activation is confirmed with one more SERVED.
                    flat = runner.SETTINGS_KEYS
                    for step, codes in enumerate(((), *runner.SETTINGS_CHANGE_KEYS), 1):
                        flat = (*flat, *codes)
                        if (settings is not None and number == 1 and settings["confirm"] != "none"
                                and (step == 1 or codes) and tuple(sent[-len(flat):]) == flat):
                            served = 1 if settings["confirm"] == "unserved" else step + 1
                            transcript = process.boot / "serial.txt"
                            transcript.write_bytes(transcript.read_bytes() + shown(runner.SETTINGS_BOOT_1[step], served))
                    if (settings is not None and number == 2
                            and tuple(sent) == runner.SETTINGS_REOPEN_KEYS + runner.SETTINGS_CONTRAST_KEYS):
                        transcript = process.boot / "serial.txt"
                        transcript.write_bytes(transcript.read_bytes() + shown(runner.SETTINGS_BOOT_2[1], 2))
                if name == "send-key" and [key["data"] for key in arguments["keys"]] == ["ctrl", "s"]:
                    transcript = process.boot / "serial.txt"
                    transcript.write_bytes(transcript.read_bytes() + ProductSaveEvidenceTests.ack.replace(
                        b"LENGTH:00000000000000000011", f"LENGTH:{len(runner.PRODUCT_TEXT) + (number > 1):020d}".encode()))
                if name == "quit":
                    if persist and settings is not None:
                        commits = [(0, runner.PRODUCT_TEXT)]
                        if settings["persist"]:
                            commits.append((16, LIGHT_RECORD))
                        if number >= 2:
                            commits.append((17, CONTRAST_RECORD))
                        if number == 3:
                            commits.append((0, runner.PRODUCT_TEXT + b"x"))
                        (process.directory / "volume.img").write_bytes(settings_image(*commits))
                    elif persist:
                        tables = [(1, {0: runner.PRODUCT_TEXT})]
                        if number == 2:
                            tables.append((2, {0: runner.PRODUCT_TEXT + b"x"}))
                        (process.directory / "volume.img").write_bytes(volume_image(*tables))
                    if late_failure:
                        transcript = process.boot / "serial.txt"
                        transcript.write_bytes(transcript.read_bytes() + b"PANIC:after-qmp-quit\n")
                    (process.boot / "OVMF_VARS.fd").write_bytes(b"modified by this boot")
                    process.returncode = exit_code
                return {}

            control.command.side_effect = command
            controls.append(control)
            return control

        with ExitStack() as stack:
            for target, name, value in (
                (preview, "ROOT", self.root), (preview, "environment", lambda: {"PATH": str(self.root)}),
                (runner.shutil, "which", lambda *a, **k: str(emulator)),
                (runner.subprocess, "run", Mock(return_value=Mock(stdout="QEMU emulator version 10.0.13\n"))),
                (runner.subprocess, "check_output", Mock(return_value="c" * 40 + "\n")),
                (runner.subprocess, "Popen", launch), (preview, "QmpPipe", control_for),
                (runner.os, "readlink", lambda _: str(emulator)), (runner.time, "monotonic", clock),
                (runner.time, "sleep", lambda _: None),
            ):
                stack.enter_context(patch.object(target, name, value))
            stack.enter_context(patch.object(runner, "CLIPBOARD_LABELS", notice_hashes))
            oracle = stack.enter_context(patch.object(runner, "verify_product_disk", wraps=runner.verify_product_disk))
            failure = None
            try:
                runner.run_product_cold(build_directory=build, bundle=self.bundle, **self.pins)
            except (ValueError, TimeoutError) as error:
                failure = error
        report = json.loads((build / "product-cold-result.json").read_text())
        return report, failure, oracle, controls, processes

    def test_two_fresh_processes_keep_disk_and_reset_firmware_with_recorded_quits(self):
        report, failure, oracle, controls, processes = self.product_lifecycle()
        self.assertIsNone(failure)
        self.assertTrue(report["passed"])
        self.assertNotIn(str(self.root), json.dumps(report))
        for process in processes:
            self.assertEqual(self.root / "build" / report["run_directory"], process.directory)
            self.assertEqual(process.command[0], str(self.root / "qemu"))
            command = json.loads((process.boot / "command.json").read_text())
            self.assertEqual(command, ["qemu", *process.command[1:]])
            self.assertNotIn(str(self.root), (process.boot / "qmp.json").read_text())
        self.assertFalse(report["guest_clean_shutdown"])
        self.assertFalse(report["qemu_meets_bundle_minimum"])
        self.assertEqual(oracle.call_count, 2)
        self.assertEqual(len(processes), 2)
        first, second = report["boots"]
        self.assertEqual(first["disk_after_sha256"], second["disk_before_sha256"])
        self.assertEqual(first["firmware_vars_before_sha256"], second["firmware_vars_before_sha256"])
        for control in controls:
            self.assertEqual(control.trace[-1]["request"]["execute"], "quit")
        keys = [[key["data"] for key in item["request"]["arguments"]["keys"]]
                for item in controls[1].trace if item["request"]["execute"] == "send-key"]
        self.assertEqual(keys, [["ctrl", "f"], *[[char] for char in runner.PRODUCT_NEGATIVE_QUERY],
                                *[["backspace"] for _ in runner.PRODUCT_NEGATIVE_QUERY],
                                *[[char] for char in runner.PRODUCT_QUERY], ["ret"], ["end"], ["x"], ["ctrl", "s"]])
        self.assertIn(runner.PRODUCT_QUERY.encode(), runner.PRODUCT_TEXT)
        self.assertNotIn(runner.PRODUCT_QUERY, "Nieuw document".lower())
        self.assertNotIn(runner.PRODUCT_NEGATIVE_QUERY.encode(), runner.PRODUCT_TEXT.lower())
        self.assertNotIn(runner.PRODUCT_NEGATIVE_QUERY, "Nieuw document".lower())
        self.assertEqual(report["cold_search_query"], runner.PRODUCT_QUERY)
        self.assertEqual(report["cold_negative_search_query"], runner.PRODUCT_NEGATIVE_QUERY)
        observed = [s for s in second["stages"] if "unready" not in s]
        self.assertEqual([s["stage"] for s in observed], ["ready", "search-empty", "search-match", "reopened", "saved"])
        self.assertEqual([s["search_result_rows_observed"] for s in observed if "search_result_rows_observed" in s], [0, 1])
        open_at = next(i for i, item in enumerate(controls[1].trace)
                       if item["request"].get("execute") == "send-key"
                       and [k["data"] for k in item["request"]["arguments"]["keys"]] == ["ret"])
        self.assertLess(observed[2]["qmp_index"], open_at + 1)

    def test_first_paint_delay_still_requires_the_complete_contrast_desktop(self):
        report, failure, _, _, _ = self.product_lifecycle(settings={"paint_delay": 65})
        self.assertIsNone(failure)
        self.assertTrue(report["passed"])
        frames = [f for f in report["boots"][2]["stages"] if f["stage"] == "ready"]
        self.assertIn("unready", frames[0])
        self.assertNotIn("unready", frames[-1])
        self.assertLessEqual(len(frames), 80)

    def test_persistent_paint_delay_never_allows_input(self):
        report, failure, _, controls, _ = self.product_lifecycle(settings={"paint_delay": 300})
        self.assertFalse(report["passed"])
        self.assertIsNotNone(failure)
        requests = [item["request"]["execute"] for item in controls[2].trace]
        self.assertNotIn("send-key", requests)
        self.assertEqual(requests.count("screendump"), 80)

    def test_settings_profile_restores_motion_light_and_contrast_through_the_ui_across_cold_boots(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(settings={})
        self.assertIsNone(failure)
        self.assertTrue(report["passed"])
        self.assertIs(report["settings_domain2_verified"], True)
        first, light, final = report["boots"]
        self.assertEqual(len(processes), 3)
        self.assertEqual(oracle.call_count, 2)
        self.assertEqual(first["disk_after_sha256"], light["disk_before_sha256"])
        self.assertEqual(light["disk_after_sha256"], final["disk_before_sha256"])
        self.assertIsNone(light["save_ack"])
        keys = [[key["data"] for key in item["request"]["arguments"]["keys"]]
                for item in controls[0].trace if item["request"]["execute"] == "send-key"]
        expected = [*runner.SETTINGS_KEYS, *(code for codes in runner.SETTINGS_CHANGE_KEYS for code in codes)]
        self.assertEqual(keys[-len(expected):], [[code] for code in expected])
        # The settings change follows the confirmed document save.
        self.assertEqual(keys[-len(expected) - 1], ["ctrl", "s"])
        # The suffix must come from Calculator, never from typing the expected answer.
        self.assertEqual(keys[:-len(expected) - 1], [
            ["ret"], *[[c] for c in "baryon"], ["spc"], ["alt", "tab"],
            ["4"], ["0"], ["5"], ["2"], ["slash"], ["2"], ["ret"],
            ["ctrl", "r"], ["ctrl", "c"], ["alt", "tab"], ["ctrl", "v"]])
        for stage, following in (("copied", ["alt", "tab"]), ("offered", ["ctrl", "s"])):
            pending, shown = [r for r in first["stages"] if r["stage"] == stage]
            self.assertIn("unready", pending)
            self.assertNotIn("unready", shown)
            request = controls[0].trace[shown["qmp_index"]]["request"]
            self.assertEqual([k["data"] for k in request["arguments"]["keys"]], following)
        light_keys = [item["request"]["arguments"]["keys"][0]["data"]
                      for item in controls[1].trace if item["request"]["execute"] == "send-key"]
        self.assertEqual(light_keys, [*runner.SETTINGS_REOPEN_KEYS, *runner.SETTINGS_CONTRAST_KEYS,
                                      *runner.SETTINGS_CLOSE_KEYS])
        self.assertEqual(first["settings_disk"]["value"], runner.SETTINGS_LIGHT)
        self.assertEqual(light["settings_shown"], list(runner.SETTINGS_BOOT_2))
        self.assertTrue(light["stages"][0]["light_shell_observed"])
        self.assertTrue(light["stages"][0]["light_apps_observed"])
        for entry in (light, final):
            self.assertGreater(entry["settings_served_before_input"], 0)
            self.assertEqual(entry["stages"][0]["stage"], "ready")
            self.assertLess(entry["settings_shown_s"], entry["stages"][0]["elapsed_s"])
        second_keys = [[key["data"] for key in item["request"]["arguments"]["keys"]]
                       for item in controls[2].trace if item["request"]["execute"] == "send-key"]
        # Boot 3 only reopens Accessibility after its save: no control is activated.
        reopen = len(runner.SETTINGS_REOPEN_KEYS)
        self.assertEqual(second_keys[-reopen:], [[code] for code in runner.SETTINGS_REOPEN_KEYS])
        self.assertNotIn(["f3"], second_keys[:-reopen])
        self.assertEqual(second_keys[-reopen - 1], ["ctrl", "s"])
        for entry in (light, final):
            self.assertEqual(entry["settings_disk"]["value"], runner.SETTINGS_CONTRAST)
            self.assertEqual(entry["settings_disk"]["objects"], [16, 17])
        self.assertEqual(final["settings_shown"], [runner.SETTINGS_CONTRAST | runner.SETTINGS_SHOWN])
        palettes = {stage["stage"]: stage["settings_theme"] for entry in report["boots"]
                    for stage in entry["stages"] if stage["stage"].startswith("settings-") and "unready" not in stage}
        self.assertEqual(palettes, {"settings-dark": "dark", "settings-light": "light",
                                    "settings-light-reopened": "light", "settings-contrast": "contrast",
                                    "settings-reopened": "contrast"})
        # After the change the desktop, dock and both app windows paint it, on both boots.
        system = [(entry["boot"], stage["stage"]) for entry in report["boots"] for stage in entry["stages"]
                  if "system_contrast_regions" in stage]
        self.assertEqual(system, [(2, "desktop-contrast"), (3, "ready"), (3, "search-empty"),
                                  (3, "search-match"), (3, "reopened"), (3, "saved")])

    def test_missing_clipboard_confirmation_stops_before_save(self):
        for stage in ("copied", "offered"):
            with self.subTest(stage=stage):
                shutil.rmtree(self.root / "build", ignore_errors=True)
                shutil.rmtree(self.root / "tools", ignore_errors=True)
                # The frames of this fixture are not real pictures.
                with patch.object(runner, "encode_png", side_effect=lambda frame: b"PNG of " + frame):
                    report, failure, oracle, controls, _ = self.product_lifecycle(settings={"missing_notice": stage})
                self.assertIsInstance(failure, TimeoutError)
                self.assertFalse(report["passed"])
                oracle.assert_not_called()
                last = report["boots"][0]["stages"][-1]
                self.assertEqual(last["stage"], stage)
                run = self.root / "build/run" / Path(report["run_directory"]).name
                self.assertEqual((run / "failed-screen.png").read_bytes(), b"PNG of " + (run / last["file"]).read_bytes())
                self.assertFalse(any([k["data"] for k in r["request"]["arguments"]["keys"]] == ["ctrl", "s"]
                                     for r in controls[0].trace if r["request"]["execute"] == "send-key"))

    def test_a_region_left_dark_after_the_contrast_change_never_passes(self):
        for boot, region in ((2, "files-body"), (2, "header"), (3, "calculator-body"), (3, "desktop-left")):
            with self.subTest(boot=boot, region=region):
                shutil.rmtree(self.root / "build", ignore_errors=True)
                shutil.rmtree(self.root / "tools", ignore_errors=True)
                report, failure, _, _, processes = self.product_lifecycle(settings={"dark": (boot, region)})
                self.assertIn("did not paint", str(failure))
                self.assertFalse(report["passed"])
                self.assertEqual(len(processes), boot)
                unready = [stage["unready"] for stage in report["boots"][-1]["stages"] if "unready" in stage]
                self.assertTrue(unready)

    def test_light_read_back_with_dark_pixels_never_passes(self):
        report, failure, _, _, processes = self.product_lifecycle(settings={"light": False})
        self.assertIn("did not paint", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 2)

    def test_light_read_back_without_a_service_reply_never_accepts_input(self):
        report, failure, _, controls, _ = self.product_lifecycle(settings={"served": 0})
        self.assertIsInstance(failure, TimeoutError)
        self.assertFalse(report["passed"])
        self.assertFalse(any(item["request"]["execute"] == "send-key" for item in controls[1].trace))

    def test_light_chrome_cannot_substitute_for_files(self):
        self.assert_light_refused("stale_files")

    def test_light_chrome_cannot_substitute_for_calculator(self):
        self.assert_light_refused("stale_calculator")

    def test_blank_history_control_is_refused(self):
        self.assert_light_refused("blank_history")

    def test_stale_dark_tile_in_history_is_refused(self):
        self.assert_light_refused("stale_history")

    def test_dark_calculator_inset_in_light_history_is_refused(self):
        self.assert_light_refused("dark_history_inset")

    def test_unrestored_canvas_beside_history_is_refused(self):
        self.assert_light_refused("stale_gutter")

    def test_light_calculator_background_without_keys_is_refused(self):
        self.assert_light_refused("blank_keys")

    def test_dark_tile_in_light_files_heading_is_refused(self):
        self.assert_light_refused("stale_heading")

    def test_unpainted_calculator_keys_cannot_supply_dark_ink(self):
        self.assert_light_refused("black_keys")

    def test_stale_dark_calculator_tile_beside_light_keys_is_refused(self):
        self.assert_light_refused("stale_key_tile")

    def test_light_readback_cannot_pass_with_an_unpainted_orbit(self):
        self.assert_light_refused("stale_orbit")

    def assert_light_refused(self, fault):
        report, failure, _, controls, _ = self.product_lifecycle(settings={fault: True})
        self.assertIn("did not paint", str(failure))
        self.assertFalse(report["passed"])
        self.assertFalse(any(item["request"]["execute"] == "send-key" for item in controls[1].trace))

    def test_a_read_back_contrast_record_that_is_not_painted_never_passes(self):
        report, failure, _, _, processes = self.product_lifecycle(settings={"reopened_contrast": False})
        self.assertIn("did not paint", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 3)

    def test_settings_defaults_after_cold_boot_are_not_a_read_back(self):
        report, failure, _, controls, _ = self.product_lifecycle(settings={"boot2": runner.SETTINGS_BOOT_1[0]})
        self.assertIn("unexpected settings record", str(failure))
        self.assertFalse(report["passed"])
        second_keys = [item for item in controls[1].trace if item["request"]["execute"] == "send-key"]
        self.assertEqual(second_keys, [], "no input after a failed read-back")

    def test_a_shown_but_unpersisted_setting_fails_the_disk_check(self):
        report, failure, oracle, _, processes = self.product_lifecycle(settings={"persist": False})
        self.assertIn("settings record differs", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 1)

    def test_an_unconfirmed_or_unserved_settings_change_never_passes(self):
        for confirm in ("none", "unserved"):
            with self.subTest(confirm=confirm):
                shutil.rmtree(self.root / "build", ignore_errors=True)
                shutil.rmtree(self.root / "tools", ignore_errors=True)
                report, failure, oracle, _, processes = self.product_lifecycle(settings={"confirm": confirm})
                self.assertIsInstance(failure, TimeoutError)
                self.assertFalse(report["passed"])
                self.assertEqual(len(processes), 1)
                oracle.assert_not_called()

    def test_a_saved_record_before_the_settings_input_is_not_ui_evidence(self):
        report, failure, oracle, controls, _ = self.product_lifecycle(settings={"early": True})
        self.assertIn("before the settings input", str(failure))
        self.assertFalse(report["passed"])
        keys = [item for item in controls[0].trace if item["request"]["execute"] == "send-key"]
        self.assertNotIn("f3", [key["data"] for item in keys for key in item["request"]["arguments"]["keys"]])
        oracle.assert_not_called()

    def test_each_firmware_format_boots_with_its_own_vga_device_and_no_bios_option(self):
        # Each format's own launcher device: the current one pins 4 MiB (#1209 slice 1).
        devices = {"ovmf-only": "VGA,vgamem_mb=4,romfile=", "legacy-seabios": "VGA,vgamem_mb=16,romfile=VGA.rom"}
        for firmware in ("ovmf-only", "legacy-seabios"):
            with self.subTest(firmware=firmware):
                if firmware == "legacy-seabios":
                    shutil.rmtree(self.root / "build")
                    shutil.rmtree(self.root / "tools")
                    self.legacy_format()
                report, failure, _, _, processes = self.product_lifecycle()
                self.assertIsNone(failure)
                self.assertTrue(report["passed"])
                self.assertEqual(report["bundle_firmware"], firmware)
                for process in processes:
                    command = process.command
                    self.assertEqual(command[command.index("-device") + 1], devices[firmware])
                    self.assertNotIn("-bios", command)
                    self.assertIn("if=pflash,unit=0,format=raw,readonly=on,file=OVMF_CODE.fd", command)

    def test_unfiltered_search_cannot_reopen_and_save_the_only_document(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(unfiltered_search=True)
        self.assertIsNotNone(failure)
        self.assertFalse(report["passed"])
        self.assertEqual(oracle.call_count, 1, "second disk must not satisfy a missing negative-query observation")
        keys = [[key["data"] for key in item["request"]["arguments"]["keys"]]
                for item in controls[1].trace if item["request"]["execute"] == "send-key"]
        self.assertNotIn(["ret"], keys)
        self.assertNotIn(["ctrl", "s"], keys)

    def test_empty_positive_search_cannot_be_substituted_by_a_successful_open(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(missing_search_match=True)
        self.assertIsNotNone(failure)
        self.assertFalse(report["passed"])
        self.assertEqual(oracle.call_count, 1)
        keys = [[key["data"] for key in item["request"]["arguments"]["keys"]]
                for item in controls[1].trace if item["request"]["execute"] == "send-key"]
        self.assertNotIn(["ret"], keys)
        self.assertNotIn(["ctrl", "s"], keys)

    def test_nonzero_exit_cannot_inspect_disk_or_start_cold_vm(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(exit_code=2)
        self.assertIn("raw0", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 1)
        oracle.assert_not_called()
        self.assertEqual(report["boots"][0]["raw_qemu_exit"], 2)

    def test_false_guest_ack_without_persisted_bytes_cannot_pass(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(persist=False)
        self.assertIn("missing or changed", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 1)
        self.assertEqual(oracle.call_count, 1)

    def test_late_panic_after_quit_is_rejected_before_disk_inspection(self):
        report, failure, oracle, controls, processes = self.product_lifecycle(late_failure=True)
        self.assertIn("guest reported a failure", str(failure))
        self.assertFalse(report["passed"])
        self.assertEqual(len(processes), 1)
        oracle.assert_not_called()


class ProductSettingsEvidenceTests(unittest.TestCase):
    """Settings-profile verdicts on synthetic serial and v4 images (host only)."""
    default, saved, large, visible, light = runner.SETTINGS_BOOT_1
    contrast, = runner.SETTINGS_BOOT_3

    @staticmethod
    def serial(*words, served=1):
        return b"".join(f"WINDOW:SETTINGS:SHOWN:{word:020d}\n".encode() for word in words) + \
            f"WINDOW:SETTINGS:SERVED:{served:020d}\n".encode()

    def test_pointer_preferences_survive_theme_changes_and_cold_boot(self):
        # Schema 3 stores Large in byte 5 and keep-visible in byte 6.
        flags = 1 << 40 | 1 << 48
        final = run_settings.settings_value(2, False, 100, 1) | runner.SETTINGS_SHOWN | flags
        self.assertEqual(runner.SETTINGS_BOOT_3, (final,))
        self.assertEqual(runner.SETTINGS_BOOT_2, (run_settings.settings_value(1, False, 100)
                                                  | runner.SETTINGS_SHOWN | flags, final))
        for missing in (1 << 40, 1 << 48, flags):
            with self.subTest(missing=missing), self.assertRaisesRegex(ValueError, "unexpected settings record"):
                runner.settings_progress(self.serial(final ^ missing), runner.SETTINGS_BOOT_3)

    def test_shown_records_must_follow_the_expected_order(self):
        boot1, boot2 = runner.SETTINGS_BOOT_1, runner.SETTINGS_BOOT_3
        for words, expected, progress in (((), boot1, 0), ((0,), boot1, 0), ((self.default,), boot1, 1),
                                          ((0, self.default, 0, self.default, self.saved), boot1, 2),
                                          (boot1, boot1, 5),
                                          ((0, self.contrast, 0, self.contrast), boot2, 1)):
            with self.subTest(words=words):
                self.assertEqual(runner.settings_progress(self.serial(*words), expected), progress)
        for words, expected in (((self.saved,), boot1), ((self.default, self.saved, self.default), boot1),
                                ((self.default,), boot2), ((self.contrast | runner.SETTINGS_DEFAULTED,), boot2),
                                ((runner.SETTINGS_DEFAULT,), boot1), ((self.contrast, 1), boot2),
                                # Skipping Light, or a motion-only record after reboot, is not the UI change.
                                ((self.default, self.saved, self.large, self.visible, self.contrast), boot1),
                                ((self.default, self.saved, self.light, self.contrast), boot1),
                                ((self.saved,), boot2)):
            with self.subTest(words=words), self.assertRaisesRegex(ValueError, "unexpected settings record"):
                runner.settings_progress(self.serial(*words), expected)

    def test_the_settings_panel_palette_is_observed_not_assumed(self):
        dark = runner.product_settings_frame(settings_panel_frame(False), theme="dark")
        self.assertEqual((dark["settings_black_pixels"], dark["settings_white_pixels"]), (0, 0))
        high = runner.product_settings_frame(settings_panel_frame(True), theme="contrast")
        self.assertEqual((high["settings_dark_surface_pixels"], high["settings_white_pixels"]), (0, 1200))
        # A dark panel is not contrast, a contrast panel is not dark, and an inkless black
        # frame (blank or unpainted) is not contrast.
        partial = bytearray(settings_panel_frame(False))
        offset = len(partial) - 1280 * 720 * 3
        for y in range(400, 720):  # The lower half still shows the app below the panel.
            start = offset + (y * 1280 + 160) * 3
            partial[start:start + 960 * 3] = b"\x0d\x10\x20" * 960
        for frame, contrast in ((settings_panel_frame(False), True), (settings_panel_frame(True), False),
                                (settings_panel_frame(True, ink=False), True), (bytes(partial), False)):
            with self.subTest(contrast=contrast), self.assertRaisesRegex(ValueError, "Settings panel"):
                runner.product_settings_frame(frame, theme="contrast" if contrast else "dark")

    def test_settings_rejects_legacy_surfaces_wrong_theme_and_incomplete_repaint(self):
        for theme, pane, inset, previous, other in (
            ("light", b"\xff\xfd\xf9", b"\xff\xff\xff", b"\xfb\xfc\xfe", b"\x11\x14\x1d"),
            ("dark", b"\x11\x14\x1d", b"\x20\x24\x33", b"\x12\x16\x2a", b"\xff\xfd\xf9"),
        ):
            frame = settings_panel_frame(False, light=theme == "light")
            for bad in (frame.replace(pane, previous), frame.replace(inset, pane),
                        settings_panel_frame(False, light=theme != "light"),
                        settings_panel_frame(False, light=theme == "light", ink=False)):
                with self.subTest(theme=theme), self.assertRaisesRegex(ValueError, "Settings"):
                    runner.product_settings_frame(bad, theme=theme)
            # A single stale pixel can miss the sampled column. Conversely a
            # neutral colour on the column must fail even with ample coverage.
            for x, stale in ((640, previous), (640, other), (1110, b"\x55\x55\x55")):
                partial = bytearray(frame)
                start = len(frame) - 1280 * 720 * 3 + (360 * 1280 + x) * 3
                partial[start:start + 3] = stale
                with self.subTest(theme=theme, stale=stale), self.assertRaisesRegex(ValueError, "Settings"):
                    runner.product_settings_frame(bytes(partial), theme=theme)

    def test_dark_settings_rejects_light_control_away_from_the_pane_column(self):
        frame = bytearray(settings_panel_frame(False))
        centre = len(frame) - 1280 * 720 * 3 + (360 * 1280 + 640) * 3
        frame[centre:centre + 3] = b"\xff\xff\xff"
        with self.assertRaisesRegex(ValueError, "Settings panel"):
            runner.product_settings_frame(bytes(frame), theme="dark")

    def test_light_settings_rejects_dark_surfaces_away_from_the_pane_column(self):
        frame = bytearray(settings_panel_frame(False, light=True))
        centre = len(frame) - 1280 * 720 * 3 + (360 * 1280 + 640) * 3
        for stale in (b"\x0d\x10\x20", b"\x12\x16\x2a", b"\x08\x0a\x16", b"\x20\x24\x33"):
            frame[centre:centre + 3] = stale
            with self.subTest(stale=stale), self.assertRaisesRegex(ValueError, "Settings panel"):
                runner.product_settings_frame(bytes(frame), theme="light")

    def test_contrast_panel_rejects_stale_dark_surface_at_screen_centre(self):
        frame = bytearray(settings_panel_frame(True))
        offset = len(frame) - 1280 * 720 * 3
        centre = offset + (360 * 1280 + 640) * 3
        frame[centre:centre + 3] = b"\x12\x16\x2a"
        with self.assertRaisesRegex(ValueError, "Settings panel"):
            runner.product_settings_frame(bytes(frame), theme="contrast")

    def test_light_settings_need_the_pane_and_not_only_white_or_a_part(self):
        left, top, right, bottom = runner.SETTINGS_PANEL
        whole = settings_panel_frame(False, light=True)
        offset = len(whole) - 1280 * 720 * 3
        # Beside the one column that is checked in full: a panel without its pane colour,
        # one with a white block over its lower rows, and one whose lowest fifth was not painted.
        for start, colour in ((top, b"\xff\xff\xff"), (510, b"\xff\xff\xff"),
                              (bottom - (bottom - top) // 5, b"\x40\x5a\x32")):
            frame = bytearray(whole)
            for y in range(start, bottom):
                for x in range(left, right):
                    at = offset + (y * 1280 + x) * 3
                    if x != runner.SETTINGS_PANE_COLUMN and frame[at:at + 3] == b"\xff\xfd\xf9":
                        frame[at:at + 3] = colour
            with self.subTest(start=start, colour=colour), \
                    self.assertRaisesRegex(ValueError, "not painted in the light theme"):
                runner.product_settings_frame(bytes(frame), theme="light")

    def test_light_settings_must_show_motion_off_and_its_label(self):
        frame = settings_panel_frame(False, light=True)
        light = runner.product_settings_frame(frame, theme="light")
        self.assertTrue(light["motion_off_observed"])
        missing_state = bytearray(frame)
        missing_icon = bytearray(frame)
        offset = len(frame) - 1280 * 720 * 3
        for image, x, y, width, height in ((missing_state, 602, 260, 24, 11),
                                           (missing_icon, 458, 257, 18, 18)):
            for row in range(y, y + height):
                start = offset + (row * 1280 + x) * 3
                image[start:start + width * 3] = b"\xff" * (width * 3)
        old_ink = frame.replace(b"\x15\x1d\x31", b"\x11\x17\x26")
        for frame in (settings_panel_frame(False, light=True, motion=True), old_ink,
                      settings_panel_frame(False, light=True, ink=False),
                      bytes(missing_state), bytes(missing_icon),
                      settings_panel_frame(True), settings_panel_frame(False)):
            with self.assertRaisesRegex(ValueError, "Settings"):
                runner.product_settings_frame(frame, theme="light")

    def test_orbit_clock_excludes_app_and_date_ink_at_both_app_counts(self):
        frame = bytearray(contrast_scene())
        start = len(frame) - 1280 * 720 * 3

        def fill(x, y, width, height, rgb):
            for row in range(y, y + height):
                at = start + (row * 1280 + x) * 3
                frame[at:at + width * 3] = rgb * width

        fill(1105, 695, 70, 2, b"\xff\xff\xff")  # Date to the left of the clock.
        fill(1246, 692, 18, 4, b"\xff\xff\xff")  # Power icon to the right.
        baseline = bytes(frame)
        # English Settings target follows the open apps at either launch count.
        for app_count, settings_x in ((2, 367), (5, 699)):
            with self.subTest(apps=app_count):
                frame[:] = baseline
                fill(settings_x + 8, 695, 72, 2, b"\xff\xff\xff")
                fill(1184, 685, 52, 32, bytes(3))
                fill(1185, 695, 7, 7, b"\xff\xff\xff")
                with self.assertRaisesRegex(ValueError, "dock-clock"):
                    runner.product_contrast_frame(bytes(frame))
                fill(1192, 695, 1, 1, b"\xff\xff\xff")
                runner.product_contrast_frame(bytes(frame))

    def test_power_needs_bright_ink_inside_the_icon(self):
        frame = bytearray(contrast_scene())
        start = len(frame) - 1280 * 720 * 3

        def line(x, y, length, value):
            at = start + (y * 1280 + x) * 3
            frame[at:at + length * 3] = bytes([value]) * (length * 3)

        for y in range(685, 717):
            line(1239, y, 32, 0)
        line(1239, 685, 32, 255)  # Power target, outside the actual icon.
        line(1246, 692, 18, 192)
        line(1246, 693, 5, 192)
        line(1251, 693, 1, 191)
        with self.assertRaisesRegex(ValueError, "dock-power"):
            runner.product_contrast_frame(bytes(frame))
        line(1251, 693, 1, 192)
        result = runner.product_contrast_frame(bytes(frame))
        self.assertEqual(result["system_contrast_regions"]["dock-power"]["white"], 32)

    def test_search_requires_the_files_row_and_excludes_the_details_pane(self):
        for matched, x, y, color in ((False, 437, 249, b"\xff\xff\xff"), (True, 468, 282, bytes(3))):
            with self.subTest(matched=matched):
                frame = bytearray(contrast_scene(search=matched))
                start = len(frame) - 1280 * 720 * 3
                # Details and pointer pixels can change independently of the result.
                at = start + (360 * 1280 + 640) * 3
                frame[at:at + 360] = b"\xff" * 360
                runner.product_search_frame(bytes(frame), matched=matched, contrast=True)
                at = start + (y * 1280 + x) * 3
                frame[at:at + 3] = color
                with self.assertRaisesRegex(ValueError, "Product search"):
                    runner.product_search_frame(bytes(frame), matched=matched, contrast=True)

    def test_large_pointer_alone_cannot_supply_header_ink(self):
        frame = bytearray(contrast_scene())
        offset = len(frame) - 1280 * 720 * 3
        for y in range(44):
            row = offset + y * 1280 * 3
            frame[row:row + 1280 * 3] = b"\xff" * (8 * 3) + bytes(1272 * 3)
        with self.assertRaisesRegex(ValueError, "header"):
            runner.product_contrast_frame(bytes(frame))

    def test_the_system_contrast_frame_is_observed_per_region(self):
        result = runner.product_contrast_frame(contrast_scene())
        self.assertEqual(set(result["system_contrast_regions"]), set(runner.CONTRAST_REGIONS))
        runner.product_frame(contrast_scene(), editor=True, content=True, contrast=True)
        for matched in (False, True):
            runner.product_search_frame(contrast_scene(search=matched), matched=matched, contrast=True)
        # Each region left in the dark palette, an inkless (blank) black frame and the dark
        # product frame all fail; the contrast frame is not a dark frame either.
        for region in runner.CONTRAST_REGIONS:
            with self.subTest(region=region), self.assertRaisesRegex(ValueError, region):
                runner.product_contrast_frame(contrast_scene(dark=region))
        for frame in (contrast_scene(ink=False), settings_panel_frame(False)):
            with self.assertRaisesRegex(ValueError, "system contrast"):
                runner.product_contrast_frame(frame)
        # Orbit's full-width top edge lies just outside the desktop strip.
        docked = bytearray(contrast_scene())
        at = len(docked) - 1280 * (720 - 682) * 3
        docked[at:at + 1280 * 3] = b"\x80\x80\x80" * 1280
        runner.product_contrast_frame(bytes(docked))
        docked[at - 1280 * 3] = 128
        with self.assertRaisesRegex(ValueError, "desktop-left"):
            runner.product_contrast_frame(bytes(docked))
        with self.assertRaisesRegex(ValueError, "pane"):
            runner.product_frame(contrast_scene(), contrast=False)

    def test_only_complete_lines_count_and_crlf_is_accepted(self):
        raw = self.serial(self.default, served=3).replace(b"\n", b"\r\n")
        self.assertEqual(runner.settings_markers(raw), ([self.default], 3))
        partial = self.serial(self.default) + f"WINDOW:SETTINGS:SHOWN:{self.saved:020d}".encode()
        self.assertEqual(runner.settings_progress(partial, runner.SETTINGS_BOOT_1), 1)
        self.assertEqual(runner.settings_markers(b"x" + self.serial(self.saved)), ([], 1))

    @staticmethod
    def state(image, previous=None):
        return runner.soak_check(image, previous, [], runner.volume_disk.VOLUME_SECTORS_V4)

    def test_domain_two_must_hold_exactly_the_confirmed_record(self):
        text = runner.PRODUCT_TEXT
        first = self.state(settings_image((0, text), (16, SETTINGS_RECORD)))
        result = runner.verify_settings_disk(first, runner.SETTINGS_CONTRAST)
        self.assertEqual((result["value"], result["record_generation"], result["slots"]),
                         (runner.SETTINGS_CONTRAST, 1, ["good", "blank"]))
        second = self.state(settings_image((0, text), (16, SETTINGS_RECORD), (0, text + b"x")))
        self.assertEqual(runner.verify_settings_disk(second, runner.SETTINGS_CONTRAST, first), result)
        other = run_settings.encode_record(1, run_settings.settings_value(2, True, 100), None)
        for name, image, message in (
                ("v2 table", volume_image((1, {0: text})), "no v4 table"),
                ("v4 without a record", settings_image((0, text)), "settings record differs"),
                ("other value", settings_image((0, text), (16, other)), "settings record differs"),
                ("damaged record", settings_image((0, text), (16, run_settings.damaged(SETTINGS_RECORD))),
                 "settings record differs"),
                ("extra domain-2 object", settings_image((0, text), (16, SETTINGS_RECORD), (18, b"x")),
                 "other than the settings slots")):
            with self.subTest(name), self.assertRaisesRegex(ValueError, message):
                if name == "v2 table":
                    runner.verify_settings_disk(runner.soak_check(image, None, []), runner.SETTINGS_CONTRAST)
                else:
                    runner.verify_settings_disk(self.state(image), runner.SETTINGS_CONTRAST)
        rewritten = self.state(settings_image((0, text), (16, SETTINGS_RECORD), (16, SETTINGS_RECORD)))
        with self.assertRaisesRegex(ValueError, "changed without a settings change"):
            runner.verify_settings_disk(rewritten, runner.SETTINGS_CONTRAST, first)


class ProductSaveEvidenceTests(unittest.TestCase):
    ready = b"BOOT:EBS_OK\nKERNEL:ENTRY\nBOOTINFO:OK\nWINDOW:MANIFEST:PASS\n" \
            b"WINDOW:INIT:SNAPSHOT:BEGIN\nWINDOW:INITMASK:00000000000000000031\n" \
            b"WINDOW:INIT_STARTED:00000000000000000001\n" \
            b"WINDOW:STORAGE_STATE:00000000000000000002\nWINDOW:INIT:SNAPSHOT:END\n"
    ack = b"SAVE:ACK:COUNT:00000000000000000001\nSAVE:ACK:OBJECT:00000000000000000000\n" \
          b"SAVE:ACK:LENGTH:00000000000000000011\n"

    def test_crlf_readiness_still_requires_a_complete_latest_snapshot(self):
        for viewer, mask in ((False, 31), (True, 255)):
            with self.subTest(viewer=viewer):
                full = self.ready.replace(b"031\n", f"{mask:03d}\n".encode()).replace(b"\n", b"\r\n")
                self.assertTrue(runner.product_ready(full, viewer=viewer))
                self.assertFalse(runner.product_ready(full[:-1], viewer=viewer))
                stale = full + self.snapshot(7).replace(b"\n", b"\r\n")
                self.assertFalse(runner.product_ready(stale, viewer=viewer))

    def test_mixed_snapshot_delimiters_and_pending_final_cr(self):
        raw = self.ready.replace(b"BEGIN\n", b"BEGIN\r").replace(b"END\n", b"END\r\n")
        self.assertTrue(runner.product_ready(raw))
        self.assertFalse(runner.product_ready(raw[:-1]))
        ack = self.ack.replace(b"\n", b"\r")
        with self.assertRaises(ValueError):
            runner.product_acks(raw + ack, final=True)
        self.assertEqual(runner.product_acks(raw + ack + b"\n", final=True),
                         runner.product_acks(self.ack, final=True))

    def test_ack_only_does_not_establish_a_cr_only_console(self):
        with self.assertRaisesRegex(ValueError, "Truncated"):
            runner.product_acks(self.ack.replace(b"\n", b"\r"), final=True)

    def test_cr_only_transcripts_require_complete_snapshots_and_final_acks(self):
        for viewer, mask in ((False, 31), (True, 255)):
            with self.subTest(viewer=viewer):
                full = self.ready.replace(b"031\n", f"{mask:03d}\n".encode()).replace(b"\n", b"\r")
                ack = self.ack.replace(b"\n", b"\r")
                self.assertTrue(runner.product_ready(full, viewer=viewer))
                self.assertFalse(runner.product_ready(full[:-1], viewer=viewer))
                self.assertFalse(runner.product_ready(full + self.snapshot(7).replace(b"\n", b"\r"),
                                                      viewer=viewer))
                self.assertEqual(runner.product_acks(full + ack, final=True),
                                 runner.product_acks(self.ready + self.ack, final=True))
                with self.assertRaises(ValueError):
                    runner.product_acks(full + ack[:-1], final=True)
                with self.assertRaises(ValueError):
                    runner.product_acks(self.ready + self.ack[:-1] + b"\r", final=True)

    def test_viewer_readiness_requires_all_eight_roles(self):
        full = self.ready.replace(b"031\n", b"255\n")
        self.assertTrue(runner.product_ready(full, viewer=True))
        self.assertFalse(runner.product_ready(full))
        for mask in (7, 31, 39, 55, 63, 127, 191, 511):
            with self.subTest(mask=mask):
                partial = self.ready.replace(b"00000000000000000031", f"{mask:020d}".encode())
                self.assertFalse(runner.product_ready(partial, viewer=True))

    @staticmethod
    def snapshot(mask):
        return (b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
                + f"WINDOW:INITMASK:{mask:020d}\n".encode()
                + b"WINDOW:INIT_STARTED:00000000000000000001\n"
                + b"WINDOW:STORAGE_STATE:00000000000000000002\nWINDOW:INIT:SNAPSHOT:END\n")

    def test_product_ready_requires_latest_closed_snapshot_with_one_matching_mask(self):
        prefix = self.ready.split(b"WINDOW:INIT:SNAPSHOT:BEGIN")[0]
        snap = self.snapshot
        # A valid transition from incomplete roles to full: only the latest
        # newline-closed snapshot counts, so the intermediate state is not ready.
        self.assertFalse(runner.product_ready(prefix + snap(31), viewer=True))
        self.assertTrue(runner.product_ready(prefix + snap(31) + snap(255), viewer=True))
        for name, raw, viewer in (
            ("snapshot before manifest", snap(31) + prefix, False),
            ("missing begin", prefix + snap(31).split(b"\n", 1)[1], False),
            ("truncated end without newline", prefix + snap(255)[:-1], True),
            ("duplicate masks",
             prefix + b"WINDOW:INIT:SNAPSHOT:BEGIN\n"
             b"WINDOW:INITMASK:00000000000000000031\n"
             b"WINDOW:INITMASK:00000000000000000031\n"
             b"WINDOW:INIT_STARTED:00000000000000000001\n"
             b"WINDOW:STORAGE_STATE:00000000000000000002\nWINDOW:INIT:SNAPSHOT:END\n", False),
            ("stale full then lower mask in a later snapshot",
             prefix + snap(255) + snap(31), True),
            ("new unclosed snapshot",
             prefix + snap(31) + b"WINDOW:INIT:SNAPSHOT:BEGIN\n", False),
            ("mask outside snapshot",
             prefix + snap(7) + b"WINDOW:INITMASK:00000000000000000031\n", False),
        ):
            with self.subTest(case=name):
                self.assertFalse(runner.product_ready(raw, viewer=viewer))

    def test_product_ready_requires_one_terminal_storage_state_in_the_latest_snapshot(self):
        online = b"WINDOW:STORAGE_STATE:00000000000000000002\n"
        offline = online.replace(b"02\n", b"00\n")
        pending = online.replace(b"02\n", b"01\n")
        for viewer, mask in ((False, 31), (True, 255)):
            snap = self.snapshot(mask)
            for value in (b"", pending, online * 2, online + offline, online + pending,
                          b"WINDOW:STORAGE_STATE:2\n", online.replace(b"02\n", b"03\n"),
                          online.rstrip(), online.replace(b"02\n", b"0x\n"),
                          online + b"WINDOW:STORAGE_STATE:\n", online.replace(b"02\n", b"002\n")):
                with self.subTest(viewer=viewer, value=value):
                    latest = snap.replace(online, value)
                    self.assertFalse(runner.product_ready(self.ready + snap + latest + online, viewer=viewer))
            waiting = self.ready + snap.replace(online, pending)
            for terminal in (offline, online):
                with self.subTest(viewer=viewer, terminal=terminal):
                    self.assertTrue(runner.product_ready(waiting + snap.replace(online, terminal), viewer=viewer))

    def test_full_mask_does_not_authorise_input_before_start(self):
        started = b"WINDOW:INIT_STARTED:00000000000000000001\n"
        for viewer, mask in ((False, 31), (True, 255)):
            for value in (b"", started * 2, started.replace(b"01\n", b"00\n"),
                          started.replace(b"01\n", b"02\n"), started.replace(b"0001\n", b"1\n")):
                with self.subTest(viewer=viewer, value=value):
                    latest = self.snapshot(mask).replace(started, value)
                    # A marker in the previous snapshot or after END cannot fill the gap.
                    self.assertFalse(runner.product_ready(self.ready + latest + started, viewer=viewer))

    def test_ready_mask_cannot_hide_a_later_process_loss(self):
        full = self.ready.replace(b"031\n", b"255\n")
        for marker in ("EXIT_SLOT", "FAULT_SLOT", "INVALID_RETURN_SLOT"):
            for slot in (10, 11):
                lost = full + f"WINDOW:{marker}:{slot:020d}\n".encode()
                with self.subTest(marker=marker, slot=slot), self.assertRaises(ValueError):
                    runner.product_ready(lost, viewer=True)
                with self.subTest(final=marker, slot=slot), self.assertRaises(ValueError):
                    runner.product_acks(lost + self.ack, final=True)

    def test_complete_real_serial_contract_and_pending_ack(self):
        self.assertTrue(runner.product_ready(self.ready))
        self.assertEqual(runner.product_acks(self.ready + self.ack, final=True),
                         [{"count": 1, "object": 0, "length": 11}])
        for suffix in (b"SAVE:ACK:C", self.ack[:-1], self.ack.splitlines(keepends=True)[0]):
            with self.subTest(suffix=suffix):
                self.assertEqual(runner.product_acks(self.ready + suffix), [])
                with self.assertRaises(ValueError):
                    runner.product_acks(self.ready + suffix, final=True)

    def test_false_repeated_coalesced_out_of_order_or_late_failure_ack_rejected(self):
        for raw in (
            self.ack.replace(b"COUNT:00000000000000000001", b"COUNT:00000000000000000000"),
            self.ack.replace(b"COUNT:00000000000000000001", b"COUNT:00000000000000000002"),
            self.ack.replace(b"OBJECT:00000000000000000000", b"OBJECT:00000000000000000016"),
            self.ack.replace(b"LENGTH:00000000000000000011", b"LENGTH:00000000000000000000"),
            self.ack.replace(b"LENGTH:00000000000000000011", b"LENGTH:11garbage"),
            self.ack + self.ack, b"\n".join(reversed(self.ack.splitlines())) + b"\n",
            self.ack.replace(b"SAVE:ACK:OBJECT", b"RES:unexpected\nSAVE:ACK:OBJECT"),
            self.ack + b"PANIC:late\n", self.ack + b"WINDOW:FAIL\n",
        ):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                runner.product_acks(self.ready + raw, final=True)
        with self.assertRaises(ValueError):
            runner.product_ready(self.ready + self.ready)

    def test_exact_cold_reopen_append_chain_is_independently_decoded(self):
        text = runner.PRODUCT_TEXT
        initial = runner.soak_check(runner.volume_disk.empty_image_bytes(), None, [])
        first = runner.verify_product_disk(volume_image((1, {0: text})), initial,
                                           {"count": 1, "object": 0, "length": len(text)}, text)
        second = runner.verify_product_disk(volume_image((1, {0: text}), (2, {0: text + b"x"})), first,
                                            {"count": 1, "object": 0, "length": len(text) + 1}, text + b"x")
        self.assertEqual(second["generation"], 2)
        self.assertEqual(second["objects"][0]["versions"][0]["content_hex"], (text + b"x").hex())

    def test_ack_alone_changed_content_or_unrelated_metadata_cannot_pass(self):
        text = runner.PRODUCT_TEXT
        empty = runner.volume_disk.empty_image_bytes()
        initial = runner.soak_check(empty, None, [])
        ack = {"count": 1, "object": 0, "length": len(text)}
        first = runner.verify_product_disk(volume_image((1, {0: text})), initial, ack, text)
        cases = (
            (empty, initial, ack, text),
            (volume_image((1, {0: b"z" * len(text)})), initial, ack, text),
            (volume_image((1, {0: text, 1: b"unrelated"})), initial, ack, text),
            (volume_image((1, {0: text}), (2, {0: text + b"x"}, {1})), first,
             {"count": 1, "object": 0, "length": len(text) + 1}, text + b"x"),
            (volume_image((1, {0: text})), first, ack, text),
            (volume_image((1, {0: text})), initial, {**ack, "object": 1}, text),
            (volume_image((1, {0: text})), initial, {**ack, "length": len(text) - 1}, text),
            (volume_image((1, {0: text})), initial, {**ack, "count": True}, text),
        )
        for raw, previous, save, expected in cases:
            with self.subTest(save=save, generation=previous["generation"]), self.assertRaises(ValueError):
                runner.verify_product_disk(raw, previous, save, expected)
        # A digest-only oracle must not turn a different same-length payload into success.
        false_state = copy.deepcopy(first)
        false_state["objects"][0]["versions"][0]["content_hex"] = (b"z" * len(text)).hex()
        with patch.object(runner, "soak_check", return_value=false_state), self.assertRaisesRegex(ValueError, "exact new UI content"):
            runner.verify_product_disk(volume_image((1, {0: text})), initial, ack, text)

    def test_painted_shell_around_blank_app_is_not_ready_for_keys(self):
        width, height = 1280, 720
        pixels = bytearray(b"\xf2\xf1\xec" * width * height)
        for y in range(100):
            for x in range(width):
                at = (y * width + x) * 3
                pixels[at:at + 3] = bytes((x % 256, y, 80))
        header = b"P6\n1280 720\n255\n"
        preview.verify_frame(header + pixels, (width, height))
        with self.assertRaisesRegex(ValueError, "controls have not painted"):
            runner.product_frame(header + pixels)
        for y in range(138, 300):
            for x in range(52, 884):
                at = (y * width + x) * 3
                pixels[at:at + 3] = bytes((x % 256, y % 256, 90))
        with self.assertRaisesRegex(ValueError, "partially painted"):
            runner.product_frame(header + pixels)
        for x in (60, 884):
            at = (615 * width + x) * 3
            pixels[at:at + 3] = b"\x11\x14\x1d"
        result = runner.product_frame(header + pixels)
        self.assertGreaterEqual(result["material_control_varied_pixels"], 4000)
        for x in (48, 884):
            at = (615 * width + x) * 3
            pixels[at:at + 3] = b"\x0d\x10\x20"
        with self.assertRaisesRegex(ValueError, "controls/body"):
            runner.product_frame(header + pixels, editor=True)
        for x, y, color in ((780, 148, b"\xee\xf1\xf8"), (870, 148, b"\xee\xf1\xf8"),
                            (300, 350, b"\x12\x16\x2a")):
            at = (y * width + x) * 3
            pixels[at:at + 3] = color
        for y in range(344, 376):
            at = (y * width + 72) * 3
            pixels[at:at + 160 * 3] = b"\x12\x16\x2a" * 160
        # The position line can put ink on the old list probe.
        at = (615 * width + 60) * 3
        pixels[at:at + 3] = b"\xa9\xb2\xcb"
        runner.product_frame(header + pixels, editor=True)
        for x in (48, 884):
            stale = pixels.copy()
            at = (615 * width + x) * 3
            stale[at:at + 3] = b"\x11\x14\x1d"
            with self.assertRaisesRegex(ValueError, "partially painted"):
                runner.product_frame(header + stale, editor=True)
        with self.assertRaisesRegex(ValueError, "text has not painted"):
            runner.product_frame(header + pixels, editor=True, content=True)


if __name__ == "__main__":
    unittest.main()
