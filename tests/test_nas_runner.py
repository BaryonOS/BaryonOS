"""Synthetic runner-verifier negatives, not evidence that the guest ran."""
from pathlib import Path
import contextlib
import io
import sys
import tempfile
import re
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import test_nas as runner


PAYLOAD = bytes(range(1, 41)) + bytes(range(101, 141))
SESSION, UPLOAD = PAYLOAD[:40], PAYLOAD[40:]
# Independent of the runner: every 16-byte window of each 40-byte token.
WINDOWS = [token[start:start + 16] for token in (SESSION, UPLOAD) for start in range(25)]


class FakeQemu:
    """Stand-in at the subprocess.Popen boundary: exact stdout/stderr bytes, exit 33.

    It mocks only the QEMU process; it proves how the runner handles raw
    output, not that a guest ran."""

    def __init__(self, stdout, stderr):
        self.stdout, self.stderr, self.returncode = io.BytesIO(stdout), io.BytesIO(stderr), 33

    def communicate(self, timeout=None):
        return self.stdout.read(), self.stderr.read()

    def poll(self):
        return self.returncode

    def wait(self, timeout=None):
        return self.returncode

    def kill(self):
        pass


# Independent copy of the expected per-role (ok, error) replies.
COUNTS = {"normal": [(16, 1), (27, 7), (11, 6)], "recover": [(4, 0), (4, 5), (0, 5)],
          "interrupt": [(2, 0), (6, 2), (4, 2)], "repair": [(4, 0), (4, 3), (0, 3)],
          "offline": [(3, 0), (8, 2), (5, 2)], "resume": [(3, 0), (15, 2), (12, 2)],
          "revoke_interrupt": [(2, 0), (6, 2), (4, 2)], "revoke_repair": [(4, 0), (4, 3), (0, 3)],
          "fault_purge": [(1, 3), (1, 5), (0, 2)], "fault_commit": [(1, 3), (1, 5), (0, 2)],
          "admin_unbound": [(0, 0), (0, 0), (0, 0)], "admin_locked": [(0, 0), (0, 0), (0, 0)],
          "recover_other_user": [(0, 1), (0, 1), (0, 0)],
          "overview": [(16, 1), (32, 22), (11, 6), (5, 15)],
          "overview_unbound": [(16, 1), (27, 7), (11, 6), (0, 0)],
          "invite_refusal": [(16, 1), (17, 10), (1, 9)],
          "key1_spoof": [(16, 1), (27, 7), (11, 6)]}
REFUSAL = ("admin_unbound", "admin_locked", "recover_other_user")
SCREEN = ("overview", "overview_unbound")
READ_ONLY = ("recover", *REFUSAL)
# Cold boots after a volume fault reuse an existing stage's kernel build.
STAGE = {"fault_purge_repair": "revoke_repair", "fault_commit_resume": "resume"}
FAULT_FEATURES = ("test-system-nas-fault-purge", "test-system-nas-fault-commit")


def transcript(case, ticks=7000):
    case = STAGE.get(case, case)
    numbers = [("ADMIN_PID", 1), ("GUEST_PID", 4)]
    for slot, (ok, errors) in zip((1, 0, 3, 4), COUNTS[case]):
        denied = (slot == 0 and case in ("admin_unbound", "admin_locked")) if case in REFUSAL \
            else slot == 3 or (slot == 0 and case == "overview_unbound")
        numbers.extend([("ROLE_SLOT", slot), ("RPC_OK", ok), ("RPC_ERRORS", errors),
                        ("RIGHTS_DENIED", int(denied)), ("STACK_TOUCHED", 4096)])
    numbers.extend([("ENTROPY_BYTES", 256), ("DISK_READS", 1),
                    ("DISK_WRITES", int(case not in READ_ONLY)),
                    ("DISK_FLUSHES", int(case not in READ_ONLY))])
    head = ["NAS:REPLAY_INPUT:PASS"] if case == "recover" else []
    head += ["NAS:OVERVIEW_GRANT:PASS"] if case in SCREEN else []
    head += ["NAS:INJECT:KEY1_SPOOF:PASS"] if case == "key1_spoof" else []
    head += ["NAS:KEY_CUSTODY:PASS", "NAS:SESSION_BOOTSTRAP:PASS", "NAS:MANIFEST:PASS"]
    export = {"normal": ["NAS:REPLAY_EXPORT:PASS", "NAS:GUEST_OFFLINE:PASS"],
              "interrupt": ["NAS:PURGE_INTERRUPTED:PASS"],
              "offline": ["NAS:NAS_OFFLINE:PASS"],
              "revoke_interrupt": ["NAS:REVOKE_INTERRUPTED:PASS"],
              "revoke_repair": ["NAS:RECOVERY_PENDING:PASS", "NAS:RECOVERY_OFFLINE:PASS"],
              "fault_purge": ["NAS:VOLUME_FAULT:PASS"],
              "fault_commit": ["NAS:VOLUME_FAULT:PASS"],
              **{refusal: ["NAS:ADMIN_REFUSED:PASS"] for refusal in REFUSAL},
              "overview": ["NAS:GUEST_OFFLINE:PASS", "NAS:SCREEN_DONE:PASS"],
              "overview_unbound": ["NAS:GUEST_OFFLINE:PASS", "NAS:SCREEN_REFUSED:PASS",
                                   "NAS:SCREEN_DONE:PASS"],
              "key1_spoof": ["NAS:GUEST_OFFLINE:PASS",
                             "NAS:INJECT:KEY1_SPOOF_REVOKED:PASS"]}.get(case, [])
    screen = ["NAS:SCREEN_SESSION:PASS"] if case in SCREEN else []
    return "\n".join([*runner.BOOT, *head,
                      *[f"NAS:{name}:{value:020d}" for name, value in numbers],
                      *export, "NAS:BROKERS:PASS", *screen, "NAS:SESSION_TARGET:PASS",
                      "NAS:CLEANUP:PASS",
                      *([f"NAS:STAGE_TICKS:{ticks:020d}"] if case == "invite_refusal" else []),
                      f"NAS:CASE:{case.upper()}:PASS", "M1:PASS"]) + "\n"


class NasRunnerTests(unittest.TestCase):
    def test_replay_mark_and_firmware_path_are_the_literal_kernel_values(self):
        self.assertEqual(runner.REPLAY_MAGIC, b"BOSRPL01")
        self.assertEqual(runner.REPLAY_FW_CFG, "opt/baryon-os/nas-replay")
        kernel = (runner.ROOT / "kernel/src/m2/m3/nas.rs").read_text()
        self.assertIn('MAGIC: &[u8; 8] = b"BOSRPL01";', kernel)
        self.assertIn('FW_CFG_NAME: &[u8] = b"opt/baryon-os/nas-replay";', kernel)

    def test_safe_serial_keeps_only_allowlisted_failure_diagnostics(self):
        serial = "\n".join([
            "NAS:FAIL:ROLE_RESULT",
            "NAS:ERROR:SLOT:00000000000000000003",
            "NAS:ERROR:STEP:00000000000000000017",
            "NAS:ERROR:DETAIL:00000000000000000011",
            "BLOCK:TIMEOUT:OP:FLUSH",
            "BLOCK:TIMEOUT:USED_INDEX_DEVICE:00000000000000000144",
            "BLOCK:TIMEOUT:OP:" + PAYLOAD.hex().upper(),
            "NAS:TIMEOUT:SLOT:00000000000000000002",
            "NAS:TIMEOUT:STEP:00000000000000000123",
            "NAS:FAIL:" + PAYLOAD.hex().upper(),
            "NAS:ERROR:STEP:000000000000000000017",
            "NAS:FAIL:UNEXPECTED SECRET",
        ]) + "\n"

        archived = runner.safe_serial_evidence(serial)

        self.assertIn("NAS:FAIL:ROLE_RESULT\n", archived)
        self.assertIn("NAS:ERROR:SLOT:00000000000000000003\n", archived)
        self.assertIn("NAS:ERROR:STEP:00000000000000000017\n", archived)
        self.assertIn("NAS:ERROR:DETAIL:00000000000000000011\n", archived)
        self.assertIn("BLOCK:TIMEOUT:OP:FLUSH\n", archived)
        self.assertIn("BLOCK:TIMEOUT:USED_INDEX_DEVICE:00000000000000000144\n", archived)
        self.assertNotIn("BLOCK:TIMEOUT:OP:" + PAYLOAD.hex().upper(), archived)
        self.assertIn("NAS:TIMEOUT:SLOT:00000000000000000002\n", archived)
        self.assertIn("NAS:TIMEOUT:STEP:00000000000000000123\n", archived)
        self.assertNotIn(PAYLOAD.hex().upper(), archived)
        self.assertNotIn("UNEXPECTED SECRET", archived)
        self.assertIn("NAS:OUTPUT:REDACTED\n", archived)

    def test_safe_serial_keeps_every_block_timeout_line_of_the_kernel(self):
        kernel = (runner.ROOT / "kernel/src/m2/m3.rs").read_text()
        operations = re.findall(r'b"(BLOCK:TIMEOUT:OP:[A-Z]+)\\n"', kernel)
        numbers = re.findall(r'print_number\(b"(BLOCK:TIMEOUT:[A-Z_]+:)"', kernel)
        self.assertEqual((len(operations), len(numbers)), (4, 6))
        serial = "\n".join([*operations, *(f"{label}{7:020d}" for label in numbers)]) + "\n"
        self.assertEqual(runner.safe_serial_evidence(serial), serial)

    def test_exact_normal_and_cold_evidence(self):
        for case in runner.FEATURES:
            result = runner.evaluate(case, transcript(case), 33, False)
            self.assertEqual((result["admin_pid"], result["guest_pid"]), (1, 4))

    def test_refusal_stages_need_the_kernel_verdict_and_a_read_only_disk(self):
        for case in REFUSAL:
            serial = transcript(case)
            for bad in (serial.replace("NAS:ADMIN_REFUSED:PASS\n", ""),
                        serial.replace("NAS:DISK_WRITES:00000000000000000000",
                                       "NAS:DISK_WRITES:00000000000000000001"),
                        # The NAS answered instead of refusing at ingress.
                        serial.replace("NAS:RIGHTS_DENIED:00000000000000000001",
                                       "NAS:RIGHTS_DENIED:00000000000000000000")):
                with self.subTest(case=case):
                    if bad == serial:
                        continue
                    with self.assertRaises(ValueError):
                        runner.evaluate(case, bad, 33, False)

    def test_screen_stages_need_the_screen_evidence_and_no_handoff(self):
        # P04 box 2: fresh writable disks, no token channel, and every screen
        # marker and role count is required (B RB1-RB3, K).
        for case in SCREEN:
            self.assertNotIn(case, runner.PARENTS)
            self.assertNotIn(case, runner.READ_ONLY)
            self.assertIn(case, runner.NO_HANDOFF)
            serial = transcript(case)
            role = "NAS:ROLE_SLOT:00000000000000000004\n"
            group = serial[serial.index(role):serial.index("NAS:ENTROPY_BYTES:")]
            for bad in (serial.replace("NAS:OVERVIEW_GRANT:PASS\n", ""),
                        serial.replace("NAS:SCREEN_DONE:PASS\n", ""),
                        serial.replace("NAS:SCREEN_SESSION:PASS\n", ""),
                        serial.replace(group, ""),
                        serial.replace("NAS:SCREEN_DONE:PASS\nNAS:BROKERS:PASS\n",
                                       "NAS:BROKERS:PASS\nNAS:SCREEN_DONE:PASS\n"),
                        # The screen's grant must be judged before the bootstrap.
                        serial.replace("NAS:OVERVIEW_GRANT:PASS\nNAS:KEY_CUSTODY:PASS\n"
                                       "NAS:SESSION_BOOTSTRAP:PASS\n",
                                       "NAS:KEY_CUSTODY:PASS\nNAS:SESSION_BOOTSTRAP:PASS\n"
                                       "NAS:OVERVIEW_GRANT:PASS\n"),
                        serial.replace("NAS:CASE:" + case.upper(), "NAS:CASE:NORMAL")):
                with self.subTest(case=case):
                    self.assertNotEqual(bad, serial)
                    with self.assertRaises(ValueError):
                        runner.evaluate(case, bad, 33, False)
        # The bound screen's Denied replies, and the unbound one's refusal at
        # the NAS ingress, are both required.
        bound = transcript("overview")
        unbound = transcript("overview_unbound")
        for case, bad in (
                ("overview", bound.replace("NAS:RPC_ERRORS:00000000000000000015",
                                           "NAS:RPC_ERRORS:00000000000000000014")),
                ("overview_unbound", unbound.replace("NAS:SCREEN_REFUSED:PASS\n", "")),
                ("overview_unbound", unbound.replace(
                    "NAS:ROLE_SLOT:00000000000000000000\nNAS:RPC_OK:00000000000000000027\n"
                    "NAS:RPC_ERRORS:00000000000000000007\nNAS:RIGHTS_DENIED:00000000000000000001",
                    "NAS:ROLE_SLOT:00000000000000000000\nNAS:RPC_OK:00000000000000000027\n"
                    "NAS:RPC_ERRORS:00000000000000000007\nNAS:RIGHTS_DENIED:00000000000000000000"))):
            with self.subTest(case=case, bad=bad[-40:]):
                with self.assertRaises(ValueError):
                    runner.evaluate(case, bad, 33, False)
        # A screen stage's evidence never passes as a four-role stage.
        with self.assertRaises(ValueError):
            runner.evaluate("normal", bound, 33, False)

    def test_invite_refusal_needs_its_counts_ticks_and_a_new_disk(self):
        # R41/FR-P01-S1: a fresh writable disk, no token channel, the derived
        # counts (K condition 1) and the stage tick count (K condition 4).
        case = "invite_refusal"
        self.assertNotIn(case, runner.PARENTS)
        self.assertNotIn(case, runner.READ_ONLY)
        self.assertIn(case, runner.NO_HANDOFF)
        self.assertEqual(runner.FEATURES[case], "test-system-nas-invite-refusal")
        self.assertEqual(runner.TIMEOUT, {case: 360})
        serial = transcript(case)
        self.assertEqual(runner.evaluate(case, serial, 33, False)["stage_ticks"], 7000)
        ticks = "NAS:STAGE_TICKS:00000000000000007000\n"
        for bad in (serial.replace(ticks, ""),
                    serial.replace(ticks, "NAS:STAGE_TICKS:00000000000000005999\n"),
                    serial.replace(ticks, "NAS:STAGE_TICKS:00000000000000020000\n"),
                    serial.replace(ticks, "") .replace("NAS:CLEANUP:PASS\n",
                                                       "NAS:CLEANUP:PASS\n" + ticks * 2),
                    # A refused Accept that succeeded moves one error to ok.
                    serial.replace("NAS:RPC_OK:00000000000000000001\n"
                                   "NAS:RPC_ERRORS:00000000000000000009",
                                   "NAS:RPC_OK:00000000000000000002\n"
                                   "NAS:RPC_ERRORS:00000000000000000008"),
                    # K condition 3: no normal-stage replay or offline markers.
                    serial.replace("NAS:MANIFEST:PASS\n",
                                   "NAS:MANIFEST:PASS\nNAS:GUEST_OFFLINE:PASS\n"),
                    serial.replace("NAS:CASE:INVITE_REFUSAL", "NAS:CASE:NORMAL")):
            with self.subTest(bad=bad[-60:]):
                self.assertNotEqual(bad, serial)
                with self.assertRaises(ValueError):
                    runner.evaluate(case, bad, 33, False)
        # The tick line survives the safe-serial filter (an archived run kept it).
        self.assertIn(ticks, runner.safe_serial_evidence(serial))
        # The stage's tick line never passes in another stage.
        with self.assertRaises(ValueError):
            runner.evaluate("normal", transcript("normal").replace(
                "NAS:CASE:NORMAL", ticks + "NAS:CASE:NORMAL"), 33, False)

    def test_bad_exit_timeout_and_late_failure_rejected(self):
        serial = transcript("normal")
        for raw, timeout, text in [(0, False, serial), (True, False, serial),
                                   (33, True, serial), (33, False, serial + "PANIC\n"),
                                   (33, False, serial + "NAS:FAIL:late\n")]:
            with self.subTest(raw=raw, timeout=timeout, text=text[-20:]):
                with self.assertRaises(ValueError):
                    runner.evaluate("normal", text, raw, timeout)

    def test_missing_duplicated_or_changed_role_assertions_rejected(self):
        serial = transcript("normal")
        line = "NAS:RIGHTS_DENIED:00000000000000000001"
        mutations = [
            serial.replace(line, "NAS:RIGHTS_DENIED:00000000000000000000"),
            serial.replace(line, ""),
            serial.replace(line, line + "\n" + line),
            serial.replace("NAS:STACK_TOUCHED:00000000000000004096",
                           "NAS:STACK_TOUCHED:00000000000000065537"),
            serial.replace("NAS:GUEST_PID:00000000000000000004",
                           "NAS:GUEST_PID:00000000000000000001"),
            serial.replace("NAS:RPC_ERRORS:00000000000000000007",
                           "NAS:RPC_ERRORS:00000000000000000006"),
        ]
        for text in mutations:
            with self.assertRaises(ValueError):
                runner.evaluate("normal", text, 33, False)

    def test_actual_guest_exit_marker_is_required_only_in_normal_stage(self):
        normal = transcript("normal")
        marker = "NAS:GUEST_OFFLINE:PASS\n"
        for text in [normal.replace(marker, ""), normal + marker,
                     normal.replace(marker, "NAS:GUEST_OFFLINE:READY\n")]:
            with self.subTest(text=text[-100:]), self.assertRaises(ValueError):
                runner.evaluate("normal", text, 33, False)
        with self.assertRaises(ValueError):
            runner.evaluate("recover", transcript("recover") + marker, 33, False)

    def test_replay_markers_are_case_bound(self):
        normal, cold = transcript("normal"), transcript("recover")
        for case, text in [("normal", normal.replace("NAS:REPLAY_EXPORT:PASS\n", "")),
                           ("normal", normal + "NAS:REPLAY_EXPORT:PASS\n"),
                           ("recover", cold.replace("NAS:REPLAY_INPUT:PASS\n", "")),
                           ("recover", cold.replace("NAS:REPLAY_INPUT:PASS", "NAS:REPLAY_EXPORT:PASS")),
                           # The pre-#110 synthetic cold counters no longer pass.
                           ("recover", cold.replace("NAS:RPC_ERRORS:00000000000000000005",
                                                    "NAS:RPC_ERRORS:00000000000000000004"))]:
            with self.subTest(case=case, text=text[-60:]), self.assertRaises(ValueError):
                runner.evaluate(case, text, 33, False)

    def test_cold_write_and_missing_entropy_or_read_rejected(self):
        serial = transcript("recover")
        for name, old, new in [("DISK_WRITES", 0, 1), ("DISK_FLUSHES", 0, 1),
                                ("DISK_READS", 1, 0), ("ENTROPY_BYTES", 256, 0)]:
            with self.subTest(name=name):
                text = serial.replace(f"NAS:{name}:{old:020d}", f"NAS:{name}:{new:020d}")
                with self.assertRaises(ValueError):
                    runner.evaluate("recover", text, 33, False)


    def test_interrupt_stage_requires_the_exact_crash_marker_and_counts(self):
        serial = transcript("interrupt")
        marker = "NAS:PURGE_INTERRUPTED:PASS\n"
        mutations = [
            serial.replace(marker, ""),
            serial + marker,
            serial.replace(marker, "NAS:PURGE_INTERRUPTED:READY\n"),
            # An answered evict (one more admin success) is not the crash window.
            serial.replace("NAS:RPC_OK:00000000000000000002", "NAS:RPC_OK:00000000000000000003"),
            serial.replace("NAS:DISK_WRITES:00000000000000000001", "NAS:DISK_WRITES:00000000000000000000"),
        ]
        for text in mutations:
            with self.subTest(text=text[-80:]), self.assertRaises(ValueError):
                runner.evaluate("interrupt", text, 33, False)
        for case in ("normal", "recover", "repair"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                runner.evaluate(case, transcript(case).replace(
                    "NAS:BROKERS:PASS", "NAS:PURGE_INTERRUPTED:PASS\nNAS:BROKERS:PASS"), 33, False)

    def test_repair_stage_must_write_and_must_not_replay(self):
        serial = transcript("repair")
        for text in [serial.replace("NAS:DISK_WRITES:00000000000000000001",
                                    "NAS:DISK_WRITES:00000000000000000000"),
                     serial.replace("NAS:MANIFEST:PASS", "NAS:REPLAY_INPUT:PASS\nNAS:MANIFEST:PASS"),
                     # Cold replay counters are not repair evidence.
                     serial.replace("NAS:RPC_ERRORS:00000000000000000003",
                                    "NAS:RPC_ERRORS:00000000000000000005")]:
            with self.subTest(text=text[-80:]), self.assertRaises(ValueError):
                runner.evaluate("repair", text, 33, False)

    def test_stage_parents_are_fixed(self):
        self.assertEqual(runner.PARENTS,
                         {"recover": "normal", "repair": "interrupt", "resume": "offline",
                          "revoke_repair": "revoke_interrupt", "fault_purge": "offline",
                          "fault_purge_repair": "fault_purge", "fault_commit": "offline",
                          "fault_commit_resume": "fault_commit", "admin_unbound": "normal",
                          "admin_locked": "normal", "recover_other_user": "normal"})
        self.assertEqual(list(runner.FEATURES),
                         ["normal", "recover", "interrupt", "repair", "offline", "resume",
                          "revoke_interrupt", "revoke_repair", "fault_purge",
                          "fault_purge_repair", "fault_commit", "fault_commit_resume",
                          "admin_unbound", "admin_locked", "recover_other_user",
                          "overview", "overview_unbound", "invite_refusal", "key1_spoof"])
        self.assertEqual(runner.FEATURES["fault_purge"], "test-system-nas-fault-purge")
        self.assertEqual(runner.FEATURES["fault_commit"], "test-system-nas-fault-commit")
        self.assertEqual(runner.FEATURES["fault_purge_repair"], "test-system-nas-revoke-repair")
        self.assertEqual(runner.FEATURES["fault_commit_resume"], "test-system-nas-resume")
        self.assertEqual(runner.VOLUME_FAULT, ("fault_purge", "fault_commit"))
        for case in ("fault_purge", "fault_purge_repair", "fault_commit", "fault_commit_resume"):
            self.assertIn(case, runner.NO_HANDOFF)
        # Every parent runs before its child in the gate order.
        order = list(runner.FEATURES)
        for child, parent in runner.PARENTS.items():
            self.assertLess(order.index(parent), order.index(child))
        self.assertEqual(runner.FEATURES["revoke_interrupt"], "test-system-nas-revoke-interrupt")
        self.assertEqual(runner.FEATURES["revoke_repair"], "test-system-nas-revoke-repair")
        self.assertIn("revoke_interrupt", runner.NO_HANDOFF)
        self.assertIn("revoke_repair", runner.NO_HANDOFF)

    def test_revoke_window_requires_its_own_crash_marker_and_counts(self):
        serial = transcript("revoke_interrupt")
        marker = "NAS:REVOKE_INTERRUPTED:PASS\n"
        mutations = [
            ("revoke_interrupt", serial.replace(marker, "")),
            ("revoke_interrupt", serial + marker),
            # The evict-window marker is not revoke-window evidence.
            ("revoke_interrupt", serial.replace(marker, "NAS:PURGE_INTERRUPTED:PASS\n")),
            # An answered revoke (one more admin success) is not the crash window.
            ("revoke_interrupt", serial.replace("NAS:RPC_OK:00000000000000000002",
                                                "NAS:RPC_OK:00000000000000000003")),
            ("revoke_interrupt", serial.replace("NAS:DISK_WRITES:00000000000000000001",
                                                "NAS:DISK_WRITES:00000000000000000000")),
            # The repair boot must write (explicit purge, then the evict).
            ("revoke_repair", transcript("revoke_repair").replace(
                "NAS:DISK_WRITES:00000000000000000001", "NAS:DISK_WRITES:00000000000000000000")),
            ("revoke_repair", transcript("revoke_repair").replace(
                "NAS:BROKERS:PASS", marker + "NAS:BROKERS:PASS")),
            # Exit without a pending operation does not prove B-P02-4.
            ("revoke_repair", transcript("revoke_repair").replace(
                "NAS:RECOVERY_PENDING:PASS\n", "")),
            ("fault_purge_repair", transcript("fault_purge_repair").replace(
                "NAS:RECOVERY_PENDING:PASS\nNAS:RECOVERY_OFFLINE:PASS",
                "NAS:RECOVERY_OFFLINE:PASS\nNAS:RECOVERY_PENDING:PASS")),
            # P02 step 3b (c): the kernel must reap the recovery principal.
            ("revoke_repair", transcript("revoke_repair").replace(
                "NAS:RECOVERY_OFFLINE:PASS\n", "")),
            ("repair", transcript("repair").replace(
                "NAS:BROKERS:PASS", "NAS:RECOVERY_OFFLINE:PASS\nNAS:BROKERS:PASS")),
            ("interrupt", transcript("interrupt").replace(
                "NAS:PURGE_INTERRUPTED:PASS\n", marker)),
        ]
        for case, text in mutations:
            with self.subTest(case=case, text=text[-80:]), self.assertRaises(ValueError):
                runner.evaluate(case, text, 33, False)
        self.assertIn(marker, runner.safe_serial_evidence(serial))

    def test_volume_fault_requires_its_marker_counts_and_kernel_pass(self):
        marker = "NAS:VOLUME_FAULT:PASS\n"
        for case in ("fault_purge", "fault_commit"):
            serial = transcript(case)
            self.assertEqual(runner.evaluate(case, serial, 33, False)["roles"][0]["RPC_ERRORS"], 3)
            mutations = [
                # Fault never fired, fired twice, NAS success, wrong exit code
                # or word 40: the kernel fails the boot instead of this marker.
                serial.replace(marker, ""),
                serial.replace(marker, "NAS:FAIL:VOLUME_FAULT_RESULT\n"),
                serial + marker,
                # A crash-window marker is not a volume fault.
                serial.replace(marker, "NAS:REVOKE_INTERRUPTED:PASS\n"),
                # An answered revoke (one more admin success) is not the fault.
                serial.replace("NAS:RPC_OK:00000000000000000001\nNAS:RPC_ERRORS:00000000000000000003",
                               "NAS:RPC_OK:00000000000000000002\nNAS:RPC_ERRORS:00000000000000000002"),
                serial.replace(f"NAS:CASE:{case.upper()}:PASS", "NAS:CASE:REVOKE_INTERRUPT:PASS"),
            ]
            for text in mutations:
                with self.subTest(case=case, text=text[-90:]), self.assertRaises(ValueError):
                    runner.evaluate(case, text, 33, False)
            with self.subTest(case=case, exit=35), self.assertRaises(ValueError):
                runner.evaluate(case, serial.replace(marker, "NAS:FAIL:VOLUME_FAULT_RESULT\n"),
                                35, False)
        # The marker in any other stage, or the cold boots' own markers swapped.
        for case in ("normal", "revoke_interrupt", "fault_purge_repair", "fault_commit_resume"):
            with self.subTest(case=case), self.assertRaises(ValueError):
                runner.evaluate(case, transcript(case).replace(
                    "NAS:BROKERS:PASS", marker + "NAS:BROKERS:PASS"), 33, False)
        with self.assertRaises(ValueError):
            runner.evaluate("fault_purge_repair", transcript("resume"), 33, False)
        self.assertEqual(runner.evaluate("fault_purge_repair", transcript("revoke_repair"),
                                         33, False)["roles"][0]["RPC_OK"], 4)
        self.assertIn(marker, runner.safe_serial_evidence(transcript("fault_purge")))
        self.assertIn("NAS:FAIL:VOLUME_FAULT_RESULT",
                      runner.safe_serial_evidence("NAS:FAIL:VOLUME_FAULT_RESULT\n"))

    def test_only_the_fault_stages_accept_the_volume_fault_build(self):
        def report(volume):
            return {"binaries": {"nas-probe": {"features": ["native"]},
                                 "nas-volume": {"features": volume}}}
        plain, fault = ["native"], ["native", "test-volume-fault"]
        for case in runner.FEATURES:
            wanted = fault if case in ("fault_purge", "fault_commit") else plain
            runner.check_volume_features(case, report(wanted))
            # S condition 2: the fault build in a normal (or any other) stage
            # fails, and so does a fault stage without the fault.
            with self.subTest(case=case), self.assertRaises(ValueError):
                runner.check_volume_features(case, report(plain if wanted == fault else fault))
        with self.assertRaises(ValueError):
            runner.check_volume_features("normal", {"binaries": {
                "nas-probe": {"features": ["native", "test-volume-fault"]},
                "nas-volume": {"features": plain}}})
        with self.assertRaises(ValueError):
            runner.check_volume_features("normal", {"synthetic": True})

    def test_offline_stage_requires_the_nas_exit_marker_and_resume_must_write(self):
        offline, resume = transcript("offline"), transcript("resume")
        marker = "NAS:NAS_OFFLINE:PASS\n"
        for case, text in [
            ("offline", offline.replace(marker, "")),
            ("offline", offline + marker),
            # A delivered offline edit (one more guest success) is not offline.
            ("offline", offline.replace("NAS:RPC_OK:00000000000000000005",
                                        "NAS:RPC_OK:00000000000000000006")),
            ("resume", resume.replace("NAS:BROKERS:PASS", marker + "NAS:BROKERS:PASS")),
            ("resume", resume.replace("NAS:DISK_WRITES:00000000000000000001",
                                      "NAS:DISK_WRITES:00000000000000000000")),
            ("resume", resume.replace("NAS:MANIFEST:PASS",
                                      "NAS:REPLAY_INPUT:PASS\nNAS:MANIFEST:PASS")),
        ]:
            with self.subTest(case=case, text=text[-80:]), self.assertRaises(ValueError):
                runner.evaluate(case, text, 33, False)

    def test_spoof_stage_needs_its_labelled_injection_and_revocation(self):
        # K #592 addendum 15a (a2): the injection marker precedes the custody
        # verdict, the revocation follows the guest's exit, and neither may
        # appear in any other stage.
        case = "key1_spoof"
        self.assertEqual(runner.FEATURES[case], "test-system-nas-key1-spoof")
        self.assertIn(case, runner.NO_HANDOFF)
        self.assertNotIn(case, runner.PARENTS)
        self.assertEqual(runner.COUNTS[case], runner.COUNTS["normal"])
        serial = transcript(case)
        runner.evaluate(case, serial, 33, False)
        inject = "NAS:INJECT:KEY1_SPOOF:PASS\n"
        revoked = "NAS:INJECT:KEY1_SPOOF_REVOKED:PASS\n"
        custody = "NAS:KEY_CUSTODY:PASS\n"
        offline = "NAS:GUEST_OFFLINE:PASS\n"
        for bad in (serial.replace(inject, ""),
                    serial.replace(inject + custody, custody + inject),
                    serial.replace(revoked, ""),
                    serial.replace(offline + revoked, revoked + offline),
                    serial.replace(offline, "NAS:REPLAY_EXPORT:PASS\n" + offline),
                    serial.replace("NAS:CASE:KEY1_SPOOF:PASS", "NAS:CASE:NORMAL:PASS"),
                    serial.replace(revoked, "NAS:FAIL:SPOOF_REVOKE\n"),
                    # Duplicating a legitimate marker is not evidence.
                    serial.replace(inject, inject + inject),
                    serial.replace(revoked, revoked + revoked)):
            with self.subTest(bad=bad[-60:]):
                self.assertNotEqual(bad, serial)
                with self.assertRaises(ValueError):
                    runner.evaluate(case, bad, 33, False)
        # (a2): each marker is rejected individually when inserted into any
        # other stage; every other stage's clean transcript passes first.
        for other in runner.FEATURES:
            if other == case:
                continue
            clean = transcript(other)
            runner.evaluate(other, clean, 33, False)
            for marker in (inject, revoked):
                with self.subTest(case=other, marker=marker.strip()):
                    bad = clean.replace(custody, marker + custody)
                    self.assertNotEqual(bad, clean)
                    with self.assertRaises(ValueError):
                        runner.evaluate(other, bad, 33, False)
        lines = [inject.strip(), revoked.strip(), "NAS:CASE:KEY1_SPOOF:PASS",
                 "NAS:FAIL:SPOOF_REVOKE"]
        self.assertEqual(runner.safe_serial_evidence("\n".join(lines) + "\n"),
                         "\n".join(lines) + "\n")

    def test_every_stage_needs_the_key_custody_verdict_before_the_bootstrap(self):
        # ADR-P02-GUEST-VOLUME-20261209 item 5(d): a missing, repeated or late
        # KEY1 custody verdict, or its kernel failure, fails every stage.
        marker = "NAS:KEY_CUSTODY:PASS\n"
        for case in runner.FEATURES:
            serial = transcript(case)
            for bad in (serial.replace(marker, ""),
                        serial.replace(marker, marker + marker),
                        serial.replace(marker, "").replace(
                            "NAS:MANIFEST:PASS\n", "NAS:MANIFEST:PASS\n" + marker),
                        serial.replace(marker, "NAS:FAIL:KEY_CUSTODY\n"),
                        serial.replace("NAS:CLEANUP:PASS\n", "NAS:FAIL:KEY_SERVICE_STATE\n")):
                with self.subTest(case=case, bad=bad[-60:]):
                    self.assertNotEqual(bad, serial)
                    with self.assertRaises(ValueError):
                        runner.evaluate(case, bad, 33, False)
        lines = ["NAS:KEY_CUSTODY:PASS", "NAS:FAIL:KEY_CUSTODY", "NAS:FAIL:KEY_SERVICE_STATE"]
        self.assertEqual(runner.safe_serial_evidence("\n".join(lines) + "\n"),
                         "\n".join(lines) + "\n")

    def test_new_markers_and_failures_survive_safe_serial(self):
        lines = ["NAS:PURGE_INTERRUPTED:PASS", "NAS:CASE:INTERRUPT:PASS", "NAS:CASE:REPAIR:PASS",
                 "NAS:NAS_OFFLINE:PASS", "NAS:CASE:OFFLINE:PASS", "NAS:CASE:RESUME:PASS",
                 "NAS:FAIL:NAS_EXIT_FLAG",
                 "NAS:FAIL:INTERRUPT_RESULT", "NAS:FAIL:REPAIR_STATE",
                 "NAS:FAIL:ADMIN_NOT_WAITING", "NAS:FAIL:ADMIN_EXITED",
                 "NAS:FAIL:REFUSAL_UNRUN"]
        self.assertEqual(runner.safe_serial_evidence("\n".join(lines) + "\n"), "\n".join(lines) + "\n")


class NasLifecycleTests(unittest.TestCase):
    def setUp(self):
        root = runner.ROOT / "build"
        root.mkdir(exist_ok=True)
        temporary = tempfile.TemporaryDirectory(prefix="nas-lifecycle-test-", dir=root)
        self.addCleanup(temporary.cleanup)
        self.base = Path(temporary.name)
        self.build = self.base / "build"
        self.code, self.variables = self.base / "code.fd", self.base / "vars.fd"
        self.code.write_bytes(b"synthetic code")
        self.variables.write_bytes(b"synthetic vars")
        self.qemu = self.base / "qemu"
        self.qemu.write_bytes(b"\x7fELF synthetic test implementation")
        self.mutation = None
        self.capture = runner.REPLAY_MAGIC + PAYLOAD
        self.capture_mode = None
        self.serial_extra, self.stderr_extra, self.outputs = {}, {}, {}
        self.executions = 0
        self.handoff = runner.private_handoff_dir()
        self.addCleanup(runner.shutil.rmtree, self.handoff, True)
        for target, name, value in [
            (runner, "BUILD", self.build),
            (runner, "source_hash", lambda: "fixed source"),
            (runner, "environment", lambda: {"PATH": ""}),
            (runner, "build", self.fake_build),
            (runner, "firmware", lambda: (self.code, self.variables)),
            (runner.subprocess, "Popen", self.fake_popen),
            (runner, "check_nas_disk", lambda *args: {"synthetic": True}),
            (runner, "check_interrupted_image", self.fake_interrupted_oracle),
            (runner, "check_resume_image", self.fake_interrupted_oracle),
            (runner.shutil, "which", lambda *args, **kwargs: str(self.qemu)),
            (runner.subprocess, "check_output",
             lambda command, **kwargs: "a" * 40 if command[0] == "git" else "QEMU test\n"),
        ]:
            context = patch.object(target, name, value)
            context.start()
            self.addCleanup(context.stop)

    def fake_interrupted_oracle(self, _image, _admin, _guest, stage):
        self.oracle_stages = getattr(self, "oracle_stages", []) + [stage]
        return {"synthetic": True, "stage": stage}

    def fake_build(self, _loader, feature, _label):
        esp = self.build / "esp"
        (esp / "EFI/BOOT").mkdir(parents=True, exist_ok=True)
        (esp / "kernel.elf").write_bytes(b"synthetic kernel")
        (esp / "EFI/BOOT/BOOTX64.EFI").write_bytes(b"synthetic loader")
        return {
            "source_sha256": "fixed source",
            "nas_probe": {"binaries": {
                "nas-probe": {"features": ["native"]},
                "nas-volume": {"features": ["native", *(
                    ["test-volume-fault"] if feature in FAULT_FEATURES else [])]}}},
            "kernel_feature": feature,
            "kernel": {"sha256": runner.sha256(esp / "kernel.elf")},
            "loader": {"sha256": runner.sha256(esp / "EFI/BOOT/BOOTX64.EFI")},
        }

    def fake_popen(self, command, **_kwargs):
        self.executions += 1
        first_drive = command[command.index("-drive") + 1]
        run = (runner.ROOT / first_drive.split("file=", 1)[1]).parent
        if self.mutation:
            self.mutation(run)
        case = next(name for name in runner.FEATURES if f"nas-{name}-" in run.name)
        if case in runner.NO_HANDOFF:
            self.assertNotIn("-chardev", command)
            self.assertNotIn("-fw_cfg", command)
        elif case == "normal":
            chardev = command[command.index("-chardev") + 1]
            capture_path = Path(chardev.split("path=", 1)[1])
            capture_path.write_bytes(self.capture)
            if self.capture_mode is not None:
                capture_path.chmod(self.capture_mode)
        else:
            fw_cfg = command[command.index("-fw_cfg") + 1]
            self.cold_input_seen = Path(fw_cfg.split("file=", 1)[1]).read_bytes()
        stdout = transcript(case).encode() + self.serial_extra.get(case, b"")
        stderr = self.stderr_extra.get(case, b"")
        self.outputs[case] = (stdout, stderr)
        return FakeQemu(stdout, stderr)

    def run_silently(self, case="normal", parent=None):
        with contextlib.redirect_stdout(io.StringIO()):
            return runner.run_case(case, parent, self.handoff)

    def assert_leak_fails(self, case="normal", parent=None, *labels):
        report = self.run_silently(case, parent)
        self.assertIs(report["passed"], False)
        for label in labels:
            self.assertIn(label, report.get("error", ""))
        run = runner.ROOT / report["run_directory"]
        for name, original in zip(("serial", "stderr"), self.outputs[case]):
            archived = (run / f"{name}.txt").read_text()
            self.assertTrue(archived.startswith("REDACTED"), name)
            self.assertIn(runner.hashlib.sha256(original).hexdigest(), archived)
            self.assertNotIn("NAS:CASE:", archived)
        return report

    def assert_no_token_material(self, *folders):
        for folder in (self.base, *folders):
            for path in folder.rglob("*"):
                if not path.is_file():
                    continue
                data = path.read_bytes()
                for window in WINDOWS:
                    self.assertNotIn(window, data, path)
                    self.assertNotIn(window.hex().encode(), data.lower(), path)

    def test_published_pair_omits_host_paths_and_keeps_cold_binding(self):
        cases = {case: runner.FEATURES[case] for case in ("normal", "recover")}
        with patch.object(runner, "FEATURES", cases), patch.object(
            runner, "private_handoff_dir", return_value=self.handoff
        ), contextlib.redirect_stdout(io.StringIO()) as console:
            self.assertEqual(runner.main(), 0)
        summary = (self.build / "nas-system-gate.json").read_text(encoding="utf-8")
        for path in (runner.ROOT, self.handoff):
            self.assertTrue(str(path) not in summary + console.getvalue(), "host path in published NAS evidence")
        normal, cold = runner.json.loads(summary)["stages"]
        for stage in (normal, cold):
            run = runner.ROOT / stage["run_directory"]
            self.assertEqual(runner.json.loads((run / "result.json").read_text(encoding="utf-8")), stage)
            self.assertEqual(stage["platform"]["qemu_path"], self.qemu.name)
            self.assertEqual(stage["command"][0], self.qemu.name)
        self.assertIn("<handoff>/normal-capture.bin", " ".join(normal["command"]))
        self.assertIn("<handoff>/cold-input.bin", " ".join(cold["command"]))
        self.assertEqual(cold["replay_input"]["payload_sha256"], normal["replay_handoff"]["payload_sha256"])
        self.assertFalse(self.handoff.exists())

    def test_exact_pair_reaches_the_cold_vm_only_through_the_private_handoff(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True, parent.get("error"))
        binding = parent["replay_handoff"]
        self.assertEqual(binding["payload_sha256"], runner.hashlib.sha256(PAYLOAD).hexdigest())
        self.assertNotIn(PAYLOAD.hex(), runner.json.dumps(parent))
        self.assertFalse((self.handoff / "normal-capture.bin").exists())
        cold = self.run_silently("recover", parent)
        self.assertIs(cold["passed"], True, cold.get("error"))
        self.assertEqual(self.cold_input_seen, PAYLOAD)
        for report in (parent, cold):
            run = runner.ROOT / report["run_directory"]
            self.assertEqual((run / "serial.txt").read_text(), transcript(report["case"]))
            self.assertEqual((run / "stderr.txt").read_text(), "")
        self.assertEqual(cold["replay_input"]["payload_sha256"], binding["payload_sha256"])
        self.assertNotIn(PAYLOAD.hex(), runner.json.dumps(cold))
        for path in self.handoff.iterdir():
            self.assertEqual(path.stat().st_mode & 0o077, 0, path.name)

    def test_repair_boots_only_on_the_exact_passing_interrupt_image_writable(self):
        interrupt = self.run_silently("interrupt")
        self.assertIs(interrupt["passed"], True, interrupt.get("error"))
        self.assertIn("readonly=off", " ".join(interrupt["command"]))
        for parent in (None, dict(interrupt, case="normal"), dict(interrupt, passed=False),
                       dict(interrupt, source_sha256="other")):
            with self.subTest(parent=None if parent is None else parent["case"]):
                with self.assertRaises(ValueError):
                    self.run_silently("repair", parent)
        repair = self.run_silently("repair", interrupt)
        self.assertIs(repair["passed"], True, repair.get("error"))
        self.assertIn("readonly=off", " ".join(repair["command"]))
        self.assertEqual(self.oracle_stages, ["interrupt", "repair"])
        with self.assertRaises(ValueError):
            self.run_silently("interrupt", interrupt)
        (runner.ROOT / interrupt["image"]).write_bytes(b"\0" * (1 << 20))
        with self.assertRaises(ValueError):
            self.run_silently("repair", interrupt)

    def test_resume_boots_only_on_the_exact_passing_offline_image_writable(self):
        offline = self.run_silently("offline")
        self.assertIs(offline["passed"], True, offline.get("error"))
        for parent in (None, dict(offline, case="interrupt"), dict(offline, passed=False)):
            with self.subTest(parent=None if parent is None else parent["case"]):
                with self.assertRaises(ValueError):
                    self.run_silently("resume", parent)
        resume = self.run_silently("resume", offline)
        self.assertIs(resume["passed"], True, resume.get("error"))
        for report in (offline, resume):
            self.assertIn("readonly=off", " ".join(report["command"]))
        self.assertEqual(self.oracle_stages, ["offline", "resume"])
        (runner.ROOT / offline["image"]).write_bytes(b"\0" * (1 << 20))
        with self.assertRaises(ValueError):
            self.run_silently("resume", offline)

    def test_volume_fault_chain_boots_only_on_its_exact_passing_parents(self):
        patcher = patch.object(runner, "check_volume_fault_image", self.fake_interrupted_oracle)
        patcher.start()
        self.addCleanup(patcher.stop)
        offline = self.run_silently("offline")
        self.assertIs(offline["passed"], True, offline.get("error"))
        for fault, child in (("fault_purge", "fault_purge_repair"),
                             ("fault_commit", "fault_commit_resume")):
            with self.subTest(fault=fault):
                with self.assertRaises(ValueError):
                    self.run_silently(fault, None)
                faulted = self.run_silently(fault, offline)
                self.assertIs(faulted["passed"], True, faulted.get("error"))
                self.assertIn("readonly=off", " ".join(faulted["command"]))
                for parent in (offline, dict(faulted, passed=False)):
                    with self.assertRaises(ValueError):
                        self.run_silently(child, parent)
                cold = self.run_silently(child, faulted)
                self.assertIs(cold["passed"], True, cold.get("error"))
        self.assertEqual(self.oracle_stages, ["offline", "fault_purge", "fault_purge_repair",
                                              "fault_commit", "fault_commit_resume"])

    def test_missing_short_or_unframed_capture_fails_the_normal_run(self):
        for capture in (b"", runner.REPLAY_MAGIC + PAYLOAD[:-1], b"BOSRPL02" + PAYLOAD,
                        runner.REPLAY_MAGIC + bytes(40) + PAYLOAD[40:],
                        runner.REPLAY_MAGIC + PAYLOAD + b"x"):
            with self.subTest(capture=capture[:12]):
                for path in list(self.handoff.iterdir()):
                    path.unlink()
                self.capture = capture
                self.assertIs(self.run_silently()["passed"], False)

    def test_archive_filters_unlisted_lines_after_raw_validation(self):
        self.serial_extra["normal"] = b"unlisted debug output\n"
        report = self.run_silently()
        self.assertIs(report["passed"], True, report.get("error"))
        archived = (runner.ROOT / report["run_directory"] / "serial.txt").read_text()
        self.assertNotIn("unlisted debug output", archived)
        self.assertEqual(archived, transcript("normal") + "NAS:OUTPUT:REDACTED\n")

    def test_misframed_capture_is_searched_whole_and_redacted(self):
        # A second exported pair and a junk-prefixed frame both fail framing;
        # the leak check must still see every captured byte (fail closed).
        second = bytes(range(160, 240))
        cases = (
            ("double-frame", runner.REPLAY_MAGIC + PAYLOAD + runner.REPLAY_MAGIC + second, second[:40]),
            ("junk-prefix", bytes(64) + runner.REPLAY_MAGIC + PAYLOAD, SESSION),
            ("wrong-magic", b"BOSRPL02" + PAYLOAD, SESSION[8:32]),
        )
        for name, capture, leaked in cases:
            with self.subTest(case=name):
                for path in list(self.handoff.iterdir()):
                    path.unlink()
                self.capture = capture
                self.serial_extra["normal"] = leaked.hex().encode() + b"\n"
                self.assert_leak_fails("normal", None, "capture:serial:hex")
                for run in (self.base / "build").rglob("nas-normal-*"):
                    if run.is_dir() and (run / "serial.txt").exists():
                        self.assertNotIn(leaked.hex(), (run / "serial.txt").read_text().lower())

    def test_unreadable_or_oversize_capture_redacts_output_without_a_reference(self):
        for name, capture, mode in (("oversize", runner.REPLAY_MAGIC + PAYLOAD + bytes(runner.CAPTURE_LIMIT), None),
                                    ("group-readable", runner.REPLAY_MAGIC + PAYLOAD, 0o644)):
            with self.subTest(case=name):
                for path in list(self.handoff.iterdir()):
                    path.unlink()
                self.capture, self.capture_mode = capture, mode
                self.assert_leak_fails("normal", None, "reference-unavailable")
        self.capture_mode = None

    def test_realistic_shared_prefix_tokens_are_detected_without_false_positives(self):
        # services/nas/native-core encode_token: boot(32 random, shared) || le64(serial).
        boot = bytes(range(200, 232))
        session, upload = boot + (1).to_bytes(8, "little"), boot + (2).to_bytes(8, "little")
        references = runner.pair_references(session + upload)
        self.assertEqual(runner.token_leaks({"serial": transcript("normal").encode()}, references), [])
        found = runner.token_leaks({"serial": b"x " + upload.hex().encode()}, references)
        self.assertIn("upload:serial:hex", found)

    def test_token_leaks_checks_every_window_of_both_tokens(self):
        references = runner.pair_references(PAYLOAD)
        for window in WINDOWS:
            for form, data in (("raw", window), ("hex", window.hex().encode())):
                with self.subTest(window=window[:2].hex(), form=form):
                    self.assertTrue(runner.token_leaks({"serial": b"<" + data + b">"}, references))
        self.assertEqual(runner.token_leaks({"serial": SESSION[:15].hex().encode()}, references), [])

    def test_empty_capture_is_not_redacted_and_fails_on_framing(self):
        self.capture = b""
        report = self.run_silently()
        self.assertIs(report["passed"], False)
        archived = (runner.ROOT / report["run_directory"] / "serial.txt").read_text()
        self.assertFalse(archived.startswith("REDACTED"))

    def test_token_bytes_in_archived_serial_fail_the_run(self):
        self.serial_extra["normal"] = PAYLOAD.hex().encode() + b"\n"
        self.assertIs(self.run_silently()["passed"], False)

    def test_session_token_alone_as_hex_fails_the_run(self):
        self.serial_extra["normal"] = b"debug " + SESSION.hex().encode() + b"\n"
        self.assert_leak_fails("normal", None, "session:serial:hex")

    def test_upload_token_alone_fails_the_run(self):
        self.serial_extra["normal"] = UPLOAD.hex().encode() + b"\n"
        report = self.assert_leak_fails("normal", None, "upload:serial:hex")
        # Holds only for this synthetic disjoint fixture; real tokens share a
        # 32-byte prefix (see test_realistic_shared_prefix_tokens_...).
        self.assertNotIn("session:", report["error"])

    def test_uppercase_hex_token_fails_the_run(self):
        self.serial_extra["normal"] = UPLOAD.hex().upper().encode() + b"\n"
        self.assert_leak_fails("normal", None, "upload:serial:hex")

    def test_raw_token_bytes_fail_the_run_before_text_decoding(self):
        # UPLOAD contains 0x80..0x8c: not valid UTF-8, so a decoded-text
        # search can never see these bytes.
        for token, label in ((UPLOAD, "upload:serial:raw"), (SESSION, "session:serial:raw")):
            with self.subTest(label=label):
                self.serial_extra["normal"] = b"\x00" + token + b"\n"
                self.assert_leak_fails("normal", None, label)

    def test_every_16_byte_token_window_fails_the_run(self):
        for token, start, form, label in ((SESSION, 0, "hex", "session:serial:hex"),
                                          (SESSION, 12, "hex", "session:serial:hex"),
                                          (SESSION, 24, "raw", "session:serial:raw"),
                                          (UPLOAD, 7, "raw", "upload:serial:raw"),
                                          (UPLOAD, 24, "hex", "upload:serial:hex")):
            with self.subTest(label=label, start=start):
                window = token[start:start + 16]
                self.serial_extra["normal"] = (window.hex().encode() if form == "hex" else window) + b"\n"
                self.assert_leak_fails("normal", None, label)
        # Documented threshold (LEAK_WINDOW): shorter fragments are not matched.
        self.serial_extra["normal"] = SESSION[:15].hex().encode() + b"\n"
        self.assertIs(self.run_silently()["passed"], True)

    def test_token_leak_in_qemu_stderr_fails_the_run(self):
        self.stderr_extra["normal"] = b"qemu: " + SESSION.hex().encode() + b"\n"
        self.assert_leak_fails("normal", None, "session:stderr:hex")

    def test_cold_run_token_leak_is_detected_before_archiving(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True, parent.get("error"))
        self.serial_extra["recover"] = SESSION.hex().encode() + b"\n"
        self.assert_leak_fails("recover", parent, "session:serial:hex")
        self.assert_no_token_material()

    def test_leaking_run_leaves_no_original_output_on_disk(self):
        self.serial_extra["normal"] = b"debug " + PAYLOAD.hex().encode() + b"\n"
        self.stderr_extra["normal"] = b"qemu: " + UPLOAD + b"\n"
        report = self.assert_leak_fails("normal", None, "session:serial:hex", "upload:stderr:raw")
        self.assertEqual(sorted(path.name for path in self.handoff.iterdir()), [])
        self.assert_no_token_material(self.handoff)
        self.assertNotIn(PAYLOAD.hex(), runner.json.dumps(report))

    def test_cold_run_refuses_a_changed_or_unbound_handoff(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True, parent.get("error"))
        payload = self.handoff / "payload.bin"
        original = payload.read_bytes()
        # Both refusals must happen before any QEMU start.
        before = self.executions
        payload.write_bytes(bytes(80))
        with self.assertRaises(ValueError):
            self.run_silently("recover", parent)
        payload.write_bytes(original)
        other = dict(parent, replay_handoff=dict(parent["replay_handoff"], origin_run_id="other-run"))
        with self.assertRaises(ValueError):
            self.run_silently("recover", other)
        self.assertEqual(self.executions, before)

    def test_cold_input_changed_during_the_run_is_rejected(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True, parent.get("error"))

        def mutate(run):
            cold = self.handoff / "cold-input.bin"
            cold.chmod(0o600)
            cold.write_bytes(bytes(80))
            cold.chmod(0o400)

        self.mutation = mutate
        self.assertIs(self.run_silently("recover", parent)["passed"], False)

    def test_refused_handoff_directory_inside_the_checkout_is_removed(self):
        inside = self.base / "handoff-inside-checkout"
        inside.mkdir()
        with patch.object(runner.tempfile, "mkdtemp", lambda **_kwargs: str(inside)):
            with self.assertRaisesRegex(ValueError, "outside the checkout"):
                runner.private_handoff_dir()
        self.assertFalse(inside.exists())

    def test_setup_failure_keeps_private_paths_out_of_summary_and_console(self):
        error = OSError(f"Cannot copy {self.build / 'image'} to {self.handoff / 'payload.bin'}")
        with patch.object(runner, "private_handoff_dir", return_value=self.handoff), patch.object(
            runner, "run_case", side_effect=error
        ), contextlib.redirect_stdout(io.StringIO()) as console:
            self.assertEqual(runner.main(), 1)
        summary = (self.build / "nas-system-gate.json").read_text(encoding="utf-8")
        self.assertIn("OSError: Cannot copy", summary)
        self.assertIn("<handoff>/payload.bin", summary)
        for path in (runner.ROOT, self.handoff):
            self.assertTrue(str(path) not in summary + console.getvalue(), "host path in NAS failure")

    def test_gate_removes_the_handoff_directory_on_leak_and_unexpected_error(self):
        made, original = [], runner.private_handoff_dir

        def handoff_dir():
            made.append(original())
            return made[-1]

        self.serial_extra["normal"] = SESSION.hex().encode() + b"\n"
        with patch.object(runner, "private_handoff_dir", handoff_dir):
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(runner.main(), 1)
            with patch.object(runner, "run_case", side_effect=TypeError("unexpected")):
                with self.assertRaises(TypeError), contextlib.redirect_stdout(io.StringIO()):
                    runner.main()
        self.assertEqual(len(made), 2)
        for directory in made:
            self.assertFalse(directory.exists(), directory)
        self.assert_no_token_material()

    def test_runs_without_a_private_handoff_directory_are_refused(self):
        with self.assertRaisesRegex(ValueError, "handoff"):
            with contextlib.redirect_stdout(io.StringIO()):
                runner.run_case("normal", None, None)
        self.assertEqual(self.executions, 0)

    def test_artifact_mutation_after_launch_cannot_pass(self):
        for relative in ("esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI", "OVMF_CODE.fd"):
            with self.subTest(relative=relative):
                self.mutation = lambda run: (run / relative).write_bytes(b"changed")
                self.assertIs(self.run_silently()["passed"], False)

    def test_platform_drift_is_rejected_before_cold_launch(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True)
        for change in ("firmware", "vars-template", "qemu", "machine"):
            with self.subTest(change=change):
                old_code, old_qemu = self.code.read_bytes(), self.qemu.read_bytes()
                old_vars = self.variables.read_bytes()
                count = self.executions
                # A real drift: always a machine other than the parent's,
                # independent of NOS_QEMU_MACHINE in the test environment.
                other = next(m for m in ("pc-q35-7.2", "pc-q35-10.0")
                             if m != parent["platform"]["machine"])
                context = patch.object(runner, "qemu_machine", return_value=other)
                if change == "firmware":
                    self.code.write_bytes(b"different firmware")
                if change == "qemu":
                    self.qemu.write_bytes(b"\x7fELF different implementation")
                if change == "vars-template":
                    self.variables.write_bytes(b"different original vars")
                with context if change == "machine" else contextlib.nullcontext():
                    with self.assertRaisesRegex(ValueError, "platform"):
                        self.run_silently("recover", parent)
                self.assertEqual(self.executions, count)
                self.code.write_bytes(old_code)
                self.qemu.write_bytes(old_qemu)
                self.variables.write_bytes(old_vars)

    def test_mutable_guest_vars_are_not_treated_as_immutable_template(self):
        self.mutation = lambda run: (run / "OVMF_VARS.fd").write_bytes(b"guest updated vars")
        self.assertIs(self.run_silently()["passed"], True)

    def test_qemu_and_original_firmware_cannot_change_during_execution(self):
        for path in (self.qemu, self.code, self.variables):
            with self.subTest(path=path.name):
                original = path.read_bytes()
                self.mutation = lambda _run: path.write_bytes(b"changed")
                self.assertIs(self.run_silently()["passed"], False)
                path.write_bytes(original)

    def test_unchanged_platform_accepts_cold_pair(self):
        parent = self.run_silently()
        self.assertIs(parent["passed"], True)
        cold = self.run_silently("recover", parent)
        self.assertIs(cold["passed"], True)
        self.assertEqual(parent["platform"], cold["platform"])
        self.assertEqual(self.executions, 2)

    def test_wrapper_is_setup_failure_before_execute(self):
        self.qemu.write_bytes(b"#!/bin/sh\nexec other-qemu\n")
        with self.assertRaisesRegex(RuntimeError, "actual QEMU ELF"):
            self.run_silently()
        self.assertEqual(self.executions, 0)

    def test_version_probe_cannot_change_executable_before_vm(self):
        def version_probe(command, **_kwargs):
            self.qemu.write_bytes(b"changed by version probe")
            return "QEMU test"

        with patch.object(runner.subprocess, "check_output", version_probe):
            with self.assertRaisesRegex(ValueError, "immutable"):
                self.run_silently()
        self.assertEqual(self.executions, 0)


if __name__ == "__main__":
    unittest.main()
