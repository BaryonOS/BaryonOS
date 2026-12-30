"""Adversarial host checks for the native runner, never OS execution."""
from pathlib import Path
import re
import unittest
import subprocess
import sys
from unittest import mock
from unittest.mock import Mock
import run_window_session as window


def block(role="MATERIAL", **values):
    fields={key:0 for key in window.SNAPSHOT_FIELDS[role]}
    fields.update(READY=1, GEN=2, PID=4, SERVICE_GENERATION=1, SURFACE_EPOCH=9, INPUT_EPOCH=8)
    fields.update(values)
    prefix="WINDOW:"+role+":"
    body="".join(prefix+key+f":{value:020}\n" for key,value in fields.items())
    return (prefix+"SNAPSHOT:BEGIN\n"+body+prefix+"SNAPSHOT:END\n").encode()


def image(width,height,color):
    return f"P6\n{width} {height}\n255\n".encode()+bytes(color)*(width*height)


class WindowRunnerTests(unittest.TestCase):
    def test_a_foreign_disk_refuses_a_new_document_without_an_editor(self):
        before = window.snapshots(block(SCREEN=1), "MATERIAL")[0]
        after = dict(before, GEN=3, ERRORS=1)
        self.assertTrue(window.foreign_new_refused(before, after))
        self.assertFalse(window.foreign_new_refused(dict(before, ERRORS=1), after))
        for field, value in (("SAVE_ACKS", 1), ("ERRORS", 0), ("ERRORS", 2), ("PID", 5), ("GEN", 2),
                             ("SERVICE_GENERATION", 2), ("SCREEN", 2), ("DIRTY", 1), ("DRAFT_BYTES", 1)):
            with self.subTest(field=field, value=value):
                self.assertFalse(window.foreign_new_refused(before, dict(after, **{field: value})))

    def test_switcher_key_edge_observes_real_ordered_pointer_barrier_not_unsampled_key_counter(self):
        for scale in (1, 2):
            width = window.switcher_geometry(scale)[0]
            for lost_key in (False, True):
                state = {"INPUT": 10, "POINTER_X": width - 20, "POINTER_Y": 50 * scale}
                control = Mock()
                def command(name, arguments):
                    self.assertEqual(name, "input-send-event")
                    self.assertEqual(arguments["events"][0]["data"]["key"]["data"], "alt")
                    if not lost_key:
                        state["INPUT"] += 1
                control.command.side_effect = command
                moves = []
                def move(x, y):
                    moves.append((x, y))
                    state.update(INPUT=state["INPUT"] + 1, POINTER_X=x, POINTER_Y=y)
                if lost_key:
                    with self.assertRaisesRegex(ValueError, "ordered switcher input barrier"):
                        window.switcher_key_edge(control, move, lambda: dict(state), "alt", True, scale)
                else:
                    window.switcher_key_edge(control, move, lambda: dict(state), "alt", True, scale)
                self.assertEqual(moves, [(width-22, 50*scale), (width-21, 50*scale),
                                         (width-20, 50*scale)])
                control.command.assert_called_once()

    def test_switcher_key_edge_rejects_lost_key_despite_late_prior_input(self):
        state = {"INPUT": 10, "POINTER_X": 1260, "POINTER_Y": 50}
        control = Mock()

        def move(x, y):
            if x == 1258:
                state["INPUT"] += 1  # Delayed increment from the preceding event.
            state.update(INPUT=state["INPUT"] + 1, POINTER_X=x, POINTER_Y=y)

        with self.assertRaisesRegex(ValueError, "ordered switcher input marker"):
            window.switcher_key_edge(control, move, lambda: dict(state), "alt", True, 1)
        control.command.assert_not_called()

    def test_phase_latency_restarts_at_every_injected_input_not_only_key_chords(self):
        # Regression: pointer, button and shell input left a stale key() start.
        control = object.__new__(window.InputTimedQmp)
        clock = iter(range(1, 100))
        with mock.patch.object(window.QmpPipe, "command", return_value={}) as sent, \
             mock.patch.object(window.time, "monotonic", lambda: next(clock)):
            control.command("send-key", {"keys": [{"type": "qcode", "data": "a"}], "hold-time": 1})
            self.assertEqual(control.last_input, (1, "key"))
            for events, kind in (
                    ([{"type": "rel", "data": {"axis": "x", "value": 5}}], "pointer"),
                    ([{"type": "btn", "data": {"down": True, "button": "left"}}], "button"),
                    ([{"type": "key", "data": {"down": True, "key": {"type": "qcode", "data": "f7"}}}], "key"),
                    ([{"type": "rel", "data": {"axis": "x", "value": 1}},
                      {"type": "btn", "data": {"down": False, "button": "left"}}], "mixed")):
                stamp = control.last_input[0]
                control.command("input-send-event", {"events": events})
                self.assertEqual(control.last_input[1], kind)
                self.assertGreater(control.last_input[0], stamp)
            last = control.last_input
            control.command("screendump", {"filename": "x.ppm"})
            control.command("quit")
            self.assertEqual(control.last_input, last)
        self.assertEqual(sent.call_count, 7)

    def test_runner_uses_the_input_timed_qmp_for_phase_latency(self):
        source = Path(window.__file__).read_text(encoding="utf-8")
        self.assertIn("control = InputTimedQmp(process, deadline)", source)
        self.assertNotIn("action_started[0] = ", source)

    def test_restore_waits_for_shell_pixels_outside_the_app_and_dock(self):
        for scale in (1, 2):
            width, height, body, _ = window.profile_geometry(scale)
            raw = image(width, height, (1, 2, 3))
            app = image(*body[2:], (1, 2, 3))
            frames = {"workspace-window-restored": raw, "workspace-move-arranged": raw}
            self.assertTrue(window.restored_window_matches(raw, frames, scale))
            partial = bytearray(raw)
            # One stale pixel on the title bar. Files and Orbit have already painted.
            offset = len(raw) - width * height * 3 + ((body[1] - 8) * width + body[0]) * 3
            partial[offset] ^= 1
            partial = bytes(partial)
            self.assertTrue(window.oracle_matches(partial, app, "reopened-window-restored", scale))
            self.assertTrue(window.workspace_matches(partial, raw, "window-restored", scale))
            self.assertFalse(window.restored_window_matches(partial, frames, scale))

    def test_switcher_work_capture_requires_two_identical_full_images(self):
        matches = window.consecutive_image_matcher()
        self.assertFalse(matches(b"partial"))
        self.assertFalse(matches(b"complete"))
        self.assertTrue(matches(b"complete"))
        self.assertFalse(matches(b"changed"))

    def test_switcher_profiles_compare_all_overlay_pixels_without_masks(self):
        for scale in (1, 2):
            width, height, body, calc, bounds = window.switcher_geometry(scale)
            raw = image(width, height, (4, 5, 6))
            expected = image(*bounds[2:], (4, 5, 6))
            self.assertTrue(window.switcher_matches(raw, expected, scale))
            header = len(raw) - width * height * 3
            x, y, w, h = bounds
            for px, py in ((x, y), (x+w-1, y+h-1), (x+w//2, y+h//2),
                           (x+32*scale, y+64*scale)):
                changed = bytearray(raw)
                changed[header+(py*width+px)*3] ^= 1
                self.assertFalse(window.switcher_matches(bytes(changed), expected, scale))
            for rect in (body, calc, bounds):
                window.crop(raw, rect)
            self.assertFalse(window.switcher_matches(raw, image(1, 1, (4, 5, 6)), scale))
        for scale in (-1, 0, 3):
            with self.assertRaises(ValueError):
                window.switcher_geometry(scale)

    def test_switcher_part_gate_cannot_claim_old_session_or_diagnostic_acceptance(self):
        for flags in ({"smoke": True}, {"recovery_handshake": True}, {"clipboard": True}):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None, switcher=True, **flags)
        with self.assertRaises(ValueError):
            window.run(timeout=30, bios_rom=None, vga_rom=None, scale=2)
        result = subprocess.run([sys.executable, window.__file__, "--help"],
                                capture_output=True, text=True, timeout=10, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--switcher", result.stdout)
        self.assertIn("200%", result.stdout)

    def test_harness_deadline_is_bounded_per_scale(self):
        # Scale 1 keeps the preregistered 1800 s; only scale 2 may use up to 2700 s.
        with self.assertRaisesRegex(ValueError, r"30\.\.1800 seconds at scale 1"):
            window.run(timeout=1801, bios_rom=None, vga_rom=None, clipboard=True, workspace=True)
        with self.assertRaisesRegex(ValueError, r"30\.\.2700 seconds at scale 2"):
            window.run(timeout=2701, bios_rom=None, vga_rom=None, clipboard=True,
                       workspace=True, scale=2)
        with self.assertRaisesRegex(ValueError, r"30\.\.1800 seconds at scale 3"):
            window.run(timeout=2700, bios_rom=None, vga_rom=None, scale=3)
        # Scale-2 part gates keep 1800 s: the wider bound belongs to the full
        # clipboard/workspace gate only, not to every scale-2 run.
        for timeout in (1801, 2700):
            with (self.subTest(mode="switcher", timeout=timeout),
                  self.assertRaisesRegex(ValueError, r"30\.\.1800 seconds at scale 2")):
                window.run(timeout=timeout, bios_rom=None, vga_rom=None, switcher=True, scale=2)
        with self.assertRaisesRegex(ValueError, r"30\.\.1800 seconds at scale 2"):
            window.run(timeout=2700, bios_rom=None, vga_rom=None, workspace=True, scale=2)
        # 2700 s passes the deadline check for the scale-2 clipboard/workspace
        # combination and reaches the next guard.
        with self.assertRaisesRegex(ValueError, "require the full native gate"):
            window.run(timeout=2700, bios_rom=None, vga_rom=None, smoke=True,
                       clipboard=True, workspace=True, scale=2)

    def test_scale200_evidence_requires_the_complete_workspace_gate(self):
        self.assertTrue(window.full_scale200_gate(2, True, False, False))
        for arguments in (
            (1, True, False, False),
            (2, False, False, True),
            (2, False, False, False),
            (2, True, True, False),
            (2, True, False, True),
        ):
            self.assertFalse(window.full_scale200_gate(*arguments))

    def test_calculator_recall_is_not_a_combined_diagnostic_or_storage_gate(self):
        for flag in ("smoke", "recovery_handshake", "clipboard"):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None,
                           calculator_recall=True, **{flag: True})

    def test_calculator_recall_requires_exact_draft_result_counts_and_original_binding(self):
        baseline = dict(window.snapshots(block("CALCULATOR"), "CALCULATOR")[0])
        state = dict(baseline, EXPRESSION_BYTES=3, EXPRESSION_SUM=window.volume_disk.fnv(b"9/2"),
                     CARET=3, CURRENT=0, EVALUATIONS=2, FAILURES=0, ERRORS=0, HAS_ANSWER=1,
                     ANSWER_LOW=20_000_000_000, ANSWER_HIGH=0, ACTIVE=1)
        self.assertTrue(window.calculator_recall_matches(state, baseline, b"9/2", False, 2, 20_000_000_000))
        for field in state:
            if field not in ("GEN", "FRAMES"):
                damaged = dict(state)
                damaged[field] += 1
                self.assertFalse(window.calculator_recall_matches(damaged, baseline, b"9/2", False, 2, 20_000_000_000), field)

    def test_calculator_undo_is_never_a_combined_diagnostic_or_storage_gate(self):
        for flag in ("smoke", "recovery_handshake", "clipboard"):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None,
                           calculator_undo=True, **{flag: True})

    def test_calculator_undo_requires_exact_formula_stale_result_and_original_binding(self):
        baseline = dict(window.snapshots(block("CALCULATOR"), "CALCULATOR")[0])
        state = dict(baseline, EXPRESSION_BYTES=3, EXPRESSION_SUM=window.volume_disk.fnv(b"2+3"),
                     CARET=3, CURRENT=0, EVALUATIONS=1, FAILURES=0, ERRORS=0, HAS_ANSWER=1,
                     ANSWER_LOW=5_000_000_000, ANSWER_HIGH=0, ACTIVE=1)
        self.assertTrue(window.calculator_undo_matches(state, baseline, b"2+3", False, 1))
        for field in state:
            if field not in ("GEN", "FRAMES"):
                damaged = dict(state)
                damaged[field] += 1
                self.assertFalse(window.calculator_undo_matches(damaged, baseline, b"2+3", False, 1), field)

    def test_result_transfer_cannot_be_combined_with_other_gate_modes(self):
        for flag in ("smoke", "recovery_handshake", "clipboard"):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None,
                           calculator_result=True, **{flag: True})

    def test_result_transfer_requires_actual_answer_expression_and_original_binding(self):
        baseline = dict(window.snapshots(block("CALCULATOR"), "CALCULATOR")[0])
        state = dict(baseline, EXPRESSION_BYTES=3, EXPRESSION_SUM=window.volume_disk.fnv(b"7/2"),
                     CARET=3, CURRENT=1, EVALUATIONS=1, FAILURES=0, ERRORS=0, HAS_ANSWER=1,
                     ANSWER_LOW=3_500_000_000, ANSWER_HIGH=0, ACTIVE=1)
        self.assertTrue(window.calculator_result_matches(state, baseline, b"7/2", 1, 3_500_000_000))
        for field in state:
            if field not in ("GEN", "FRAMES"):
                damaged = dict(state)
                damaged[field] += 1
                self.assertFalse(window.calculator_result_matches(damaged, baseline, b"7/2", 1, 3_500_000_000), field)

    def test_calculator_interaction_gates_are_mutually_exclusive_and_separate_from_main_gates(self):
        modes = ("calculator_recall", "calculator_undo", "calculator_result")
        for mode in modes:
            for other in modes + ("session_route", "library"):
                if other != mode:
                    with self.assertRaisesRegex(ValueError, "separate"):
                        window.run(timeout=30, bios_rom=None, vga_rom=None, **{mode: True, other: True})

    def test_clipboard_oracle_checks_calculator_body_without_internal_masks(self):
        raw = image(1280, 720, (1, 2, 3))
        expected = image(320, 484, (1, 2, 3))
        self.assertTrue(window.oracle_matches(raw, expected, "clipboard-pasted"))
        for x, y in ((932, 140), (1251, 623), (950, 300)):
            changed = bytearray(raw)
            offset = len(raw) - 1280 * 720 * 3 + (y * 1280 + x) * 3
            changed[offset] ^= 1
            self.assertFalse(window.oracle_matches(bytes(changed), expected, "clipboard-pasted"))

    def test_clipboard_cannot_be_combined_with_diagnostic_only_success(self):
        for flags in ({"smoke": True}, {"recovery_handshake": True}):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None, clipboard=True, **flags)

    def test_library_cannot_reuse_an_unvalidated_or_different_mode(self):
        for flags in ({"smoke": True}, {"recovery_handshake": True},
                      {"clipboard": True}, {"session_route": True},
                      {"workspace": True}, {"scale": 2}):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None, library=True, **flags)
        with self.assertRaises(ValueError):
            window.run(timeout=30, bios_rom=None, vga_rom=None, library_parent="unvalidated")
        # The public session route is a separate 100% keyboard gate as well.
        for flags in ({"workspace": True}, {"scale": 2}):
            with self.assertRaises(ValueError):
                window.run(timeout=30, bios_rom=None, vga_rom=None, session_route=True, **flags)

    def test_hidpi_and_route_builds_require_their_own_loader(self):
        self.assertEqual(window.HIDPI_FEATURE, "native-window-session-hidpi-probe")
        self.assertEqual(window.ROUTE_FEATURE, "native-session-route")
        import build  # tools/ is already on sys.path for run_window_session
        self.assertLessEqual({window.FEATURE, window.HIDPI_FEATURE, window.ROUTE_FEATURE}, set(build.WINDOW_FEATURES))

    def test_assist_slot_matches_the_kernel_constant(self):
        source = (Path(__file__).resolve().parents[1] / "kernel/src/m2/m3/window_session.rs").read_text()
        pinned = re.findall(r"assert!\(ASSIST_SLOT == (\d+)\)", source)
        self.assertEqual(pinned, [str(window.ASSIST_SLOT)])

    def test_assist_shutdown_requires_ordered_cases_and_no_broker_pid(self):
        # U04 S3 (#1309): host check of the harness only; no guest acceptance.
        pid = lambda n: f"{n:020d}".encode()
        lines = [b"KERNEL:ENTRY", b"WINDOW:MANIFEST:PASS", b"WINDOW:ASSIST:MANIFEST:PASS",
                 b"WINDOW:INIT:SNAPSHOT:BEGIN", b"WINDOW:INIT_PID:" + pid(1),
                 b"WINDOW:INITMASK:" + pid(31), b"WINDOW:INIT_STARTED:" + pid(1),
                 b"WINDOW:STORAGE_STATE:" + pid(1), b"WINDOW:GENERATION:" + pid(1),
                 b"WINDOW:RECOVERIES:" + pid(0), b"WINDOW:REBIND_ACKS:" + pid(0),
                 b"WINDOW:INIT:SNAPSHOT:END", b"RES:1000:10:20:7:8:5:6", *window.ASSIST_CASES,
                 b"SYSTEM:LOCK:LOCKED", b"WINDOW:EXIT_PID:" + pid(1), b"WINDOW:ASSIST:RETIRE:PASS",
                 b"WINDOW:LIVE_PROCESSES:" + pid(0), b"WINDOW:LIVE_HANDLES:" + pid(0),
                 b"WINDOW:CLEANUP:PASS", b"WINDOW:CASE:PASS", b"M1:PASS", b"POWER:S5:WRITE"]
        window.check_assist_shutdown(b"\n".join([*lines, b""]), 0)
        self.assertIn(window.ASSIST_FEATURE, __import__("build").WINDOW_FEATURES)
        self.assertEqual(window.ASSIST_CASES[-2:], (b"WINDOW:ASSIST:BAD_HANDLE:PASS",
                                                     b"WINDOW:ASSIST:FOREIGN_CALLER:PASS"))
        retire = lines.index(b"WINDOW:ASSIST:RETIRE:PASS")
        cases = lines.index(window.ASSIST_CASES[0])
        for bad in (
                lines[:cases] + lines[cases + 1:],                       # a case is missing
                [l for l in lines if l != b"WINDOW:ASSIST:BAD_HANDLE:PASS"],      # forged handle
                [l for l in lines if l != b"WINDOW:ASSIST:FOREIGN_CALLER:PASS"],  # foreign caller
                lines[:cases] + [lines[cases + 1], lines[cases]] + lines[cases + 2:],  # out of order
                lines[:retire] + lines[retire + 1:],                     # no retirement
                lines[:retire] + [b"WINDOW:FAULT_PID:" + pid(9)] + lines[retire:],  # broker PID
                lines[:retire] + [b"RES:2000:10:20:8:3:5:1"] + lines[retire:],    # broker slot
                lines[:retire] + [b"RES:2000:10:20:4:9:5:1"] + lines[retire:]):   # broker PID
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                window.check_assist_shutdown(b"\n".join([*bad, b""]), 0)
        for options in (dict(smoke=False), dict(smoke=True, auth_shutdown=True),
                        dict(smoke=True, keylock_shutdown=True), dict(smoke=True, scale=2)):
            with self.subTest(options=options), self.assertRaises(ValueError):
                window.run(timeout=100, bios_rom=None, vga_rom=None, assist_shutdown=True, **options)

    def test_compositor_snapshot_requires_main_shell_counters(self):
        self.assertLessEqual({"SHELL", "SHELL_READY", "INPUT"}, window.SNAPSHOT_FIELDS["COMPOSITOR"])

    def test_session_route_pages_match_compositor_page_enum(self):
        # SHELL is `scene.shell.page() as u64`; #520 dropped a variant and the route kept stale codes.
        root = Path(__file__).resolve().parents[1]
        body = re.search(r"pub enum Page \{([^}]*)\}",
                         (root / "sdk/examples/window-session/src/shell.rs").read_text())[1]
        code = {name: index for index, name in enumerate(re.findall(r"(\w+),", body))}
        variant = {"lock": "Lock", "covered": "Lock", "attention": "Lock", "users": "Users", "personal": "Auth",
                   "guest": "Auth", "hardware": "Auth", "desktop": "Desktop", "calculator": "Desktop",
                   "search": "Search", "settings": "Settings", "session": "Session", "shutdown": "Session"}
        calls = re.findall(r'shell_page\("([a-z0-9-]+)", (\d+)\)', (root / "tools/run_window_session.py").read_text())
        self.assertGreaterEqual(len(calls), 18)
        for name, page in calls:
            self.assertEqual(int(page), code[variant[name.split("-")[0]]], name)

    def test_keyboard_only_inputs_refuses_any_pointer_event(self):
        def entry(execute, **arguments):
            return {"request": {"execute": execute, "arguments": arguments}, "response": {}}
        key = entry("send-key", keys=[{"type": "qcode", "data": "ret"}])
        press = entry("input-send-event", events=[{"type": "key", "data": {"down": True}}])
        other = entry("screendump", filename="frame.ppm")
        self.assertTrue(window.keyboard_only_inputs([other, key, press]))
        self.assertFalse(window.keyboard_only_inputs([other]))  # no input at all proves nothing
        for event in ({"type": "rel", "data": {"axis": "x", "value": 4}},
                      {"type": "abs", "data": {"axis": "y", "value": 4}},
                      {"type": "btn", "data": {"down": True, "button": "left"}}):
            self.assertFalse(window.keyboard_only_inputs(
                [key, entry("input-send-event", events=[{"type": "key"}, event])]), event["type"])
        self.assertFalse(window.keyboard_only_inputs([entry("send-key", keys=[{"type": "number", "data": 1}])]))
        self.assertFalse(window.keyboard_only_inputs([entry("input-send-event", events=[])]))

    def test_kernel_activity_samples_each_compositor_counter_once(self):
        source = (Path(__file__).resolve().parents[1] / "kernel/src/m2/m3/window_session.rs").read_text()
        activity = re.search(r"let activity = \[(.*?)\];", source, re.DOTALL)
        self.assertIsNotNone(activity)
        offsets = [int(value) for value in re.findall(r"word\(s, COMP, (\d+)\)", activity.group(1))]
        # 464/480: frames completed on RETAIN must also produce a sample (#545).
        # 536: the #589 leaf-retirement mask is a serial marker of its own.
        # 544: the drawn cursor role changes without any other counter.
        expected = {424, 432, 440, 448, 456, 464, 480, 496, 504, 512, 520, 528, 536, 544}
        self.assertEqual(set(offsets), expected)
        self.assertEqual(len(offsets), len(expected))

    def test_material_batch_ticks_reach_the_runner(self):
        source = (Path(__file__).resolve().parents[1] / "kernel/src/m2/m3/window_session.rs").read_text()
        self.assertEqual(source.count('(680, b"BATCH_TICKS")'), 1)
        self.assertIn("BATCH_TICKS", window.SNAPSHOT_FIELDS["MATERIAL"])
        self.assertEqual(window.numbers(block(BATCH_TICKS=37), "WINDOW:MATERIAL:BATCH_TICKS"), [37])

    def test_exact_snapshot_rejects_missing_duplicate_or_oversized_fields(self):
        raw=block()
        self.assertEqual(window.snapshots(raw,"MATERIAL")[0]["PID"],4)
        for bad in (raw.replace(b"WINDOW:MATERIAL:PID:00000000000000000004\n",b""),
                    raw.replace(b"SNAPSHOT:END",b"PID:00000000000000000004\nWINDOW:MATERIAL:SNAPSHOT:END"),
                    raw.replace(b"00000000000000000004",b"99999999999999999999")):
            with self.assertRaises(ValueError):window.snapshots(bad,"MATERIAL")

    def test_unready_or_injected_snapshot_cannot_pass(self):
        with self.assertRaises(ValueError):window.snapshots(block(READY=0),"MATERIAL")
        with self.assertRaises(ValueError):window.snapshots(block()+b"\xff","MATERIAL")
        with self.assertRaises(ValueError):window.snapshots(block(),"UNKNOWN")

    def test_partial_record_does_not_certify_a_frame(self):
        raw=block()
        self.assertEqual(window.snapshots(raw[:-1],"MATERIAL"),[])
        self.assertEqual(window.snapshots(raw[:raw.index(b"SNAPSHOT:END")],"MATERIAL"),[])

    def test_whole_body_oracle_compares_every_pixel_without_masks(self):
        raw=image(1280,720,(1,2,3))
        expected=image(880,510,(1,2,3))
        self.assertTrue(window.material_matches(raw,expected))
        for x,y in ((28,114),(907,623),(100,200)):
            damaged=bytearray(raw)
            header=len(raw)-1280*720*3
            damaged[header+(y*1280+x)*3]^=1
            self.assertFalse(window.material_matches(bytes(damaged),expected))

    def test_crop_rejects_crossing_framebuffer_or_invalid_geometry(self):
        raw=image(32,8,(0,0,0))
        for rectangle in ((-1,0,1,1),(31,0,2,1),(0,7,1,2),(0,0,0,1)):
            with self.assertRaises(ValueError):window.crop(raw,rectangle)

    def test_surface_boundary_check_includes_system_and_other_app(self):
        raw=image(1280,720,(1,2,3))
        header=len(raw)-1280*720*3
        for x,y,expected in ((28,114,False),(907,623,False),(27,114,True),(908,623,True),(950,300,True),(50,30,True)):
            changed=bytearray(raw);changed[header+(y*1280+x)*3]^=1
            self.assertEqual(window.changed_outside(raw,bytes(changed),window.BODY),expected)

    def test_resize_requires_a_new_frame_from_the_same_app(self):
        before = dict(PID=8, GEN=12, FRAMES=6)
        for change in ({}, dict(GEN=13), dict(FRAMES=7), dict(PID=9, GEN=13, FRAMES=7)):
            self.assertFalse(window.new_app_frame(before, before | change))
        self.assertTrue(window.new_app_frame(before, dict(PID=8, GEN=13, FRAMES=7)))

    def test_capture_sync_waits_for_every_app_frame_and_reads_only_the_latest(self):
        def comp(material, calculator, *, retired=0, ready=1, generation=1):
            prefix="WINDOW:COMPOSITOR:"
            fields={name:0 for name in window.SNAPSHOT_FIELDS["COMPOSITOR"]}
            fields.update(GENERATION=generation,PID=5,MATERIAL=material,CALCULATOR=calculator,
                          RETIRED=retired,SHELL_READY=ready)
            return (prefix+"SNAPSHOT:BEGIN\n"+"".join(prefix+n+f":{v:020}\n" for n,v in fields.items())+prefix+"SNAPSHOT:END\n").encode()
        apps=block("MATERIAL",GEN=7)+block("CALCULATOR",GEN=3)
        self.assertTrue(window.capture_synced(apps+comp(7,3)))
        for material,calculator in ((6,3),(7,2),(0,3),(8,3)):
            self.assertFalse(window.capture_synced(apps+comp(material,calculator)))
        # Only the latest snapshot of each role counts, in either order.
        self.assertFalse(window.capture_synced(comp(7,3)+apps+block("MATERIAL",GEN=8)))
        self.assertTrue(window.capture_synced(apps+comp(6,3)+comp(7,3)))
        for missing in (apps, comp(7,3)+block("MATERIAL",GEN=7), comp(7,3)+block("CALCULATOR",GEN=3)):
            self.assertFalse(window.capture_synced(missing))

        fallback = comp(0, 3, retired=1)
        self.assertFalse(window.capture_synced(apps + fallback))
        self.assertTrue(window.capture_synced(apps + fallback, material_retired=True))
        for invalid in (
            comp(0, 3), comp(0, 3, retired=2), comp(0, 3, retired=3),
            comp(7, 3, retired=1), comp(0, 3, retired=1, ready=0),
            comp(0, 3, retired=1, generation=2), comp(0, 2, retired=1),
            fallback + block("CALCULATOR", GEN=4),
            fallback + block("MATERIAL", SERVICE_GENERATION=2),
        ):
            self.assertFalse(window.capture_synced(apps + invalid, material_retired=True))
        for role in ("MATERIAL", "CALCULATOR"):
            self.assertFalse(window.capture_synced(block(role, GEN=3) + fallback, material_retired=True))

    def test_repeated_numeric_records_keep_order_and_require_canonical_width(self):
        raw=b"WINDOW:RESTARTS:00000000000000000001\nother\nWINDOW:RESTARTS:00000000000000000002\n"
        self.assertEqual(window.numbers(raw,"WINDOW:RESTARTS"),[1,2])
        self.assertEqual(window.numbers(b"WINDOW:RESTARTS:1\n","WINDOW:RESTARTS"),[])

    def test_adjacent_counter_lines_preserve_latest_complete_progress(self):
        serial = b"".join(f"WINDOW:{role}:{field}:{value:020d}\n".encode()
                          for role in ("MATERIAL", "CALCULATOR")
                          for field in ("KEYS", "INPUT_ACKS") for value in (1, 2))
        serial += b"WINDOW:CALCULATOR:INPUT_ACKS:00000000000000000003"
        self.assertEqual(window.numbers(serial, "WINDOW:MATERIAL:KEYS"), [1, 2])
        self.assertEqual(window.app_input_progress(serial), {
            "MATERIAL": {"KEYS": 2, "INPUT_ACKS": 2},
            "CALCULATOR": {"KEYS": 2, "INPUT_ACKS": 2},
        })

    def test_numeric_records_require_exact_names_and_complete_line_boundaries(self):
        name = "WINDOW:A.B"
        record = b"WINDOW:A.B:00000000000000000017\n"
        self.assertEqual(window.numbers(record, name), [17])
        self.assertEqual(window.numbers(b"prefix" + record, name), [])
        self.assertEqual(window.numbers(record.replace(b".", b"X"), name), [])
        self.assertEqual(window.numbers(b"other\n" + record[:-1], name), [])
        self.assertEqual(window.numbers(b"other\n" + record, name), [17])

    def test_compositor_requires_complete_current_frame_and_input_observations(self):
        prefix="WINDOW:COMPOSITOR:"
        fields={name:0 for name in window.SNAPSHOT_FIELDS["COMPOSITOR"]}
        fields.update(GENERATION=2,PID=9,MATERIAL=12,CALCULATOR=8,POINTER_X=1260,POINTER_Y=50)
        raw=(prefix+"SNAPSHOT:BEGIN\n"+"".join(prefix+name+f":{value:020}\n" for name,value in fields.items())+prefix+"SNAPSHOT:END\n").encode()
        self.assertEqual(window.snapshots(raw,"COMPOSITOR")[-1]["MATERIAL"],12)
        self.assertEqual(window.snapshots(raw[:-1],"COMPOSITOR"),[])
        for bad in (raw.replace(b"WINDOW:COMPOSITOR:PID:00000000000000000009\n",b""),
                    raw.replace(b"WINDOW:COMPOSITOR:FATAL:00000000000000000000",b"WINDOW:COMPOSITOR:FATAL:00000000000000000001")):
            with self.assertRaises(ValueError):window.snapshots(bad,"COMPOSITOR")


if __name__=="__main__":unittest.main()
