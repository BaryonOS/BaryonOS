#!/usr/bin/env python3
"""Host rejection tests for the native viewer/recovery oracle; no VM claims."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import run_image_viewer as runner
from run_window_session import SNAPSHOT_FIELDS


def number(name, value):
    return f"WINDOW:{name}:{value:020d}\n".encode()


def exited(pid=8, code=0, slot=7):
    return b"".join(number("EXIT_" + key, value)
                    for key, value in (("SLOT", slot), ("PID", pid), ("CODE", code)))


def state(generation=1, comp_pid=5, *, viewer_live=True):
    states = {role: dict.fromkeys(fields, 0) for role, fields in SNAPSHOT_FIELDS.items()}
    for role, pid in (("MATERIAL", 4), ("CALCULATOR", 8)):
        g = generation if viewer_live or role == "MATERIAL" else generation - 1
        states[role].update(PID=pid, READY=1, GEN=g, FRAMES=g, SERVICE_GENERATION=g,
                            SURFACE_EPOCH=100 + g, INPUT_EPOCH=200 + g)
    states["COMPOSITOR"].update(PID=comp_pid, GENERATION=generation,
                                MATERIAL=generation, CALCULATOR=generation if viewer_live else 0)
    return states


def transcript(states, generation, *, closed=False):
    result = number("RECOVERIES", generation - 1)
    for value in range(2, generation + 1):
        result += number("FAULT_SLOT", 4) + number("FAULT_VECTOR", 6)
        result += number("RESTART_GENERATION", value)
    if closed:
        result += exited()
    for role, fields in states.items():
        prefix = f"WINDOW:{role}:"
        result += (prefix + "SNAPSHOT:BEGIN\n").encode()
        result += b"".join((prefix + f"{key}:{value:020d}\n").encode()
                           for key, value in fields.items())
        result += (prefix + "SNAPSHOT:END\n").encode()
    return result


class ExitObservation(unittest.TestCase):
    def test_requires_complete_clean_original_process_exit(self):
        self.assertFalse(runner.clean_viewer_exit(b"", 8))
        self.assertFalse(runner.clean_viewer_exit(number("EXIT_SLOT", 7), 8))
        self.assertTrue(runner.clean_viewer_exit(exited(), 8))
        for raw in (exited(pid=9), exited(code=1), exited(slot=3), exited() + exited()):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                runner.clean_viewer_exit(raw, 8)


class RecoveryObservation(unittest.TestCase):
    def test_live_and_ended_app_recovery_have_different_frame_requirements(self):
        initial = state()
        live = state(2, 9)
        self.assertEqual(runner.recovered_state(transcript(live, 2), initial, 2, viewer_live=True), live)
        ended = state(3, 12, viewer_live=False)
        self.assertEqual(runner.recovered_state(transcript(ended, 3, closed=True), live, 3,
                                               viewer_live=False), ended)

    def test_ready_counter_cannot_replace_new_epoch_identity_or_paint(self):
        initial, live = state(), state(2, 9)
        for role, field, value in (("COMPOSITOR", "PID", 5), ("MATERIAL", "PID", 15),
                                    ("CALCULATOR", "PID", 17),
                                    ("MATERIAL", "SURFACE_EPOCH", 101),
                                    ("CALCULATOR", "INPUT_EPOCH", 201)):
            broken = copy.deepcopy(live)
            broken[role][field] = value
            with self.subTest(role=role, field=field), self.assertRaises(ValueError):
                runner.recovered_state(transcript(broken, 2), initial, 2, viewer_live=True)
        broken = copy.deepcopy(live)
        broken["COMPOSITOR"]["CALCULATOR"] = 1
        self.assertIsNone(runner.recovered_state(transcript(broken, 2), initial, 2, viewer_live=True))

    def test_ended_slot_requires_exit_and_cannot_reappear(self):
        previous, ended = state(2, 9), state(3, 12, viewer_live=False)
        self.assertIsNone(runner.recovered_state(transcript(ended, 3), previous, 3, viewer_live=False))
        for role, field, value in (("CALCULATOR", "SERVICE_GENERATION", 3),
                                    ("COMPOSITOR", "CALCULATOR", 2)):
            broken = copy.deepcopy(ended)
            broken[role][field] = value
            with self.subTest(role=role), self.assertRaises(ValueError):
                runner.recovered_state(transcript(broken, 3, closed=True), previous, 3,
                                       viewer_live=False)

    def test_unrelated_or_extra_fault_cannot_satisfy_recovery(self):
        raw = transcript(state(2, 9), 2)
        for broken in (raw.replace(number("FAULT_SLOT", 4), number("FAULT_SLOT", 3)),
                       raw.replace(number("FAULT_VECTOR", 6), number("FAULT_VECTOR", 13)),
                       raw + number("FAULT_SLOT", 4),
                       raw.replace(number("RESTART_GENERATION", 2), number("RESTART_GENERATION", 3))):
            with self.subTest(raw=broken), self.assertRaises(ValueError):
                runner.recovered_state(broken, state(), 2, viewer_live=True)


class FailedSetup(unittest.TestCase):
    def test_setup_error_replaces_previous_green_report(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT / "build") as directory:
            build = Path(directory)
            path = build / "image-viewer-report.json"
            path.write_text(json.dumps({"passed": True, "source_commit": "old"}))
            error = ValueError(f"bad manifest: {build / 'manifest.json'}")
            with patch.object(runner, "BUILD", build), patch.object(runner, "_run", side_effect=error):
                report = runner.run(timeout=30, bios_rom=build / "bios", vga_rom=build / "vga")
            self.assertFalse(report["passed"])
            self.assertEqual(json.loads(path.read_text()), report)
            self.assertNotIn("source_commit", report)
            self.assertNotIn(str(runner.ROOT), report["error"])
            self.assertIn("bad manifest", report["error"])
            self.assertIn("manifest.json", report["error"])


if __name__ == "__main__":
    unittest.main()
