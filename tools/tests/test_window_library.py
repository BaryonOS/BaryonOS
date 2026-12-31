"""Evidence-boundary negatives; these controlled files are not native proof."""
import copy
import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import window_library as library
from common import ROOT, sha256


def decoded():
    versions = [{"revision": revision, "name": name,
                 "content_hex": content.hex()} for revision, name, content in
                ((5, library.RENAMED, library.ORIGINAL), (4, library.TITLE, library.ORIGINAL),
                 (3, library.TITLE, library.EDITED))]
    copied = [{"revision": 2, "name": library.COPY, "content_hex": library.ORIGINAL.hex()}]
    return {"generation": 8, "clocks": [8, 0], "objects": [{"object": 0, "present": True, "collection": 1,
                         "tags": 0, "kind": 0, "revision": 5, "versions": versions},
                        {"object": 1, "present": True, "collection": 1, "tags": 0, "kind": 0,
                         "revision": 2, "versions": copied},
                        {"object": 2, "present": False, "revision": 0}],
            "collections": [{"domain": 0, "index": 1, "name": library.COLLECTION,
                             "present": True, "revision": 1}]}


class LibraryEvidenceTests(unittest.TestCase):
    def test_each_live_checkpoint_requires_an_exact_oracle_and_fresh_isolation_state(self):
        for cold, expected in ((False, library.WRITE_PHASES), (True, library.COLD_PHASES)):
            phases, keys = [], []

            def wait(name, predicate, oracle):
                self.assertEqual(name, oracle)
                phases.append(name)
                state = {"MATERIAL": [{"ERRORS": 0, "PROBES": 3,
                                       "DRAFT_BYTES": 0, "DRAFT_SUM": 0,
                                       "DIRTY": 0, "SAVE_ACKS": 0}], "CALCULATOR": [{}]}
                self.assertFalse(predicate(b"", {"MATERIAL": [], "CALCULATOR": []}))
                for field, value in (("ERRORS", 1), ("PROBES", 0)):
                    bad = copy.deepcopy(state)
                    bad["MATERIAL"][-1][field] = value
                    with self.assertRaises(ValueError):
                        predicate(b"", bad)

            library.walkthrough(key=lambda *chord: keys.append(chord), wait=wait, cold=cold)
            self.assertEqual(tuple(phases), expected)
            self.assertNotIn(("f10",), keys)  # Runner owns observed clean shutdown.
            self.assertNotIn(("ctrl", "s"), keys) if cold else self.assertEqual(keys.count(("ctrl", "s")), 3)

    def test_restore_requires_new_revision_actual_bytes_name_and_collection(self):
        valid = decoded()
        with patch.object(library.volume_disk, "analyse", return_value=valid):
            self.assertEqual(library.disk_oracle(b"controlled parser input"), valid)
        variants = []
        for path, value in (("collection", 0), ("tags", 1), ("kind", 1)):
            bad = copy.deepcopy(valid)
            bad["objects"][0][path] = value
            variants.append(bad)
        for index, field, value in ((0, "content_hex", library.EDITED.hex()),
                                     (1, "content_hex", library.EDITED.hex()),
                                     (0, "revision", 3), (0, "name", "Ander materiaal"),
                                     # The renamed save must be current; history keeps the old name.
                                     (0, "name", library.TITLE), (1, "name", library.RENAMED),
                                     (2, "content_hex", library.ORIGINAL.hex())):
            bad = copy.deepcopy(valid)
            bad["objects"][0]["versions"][index][field] = value
            variants.append(bad)
        for change in ("other-domain", "extra-document", "wrong-collection"):
            bad = copy.deepcopy(valid)
            if change == "other-domain":
                bad["objects"][2]["revision"] = 1
            elif change == "extra-document":
                bad["objects"][2]["present"] = True
            else:
                bad["collections"][0]["domain"] = 1
            variants.append(bad)
        bad = copy.deepcopy(valid)
        bad["objects"][0]["revision"] = 6
        variants.append(bad)
        bad = copy.deepcopy(valid)  # the pre-rename disk: no renamed save reached the volume
        bad["objects"][0]["versions"] = bad["objects"][0]["versions"][1:]
        variants.append(bad)
        bad = copy.deepcopy(valid)
        bad["generation"], bad["clocks"] = 5, [5, 0]
        variants.append(bad)
        for field, value in (("present", False), ("collection", 0), ("revision", 1), ("versions", [])):
            bad = copy.deepcopy(valid)
            bad["objects"][1][field] = value
            variants.append(bad)
        bad = copy.deepcopy(valid)
        bad["collections"][0]["revision"] = 9
        variants.append(bad)
        bad = copy.deepcopy(valid)
        bad["collections"].append({"domain": 1, "index": 1, "present": False, "revision": 2})
        variants.append(bad)
        for bad in variants:
            with self.subTest(bad=bad), patch.object(library.volume_disk, "analyse", return_value=bad):
                with self.assertRaises(ValueError):
                    library.disk_oracle(b"controlled parser input")

    def test_cold_parent_rejects_stale_source_unfinished_flags_and_changed_files(self):
        parent = ROOT / "build" / "library-evidence-host"
        parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=parent) as name, patch.object(library, "BUILD", Path(name)):
            directory = Path(name) / "run" / ("window-" + "1" * 32)
            directory.mkdir(parents=True)
            volume = directory / "volume.img"
            volume.write_bytes(bytes(library.volume_disk.IMAGE_SECTORS * library.volume_disk.SECTOR))
            serial = directory / "serial.txt"
            serial.write_bytes(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n")
            manifest = {"kernel": {"sha256": "a" * 64}}
            report = dict(passed=True, library_gate=True, library_requested=True,
                          library_cold=False, native_gate=False, raw_qemu_exit=33, smoke_only=False,
                          qemu_sha256="f" * 64, qemu_implementation={"sha256": "a" * 64},
                          command=["controlled-qemu", "-accel", "tcg,thread=single"],
                          kernel_feature="native-window-session-probe", source_fingerprint_version=3,
                          source_sha256="b" * 64, manifest=manifest, run_directory=directory.relative_to(ROOT).as_posix(),
                          volume_sha256=sha256(volume), serial_sha256=sha256(serial),
                          disk_oracle=decoded())
            report_path = directory / "result.json"
            report["phases"] = {}
            for phase in library.WRITE_PHASES:
                frame = directory / (phase + ".ppm")
                frame.write_bytes(b"controlled frame")
                report["phases"][phase] = {"oracle": phase, "frame_sha256": sha256(frame)}

            def check(value):
                report_path.write_text(json.dumps(value))
                return library.cold_parent(directory, source="b" * 64, manifest=manifest)

            with patch.object(library, "disk_oracle", return_value=decoded()):
                self.assertEqual(check(report)["image"], volume.read_bytes())
                for key, value in (("passed", False), ("library_gate", False),
                                   ("library_cold", True), ("raw_qemu_exit", 0),
                                   ("source_sha256", "c" * 64), ("passed", 1),
                                   ("harness_terminated_process", True),
                                   ("error", "TimeoutError"), ("volume_sha256", "d" * 64),
                                   ("serial_sha256", "e" * 64), ("disk_oracle", {})):
                    with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                        check({**report, key: value})
                with self.assertRaises(ValueError):
                    check({**report, "phases": {}})
                with self.assertRaises(ValueError):
                    check({**report, "phases": dict(reversed(list(report["phases"].items())))})
                frame.write_bytes(b"changed frame")
                with self.assertRaises(ValueError):
                    check(report)
                frame.write_bytes(b"controlled frame")
                serial.write_bytes(b"WINDOW:FAIL:bad\nWINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n")
                with self.assertRaises(ValueError):
                    check({**report, "serial_sha256": sha256(serial)})

    def test_readonly_walkthrough_waits_for_each_refusal_and_never_saves_or_quits(self):
        phases, keys, predicates = [], [], {}

        def wait(name, predicate, oracle):
            self.assertEqual(name, oracle)
            phases.append(name)
            predicates[name] = predicate

        library.walkthrough(key=lambda *chord: keys.append(chord), wait=wait, cold=False, readonly=True)
        self.assertEqual(tuple(phases), library.READONLY_PHASES)
        self.assertEqual(keys.count(("ctrl", "s")), 2)  # content save and rename-then-save, both refused
        self.assertEqual(keys.count(("f2",)), 2)  # rename to a new name, then back
        self.assertNotIn(("f10",), keys)  # Runner owns observed clean shutdown.

        def state(errors, dirty, saves=0, probes=3, contents=b""):
            return {"MATERIAL": [{"ERRORS": errors, "PROBES": probes, "DRAFT_BYTES": len(contents),
                                  "DRAFT_SUM": library.volume_disk.fnv(contents),
                                  "DIRTY": dirty, "SAVE_ACKS": saves}], "CALCULATOR": [{}]}

        # A refusal that has not been counted yet is not a checkpoint; a refusal more than expected fails.
        denied = predicates["readonly-organize-denied"]
        self.assertFalse(denied(b"", state(0, 0)))
        with self.assertRaises(ValueError):
            denied(b"", state(2, 0))
        with self.assertRaises(ValueError):
            denied(b"", state(1, 0, probes=0))
        saved = predicates["readonly-save-denied"]
        with self.assertRaises(ValueError):
            saved(b"", state(3, 1))
        self.assertFalse(saved(b"", state(1, 1)))
        # The rename itself is draft-only: no new refusal yet, but the draft is dirty.
        original = library.ORIGINAL
        renamed = predicates["readonly-renamed"]
        self.assertTrue(renamed(b"", state(2, 1, contents=original)))
        self.assertFalse(renamed(b"", state(2, 0, contents=original)))
        with self.assertRaises(ValueError):
            renamed(b"", state(3, 1, contents=original))
        # The save after the rename must add exactly one refusal and keep the draft dirty.
        rename_saved = predicates["readonly-rename-save-denied"]
        self.assertTrue(rename_saved(b"", state(library.DENIED_ERRORS, 1, contents=original)))
        self.assertFalse(rename_saved(b"", state(2, 1, contents=original)))
        self.assertFalse(rename_saved(b"", state(library.DENIED_ERRORS, 0, contents=original)))
        with self.assertRaises(ValueError):
            rename_saved(b"", state(library.DENIED_ERRORS + 1, 1, contents=original))
        restored = predicates["readonly-rename-restored"]
        self.assertTrue(restored(b"", state(library.DENIED_ERRORS, 0, contents=original)))
        self.assertFalse(restored(b"", state(library.DENIED_ERRORS, 1, contents=original)))

    def test_readonly_oracle_needs_exact_refusals_untouched_counters_and_disk(self):
        serial = b"".join(b"WINDOW:%s:%020d\n" % (name.encode(), value) for name, value in (
            ("VOLUME:READ_ONLY", 1), ("VOLUME:REJECTED", library.DENIED_ERRORS), ("VOLUME:COMMITS", 0),
            ("VOLUME:UNKNOWN", 0), ("VOLUME:UNCERTAIN", 0), ("BLOCK:WRITES", 0), ("BLOCK:FLUSHES", 0),
            ("MATERIAL:ERRORS", 2)))
        image = b"controlled disk image"
        parent = {"image": image, "volume_sha256": library.sha256_bytes(image)}
        with patch.object(library, "disk_oracle", return_value=decoded()):
            result = library.readonly_oracle(serial, parent, image)
            self.assertEqual(result["counters"]["WINDOW:VOLUME:REJECTED"], library.DENIED_ERRORS)
            self.assertNotIn("WINDOW:MATERIAL:ERRORS", result["counters"])
            for name, value in (("VOLUME:READ_ONLY", 0), ("VOLUME:COMMITS", 1), ("VOLUME:UNKNOWN", 1),
                                ("VOLUME:UNCERTAIN", 1), ("BLOCK:WRITES", 1), ("BLOCK:FLUSHES", 1),
                                ("VOLUME:REJECTED", 0), ("VOLUME:REJECTED", library.DENIED_ERRORS + 1)):
                bad = b"".join(line + b"\n" for line in serial.splitlines()
                               if not line.startswith(b"WINDOW:" + name.encode() + b":"))
                bad += b"WINDOW:%s:%020d\n" % (name.encode(), value)
                with self.subTest(name=name, value=value), self.assertRaises(ValueError):
                    library.readonly_oracle(bad, parent, image)
            with self.assertRaises(ValueError):  # a missing counter is not zero
                library.readonly_oracle(serial.replace(b"WINDOW:BLOCK:WRITES", b"WINDOW:BLOCK:WRITEZ"), parent, image)
            with self.assertRaisesRegex(ValueError, "exceeds u64"):  # 20 digits above 2^64-1
                library.readonly_counters(b"WINDOW:VOLUME:REJECTED:%020d\n" % (1 << 64))
            with self.assertRaises(ValueError):  # one changed byte in the stopped image
                library.readonly_oracle(serial, parent, image[:-1] + b"X")

    def test_readonly_mode_walkthrough_refuses_locally_and_keeps_the_draft_clean(self):
        phases, keys, predicates = [], [], {}

        oracles = []

        def wait(name, predicate, oracle):
            phases.append(name)
            oracles.append(oracle)
            predicates[name] = predicate

        library.walkthrough(key=lambda *chord: keys.append(chord), wait=wait, cold=False, readonly_mode=True)
        self.assertEqual(tuple(phases), library.READONLY_MODE_PHASES)
        self.assertEqual(oracles, list(library.READONLY_MODE_PHASES))  # every phase has a host frame
        self.assertEqual(keys[-2:], [("f2",), ("ctrl", "g")])
        self.assertNotIn(("f10",), keys)

        def state(errors, dirty, contents=library.ORIGINAL):
            return {"MATERIAL": [{"ERRORS": errors, "PROBES": 3, "DRAFT_BYTES": len(contents),
                                  "DRAFT_SUM": library.volume_disk.fnv(contents),
                                  "DIRTY": dirty, "SAVE_ACKS": 0}], "CALCULATOR": [{}]}

        typed = predicates["readonly-mode-typing-refused"]
        self.assertTrue(typed(b"", state(1, 0)))
        self.assertFalse(typed(b"", state(1, 1)))  # an accepted keystroke dirties the draft
        self.assertFalse(typed(b"", state(1, 0, contents=b"x")))
        with self.assertRaises(ValueError):
            typed(b"", state(2, 0))
        saved = predicates["readonly-mode-save-refused"]
        self.assertTrue(saved(b"", state(2, 0)))
        self.assertFalse(saved(b"", state(1, 0)))
        # Since #915 each refusal presents a frame: rename at ERRORS 3, organize at 4.
        renamed = predicates["readonly-mode-rename-refused"]
        self.assertTrue(renamed(b"", state(3, 0)))
        self.assertFalse(renamed(b"", state(2, 0)))  # the stale save-refused frame proves nothing
        self.assertFalse(renamed(b"", state(3, 1)))
        with self.assertRaises(ValueError):
            renamed(b"", state(4, 0))
        organized = predicates["readonly-mode-organize-refused"]
        self.assertTrue(organized(b"", state(4, 0)))
        self.assertFalse(organized(b"", state(3, 0)))
        with self.assertRaises(ValueError):
            organized(b"", state(5, 0))

    def test_readonly_mode_oracle_needs_client_mode_no_service_refusal_and_reads(self):
        serial = b"".join(b"WINDOW:%s:%020d\n" % (name.encode(), value) for name, value in (
            ("CLIENT_MODE:MATERIAL_READ_ONLY", 1), ("CLIENT_MODE:SERVICE_READ_ONLY", 1),
            ("VOLUME:READ_ONLY", 1), ("VOLUME:REJECTED", 0), ("VOLUME:COMMITS", 0),
            ("VOLUME:UNKNOWN", 0), ("VOLUME:UNCERTAIN", 0), ("BLOCK:WRITES", 0), ("BLOCK:FLUSHES", 0),
            ("BLOCK:READS", 684)))
        serial = (b"WINDOW:CLIENT_MODE:BOOTSTRAP:PASS\n" + serial
                  + b"WINDOW:CLIENT_MODE:READ_ONLY:PASS\nWINDOW:CLEANUP:PASS\n")
        image = b"controlled disk image"
        parent = {"image": image, "volume_sha256": library.sha256_bytes(image)}
        with patch.object(library, "disk_oracle", return_value=decoded()):
            result = library.readonly_oracle(serial, parent, image, mode=True)
            self.assertEqual(result["denied_errors"], 0)
            self.assertEqual(result["counters"]["WINDOW:CLIENT_MODE:MATERIAL_READ_ONLY"], 1)
            for name, value in (("CLIENT_MODE:MATERIAL_READ_ONLY", 0), ("CLIENT_MODE:SERVICE_READ_ONLY", 0),
                                ("VOLUME:REJECTED", 1), ("BLOCK:WRITES", 1), ("BLOCK:READS", 0)):
                bad = b"".join(line + b"\n" for line in serial.splitlines()
                               if not line.startswith(b"WINDOW:" + name.encode() + b":"))
                bad += b"WINDOW:%s:%020d\n" % (name.encode(), value)
                with self.subTest(name=name, value=value), self.assertRaises(ValueError):
                    library.readonly_oracle(bad, parent, image, mode=True)
            for marker in (b"WINDOW:CLIENT_MODE:BOOTSTRAP:PASS\n", b"WINDOW:CLIENT_MODE:READ_ONLY:PASS\n"):
                with self.subTest(marker=marker), self.assertRaises(ValueError):
                    library.readonly_oracle(serial.replace(marker, b""), parent, image, mode=True)
            with self.assertRaises(ValueError):  # the service-refusal leg's evidence is not client mode
                library.readonly_oracle(serial.replace(b"VOLUME:REJECTED:%020d" % 0,
                                                       b"VOLUME:REJECTED:%020d" % library.DENIED_ERRORS),
                                        parent, image, mode=True)

    def test_foreign_parent_must_share_source_and_use_the_writable_probe_in_a_run_directory(self):
        root = ROOT / "build" / "library-evidence-host"
        root.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as name:
            directory = Path(name) / "run" / ("window-" + "2" * 32)
            directory.mkdir(parents=True)
            volume = directory / "volume.img"
            volume.write_bytes(bytes(library.volume_disk.IMAGE_SECTORS * library.volume_disk.SECTOR))
            serial_log = directory / "serial.txt"
            serial_log.write_bytes(b"WINDOW:CLEANUP:PASS\nWINDOW:CASE:PASS\nM1:PASS\n")
            report = dict(passed=True, library_gate=True, library_requested=True,
                          library_cold=False, native_gate=False, raw_qemu_exit=33, smoke_only=False,
                          qemu_sha256="f" * 64, qemu_implementation={"sha256": "a" * 64},
                          command=["controlled-qemu"], kernel_feature=library.WRITABLE_FEATURE,
                          source_fingerprint_version=3, source_sha256="b" * 64,
                          manifest={"source_sha256": "b" * 64, "kernel_feature": library.WRITABLE_FEATURE},
                          run_directory=directory.relative_to(ROOT).as_posix(), volume_sha256=sha256(volume),
                          serial_sha256=sha256(serial_log), disk_oracle=decoded(), phases={})
            for phase in library.WRITE_PHASES:
                frame = directory / (phase + ".ppm")
                frame.write_bytes(b"controlled frame")
                report["phases"][phase] = {"oracle": phase, "frame_sha256": sha256(frame)}

            def check(value, where=directory):
                (directory / "result.json").write_text(json.dumps(value))
                return library.cold_parent(where, source="b" * 64)

            with patch.object(library, "disk_oracle", return_value=decoded()):
                self.assertEqual(check(report)["image"], volume.read_bytes())
                for key, value in (("manifest", {"source_sha256": "c" * 64, "kernel_feature": library.WRITABLE_FEATURE}),
                                   ("manifest", {"source_sha256": "b" * 64, "kernel_feature": library.READONLY_FEATURE}),
                                   ("manifest", None), ("kernel_feature", library.READONLY_FEATURE),
                                   ("source_sha256", "c" * 64), ("library_cold", True)):
                    with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                        check({**report, key: value})
                # Both path checks run before result.json is read, so the message proves the reason.
                with self.assertRaisesRegex(ValueError, "not a runner directory"):
                    check(report, Path(name))
                with self.assertRaisesRegex(ValueError, "escaped checkout"):
                    check(report, Path(tempfile.gettempdir()) / "run" / ("window-" + "2" * 32))
            # A custom NOS_BUILD_DIR anywhere inside the checkout, not only build/, is supported.
            with tempfile.TemporaryDirectory(dir=ROOT, prefix="library-evidence-custom-") as custom:
                moved = Path(custom) / "run" / ("window-" + "3" * 32)
                shutil.copytree(directory, moved)
                moved_report = {**report, "run_directory": moved.relative_to(ROOT).as_posix()}
                for phase in library.WRITE_PHASES:
                    self.assertTrue((moved / (phase + ".ppm")).exists())
                (moved / "result.json").write_text(json.dumps(moved_report))
                with patch.object(library, "disk_oracle", return_value=decoded()):
                    self.assertEqual(library.cold_parent(moved, source="b" * 64)["directory"],
                                     moved.relative_to(ROOT).as_posix())


if __name__ == "__main__":
    unittest.main()
