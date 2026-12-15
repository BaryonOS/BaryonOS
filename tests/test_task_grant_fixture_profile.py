"""A03 slice 1, K's Q4 condition (#536): the unscoped FIXTURE paths of the
task-grant broker (`Broker::handle`, `Broker::trusted_grant`) exist only under
the Cargo feature `fixture-profile`, which only the `native-task-grant` broker
build may set. The volume-profile broker build must never set it. Host check
only; nothing is compiled or booted."""
from __future__ import annotations

import hashlib
import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import build_task_grant_volume  # noqa: E402

SDK_BUILD = ROOT / "sdk/examples/task-grant-broker/build.py"


def sdk_build():
    spec = importlib.util.spec_from_file_location("task_grant_sdk_build", SDK_BUILD)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def features(command: list[str]) -> str:
    return command[command.index("--features") + 1]


class FixtureProfileTests(unittest.TestCase):
    def test_sdk_build_sets_the_feature_only_on_request(self):
        build = sdk_build()
        self.assertEqual(features(build.command([])), "native")
        self.assertEqual(features(build.command(["--fixture-profile"])), "native,fixture-profile")
        for argv in (["--features", "fixture-profile"], ["--fixture-profile", "x"], ["fixture-profile"]):
            with self.assertRaises(SystemExit):
                build.command(argv)

    def test_volume_profile_broker_is_built_without_fixture_profile(self):
        calls = []
        nas_env = {"NOS_VOLUME_SERVICE_ELF": str(ROOT / "volume.elf")}
        with patch.object(build_task_grant_volume, "build_nas_users", return_value=(nas_env, None)), \
                patch.object(build_task_grant_volume, "run_logged",
                             side_effect=lambda argv, *args, **kwargs: calls.append(argv)), \
                patch.object(build_task_grant_volume, "sha256", return_value="0" * 64), \
                patch.object(build_task_grant_volume, "inspect_user", return_value={}):
            env, _ = build_task_grant_volume.build_users()
        sdk = [argv for argv in calls if str(SDK_BUILD) in argv]
        self.assertEqual(len(sdk), 1, calls)
        self.assertNotIn("--fixture-profile", sdk[0])
        self.assertEqual(features(sdk_build().command(sdk[0][sdk[0].index(str(SDK_BUILD)) + 1:])),
                         "native")
        # The broker and the client (owner, helper and dialog) share one build.
        self.assertEqual(env["NOS_KEYRING_SERVICE_ELF"], env["NOS_SYSTEM_APP_ELF"])

    def test_n7_ask_profiles_pin_the_cross_user_denial(self):
        import run_task_grant

        self.assertEqual(set(run_task_grant.ASK_CASES), {
            "volume-ask", "volume-ask-denied", "volume-ask-timeout", "volume-ask-unowned",
            "volume-ask-helper-same-session",
        })
        for case, (markers, _) in run_task_grant.VOLUME_CASES.items():
            if case == "volume-ask-helper-same-session":
                # B n1: same user, so no cross-user denial; its own marker instead.
                self.assertNotIn(run_task_grant.N7_ASK, markers)
            elif case in run_task_grant.ASK_CASES:
                self.assertIn(run_task_grant.N7_ASK, markers)
            else:
                self.assertNotIn(run_task_grant.N7_ASK, markers)
        self.assertEqual(run_task_grant.N7_HELPER_OF, "TASKGRANT:N7_HELPER_SESSION_OF:")
        self.assertEqual(run_task_grant.N7_HELPER_DIALOG_OF,
                         "TASKGRANT:N7_HELPER_DIALOG_SESSION_OF:")

    def test_n7a_unowned_is_an_exclusive_ask_leaf(self):
        """B1 (#536): N7a changes only the owner word; its marker belongs to one
        case, which also requires both deny markers and the N7 helper denial."""
        import tomllib
        import build
        import run_task_grant

        leaf = "test-task-grant-volume-ask-unowned"
        cargo = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(cargo[leaf], ["test-task-grant-volume-ask"])
        self.assertIn(leaf, build.TASK_GRANT_VOLUME_FEATURES)
        self.assertEqual(run_task_grant.FEATURES["volume-ask-unowned"], leaf)
        markers, case_marker = run_task_grant.VOLUME_CASES["volume-ask-unowned"]
        self.assertEqual(markers, run_task_grant.DENIED + (run_task_grant.ASK_ROUTE, run_task_grant.N7_ASK,
                                                           run_task_grant.N7A))
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_ASK_UNOWNED:PASS")
        holders = [case for case, (case_markers, _) in run_task_grant.VOLUME_CASES.items()
                   if run_task_grant.N7A in case_markers]
        self.assertEqual(holders, ["volume-ask-unowned"])
        kernel = (ROOT / "kernel/src/m2/m3/task_grant_volume.rs").read_text(encoding="utf-8")
        self.assertIn("const DOMAIN_OWNER: u64 = if UNOWNED { 0 } else { OWNER_USER };", kernel)
        self.assertIn("(OWNER_WORD, DOMAIN_OWNER)", kernel)
        self.assertIn("word(s, BROKER, OWNER_WORD) == DOMAIN_OWNER", kernel)

    def test_n9_ask_helper_same_session_is_an_exclusive_ask_leaf(self):
        """B n1 (#536): on the ask profile the same-session helper's ask is
        prompted under its own PID; the helper-denial claims are not made."""
        import tomllib
        import build
        import run_task_grant

        leaf = "test-task-grant-volume-ask-helper-same-session"
        cargo = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(cargo[leaf], ["test-task-grant-volume-ask"])
        self.assertIn(leaf, build.TASK_GRANT_VOLUME_FEATURES)
        case = "volume-ask-helper-same-session"
        self.assertEqual(run_task_grant.FEATURES[case], leaf)
        self.assertIn(case, run_task_grant.ASK_CASES)
        self.assertIn(case, run_task_grant.N9_CASES)
        markers, case_marker = run_task_grant.VOLUME_CASES[case]
        self.assertEqual(markers, run_task_grant.VOLUME_ASK_SAME + (run_task_grant.ASK_ROUTE,
                                                                   run_task_grant.N9_ASK))
        self.assertNotIn("TASKGRANT:HELPER_DENIED:PASS", markers)
        self.assertNotIn("TASKGRANT:FORGED_ACTOR_DENIED:PASS", markers)
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_ASK_HELPER_SAME_SESSION:PASS")
        holders = [c for c, (case_markers, _) in run_task_grant.VOLUME_CASES.items()
                   if run_task_grant.N9_ASK in case_markers]
        self.assertEqual(holders, [case])
        kernel = (ROOT / "kernel/src/m2/m3/task_grant_volume.rs").read_text(encoding="utf-8")
        self.assertIn("entry(helper.pid, OP_ASK, 1, OK) | (1 << 8)", kernel)
        self.assertIn("&[prompt, helper_prompt, prompt]", kernel)
        self.assertIn('compile_error!("N9 ask runs on the plain ask profile only");', kernel)
        # The guard excludes every other volume leaf, the non-ask denied profile included.
        guard = kernel[kernel.index(f'feature = "{leaf}",\n    any('):
                       kernel.index('compile_error!("N9 ask runs on the plain ask profile only")')]
        for other in ("denied", "ask-denied", "ask-timeout", "ask-unowned", "session-observe", "ks"):
            self.assertIn(f'feature = "test-task-grant-volume-{other}"', guard)

    def test_n9_helper_same_session_is_an_exclusive_plain_leaf(self):
        """N9 (#536): the helper joins the owner's session on the plain profile;
        the normal markers stay, plus one marker that belongs to this case."""
        import tomllib
        import build
        import run_task_grant

        leaf = "test-task-grant-volume-helper-same-session"
        cargo = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(cargo[leaf], ["native-task-grant-volume"])
        self.assertIn(leaf, build.TASK_GRANT_VOLUME_FEATURES)
        self.assertEqual(run_task_grant.FEATURES["volume-helper-same-session"], leaf)
        self.assertNotIn("volume-helper-same-session", run_task_grant.ASK_CASES)
        markers, case_marker = run_task_grant.VOLUME_CASES["volume-helper-same-session"]
        self.assertEqual(markers, run_task_grant.VOLUME_NORMAL + (run_task_grant.N9,))
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_HELPER_SAME_SESSION:PASS")
        holders = [case for case, (case_markers, _) in run_task_grant.VOLUME_CASES.items()
                   if run_task_grant.N9 in case_markers]
        self.assertEqual(holders, ["volume-helper-same-session"])
        kernel = (ROOT / "kernel/src/m2/m3/task_grant_volume.rs").read_text(encoding="utf-8")
        self.assertIn("let helper_key = if SAME_SESSION { key_o } else { key_h };", kernel)
        self.assertIn('b"TASKGRANT:N9_OWNER_LIVE_AT_HELPER_EXIT:"', kernel)
        self.assertEqual(run_task_grant.N9_OWNER_LIVE, "TASKGRANT:N9_OWNER_LIVE_AT_HELPER_EXIT:")


class KsProfileTests(unittest.TestCase):
    """B I4a/I4b (#536): the KS TEST issuer is a leaf Cargo feature on the non-ask
    volume profile, built as one gated case per build and in no other list."""

    KS1 = "test-task-grant-volume-ks1"
    N5B = "test-task-grant-volume-ks1-n5b"
    N15 = "test-task-grant-volume-ks1-n15"
    KS3 = "test-task-grant-volume-ks3"
    KS4 = "test-task-grant-volume-ks4"
    KS5 = "test-task-grant-volume-ks5"
    I5 = "test-task-grant-volume-ks-i5"
    # B I5/I1a mutants: sub-leaves of one existing case leaf each.
    I5F = "test-task-grant-volume-ks-i5-fault"
    I1A = "test-task-grant-volume-ks-i1a-forged"

    def test_ks_is_a_leaf_feature_on_the_volume_profile(self):
        import tomllib
        cargo = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(cargo["test-task-grant-volume-ks"], ["native-task-grant-volume"])
        for leaf in (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5, self.I5):
            self.assertEqual(cargo[leaf], ["test-task-grant-volume-ks"])
        self.assertEqual(cargo[self.I5F], [self.I5])
        self.assertEqual(cargo[self.I1A], [self.KS1])
        users = sorted(name for name, implied in cargo.items()
                       if any(item.startswith("test-task-grant-volume-ks") for item in implied))
        self.assertEqual(users, [self.I1A, self.I5, self.I5F, self.KS1, self.N15, self.N5B,
                                 self.KS3, self.KS4, self.KS5])
        m3 = (ROOT / "kernel/src/m2/m3.rs").read_text(encoding="utf-8")
        for guard in ('compile_error!("the KS session-end cases use the non-ask volume profile only")',
                      'compile_error!("choose exactly one KS case")'):
            self.assertIn(guard, m3)

    def test_build_accepts_one_ks_case_in_no_product_list(self):
        import build
        self.assertEqual(build.TASK_GRANT_KS_FEATURES, (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5,
                                                        self.I5, self.I5F, self.I1A))
        self.assertNotIn("test-task-grant-volume-ks", build.KERNEL_FEATURES)
        for leaf in (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5, self.I5, self.I5F, self.I1A):
            holders = sorted(name for name, value in vars(build).items()
                             if name.isupper() and isinstance(value, (list, tuple)) and leaf in value)
            self.assertEqual(holders, ["KERNEL_FEATURES", "TASK_GRANT_KS_FEATURES", "TASK_GRANT_VOLUME_FEATURES"])
        self.assertFalse([feature for feature in build.KERNEL_FEATURES if "," in feature])
        import subprocess
        refused = subprocess.run([sys.executable, "-B", str(ROOT / "tools/build.py"), "--kernel-feature",
                                  f"{self.KS1},native-system"], capture_output=True, text=True, check=False)
        self.assertEqual(refused.returncode, 2)
        self.assertIn("invalid choice", refused.stderr)

    def test_ks4_runner_requires_both_n8_submarkers_and_exact_session_counts(self):
        import run_task_grant
        self.assertEqual(run_task_grant.FEATURES["volume-ks4"], self.KS4)
        required, case_marker = run_task_grant.KS_CASES["volume-ks4"]
        self.assertIn("TASKGRANT:KS_CALLS:0:3,1,1,1,1:0,0,1,1,1", required)
        self.assertIn("TASKGRANT:KS_CALLS:5:0,0,0,5,0:0,0,0,0,0", required)
        self.assertIn("TASKGRANT:N8A_SWITCH:PASS", required)
        self.assertIn("TASKGRANT:N8B_RETURN:PASS", required)
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_KS4:PASS")

    def test_ks5_runner_pins_helper_queries_separately_from_broker(self):
        import run_task_grant
        self.assertEqual(run_task_grant.FEATURES["volume-ks5"], self.KS5)
        required, case_marker = run_task_grant.KS_CASES["volume-ks5"]
        self.assertIn("TASKGRANT:KS_CALLS:0:2,1,1,1,1:0,0,1,1,1", required)
        self.assertIn("TASKGRANT:KS_CALLS:3:0,2,1,1,1:0,0,1,1,1", required)
        self.assertIn("TASKGRANT:KS5_QUERY_NEGATIVES:PASS", required)
        self.assertIn("TASKGRANT:KS5_FORGED_IDENTITY:PASS", required)
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_KS5:PASS")

    def test_n5b_runner_requires_queued_denial_and_one_extra_session_of(self):
        import run_task_grant
        self.assertEqual(run_task_grant.FEATURES["volume-ks1-n5b"], self.N5B)
        required, case_marker = run_task_grant.KS_CASES["volume-ks1-n5b"]
        self.assertIn("TASKGRANT:KS_CALLS:0:3,2,1,1,1:0,0,1,1,1", required)
        self.assertIn("TASKGRANT:N5B_QUEUED_DENIED:PASS", required)
        self.assertIn("TASKGRANT:KS1_SIGN_OUT:PASS", required)
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_KS1_N5B:PASS")

    def test_n15_runner_pins_empty_retirement_and_service_calls(self):
        import run_task_grant
        self.assertEqual(run_task_grant.FEATURES["volume-ks1-n15"], self.N15)
        required, case_marker = run_task_grant.KS_CASES["volume-ks1-n15"]
        self.assertIn("TASKGRANT:KS_CALLS:5:0,0,1,0,1:0,0,0,0,0", required)
        self.assertIn("TASKGRANT:N15_EMPTY_RETIRE:PASS", required)
        self.assertEqual(case_marker, "TASKGRANT:CASE:VOLUME_KS1_N15:PASS")


class I5RunnerTests(unittest.TestCase):
    """B I5: host strings test the expected-red oracle, never the guest."""

    @staticmethod
    def guest(markers=None):
        import run_task_grant
        from common import with_acpi_markers

        markers = with_acpi_markers(run_task_grant.I5_REQUIRED) if markers is None else markers
        return {
            "stdout": "firmware banner\n" + "\n".join(markers) + "\n",
            "raw_qemu_exit": 35,
            "expected_exit": 35,
            "timed_out": False,
            "passed": True,
            "artifact_binding_passed": True,
        }

    def test_exact_ordered_issuer_exit_is_accepted(self):
        import run_task_grant

        self.assertEqual(run_task_grant.FEATURES[run_task_grant.I5_CASE],
                         "test-task-grant-volume-ks-i5")
        run_task_grant.verify_i5_guest(self.guest())

    def test_missing_duplicate_reversed_and_early_markers_are_rejected(self):
        import run_task_grant
        from common import with_acpi_markers

        good = list(with_acpi_markers(run_task_grant.I5_REQUIRED))
        ready = good.index(run_task_grant.I5_READY)
        witness = good.index(run_task_grant.I5_EXIT)
        for name, markers in (
            ("missing-ready", good[:ready] + good[ready + 1:]),
            ("missing-failure", good[:-1]),
            ("duplicate-ready", good[:ready + 1] + [run_task_grant.I5_READY] + good[ready + 1:]),
            ("duplicate-exit-witness", good[:witness + 1] + [run_task_grant.I5_EXIT] + good[witness + 1:]),
            ("duplicate-failure", good + good[-1:]),
            ("reversed-witness-failure", good[:-2] + list(reversed(good[-2:]))),
            ("witness-before-ready", good[:-3] + [run_task_grant.I5_EXIT, run_task_grant.I5_READY, good[-1]]),
            ("missing-boot", good[1:]),
            ("extra-marker", good + ["TASKGRANT:KS_ISSUER_GATE:PASS"]),
        ):
            with self.subTest(case=name), self.assertRaises(ValueError):
                run_task_grant.verify_i5_guest(self.guest(markers))
        early = self.guest()
        early["stdout"] = "TASKGRANT:KS_I5_ISSUER_READY:PASS\n" + early["stdout"]
        with self.assertRaises(ValueError):
            run_task_grant.verify_i5_guest(early)

    def test_fault_after_ready_cannot_pass_as_issuer_exit(self):
        import run_task_grant
        from common import with_acpi_markers

        fault = list(with_acpi_markers(run_task_grant.I5_REQUIRED))
        fault.remove(run_task_grant.I5_EXIT)
        with self.assertRaises(ValueError):
            run_task_grant.verify_i5_guest(self.guest(fault))

    def test_other_fail_panic_pass_and_numeric_evidence_are_rejected(self):
        import run_task_grant
        from common import with_acpi_markers

        good = list(with_acpi_markers(run_task_grant.I5_REQUIRED))
        for extra in ("TASKGRANT:FAIL:OTHER", "M1:FAIL:OTHER", "KERNEL:PANIC",
                      "TASKGRANT:CASE:VOLUME_KS1:PASS", "TASKGRANT:PASS", "M1:PASS",
                      "TASKGRANT:KS_CALLS:00000000000000000001"):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                run_task_grant.verify_i5_guest(self.guest(good + [extra]))

    def test_wrong_exit_timeout_failed_harness_and_bad_artifact_are_rejected(self):
        import run_task_grant

        for field, value in (("raw_qemu_exit", 33), ("expected_exit", 33),
                             ("timed_out", True), ("passed", False),
                             ("artifact_binding_passed", False)):
            with self.subTest(field=field), self.assertRaises(ValueError):
                guest = self.guest()
                guest[field] = value
                run_task_grant.verify_i5_guest(guest)

    def test_case_wiring_keeps_expected_negative_and_seed_integrity(self):
        import run_task_grant

        frozen = "0" * 64
        seed_sha = hashlib.sha256(b"seed").hexdigest()
        with tempfile.TemporaryDirectory() as temporary:
            build = Path(temporary)
            (build / "manifest.json").write_text(json.dumps({
                "kernel_feature": run_task_grant.FEATURES[run_task_grant.I5_CASE],
                "source_sha256": frozen,
                "kernel": {"sha256": "1" * 64},
                "loader": {"sha256": "2" * 64},
            }))
            guest = self.guest()
            guest.update(volume_initial_sha256=seed_sha, volume_final_sha256=seed_sha)
            with patch.object(run_task_grant, "BUILD", build), \
                    patch.object(run_task_grant, "source_hash", return_value=frozen), \
                    patch.object(run_task_grant, "run_guest", return_value=guest) as run, \
                    patch.object(run_task_grant.volume_disk, "create_image",
                                 side_effect=lambda path, _: path.write_bytes(b"seed")), \
                    patch.object(sys, "argv", ["run_task_grant.py", "--case", run_task_grant.I5_CASE]):
                self.assertEqual(run_task_grant.main(), 0)
                self.assertEqual(run.call_args.kwargs["expected_exit"], 35)
                self.assertEqual(run.call_args.kwargs["volume_variant"], "seeded-read")
            report = json.loads((build / f"native-task-grant-{run_task_grant.I5_CASE}.json").read_text())
            self.assertTrue(report["passed"])
            self.assertEqual(report["test_kind"], "expected_negative")
            self.assertEqual(report["guest_outcome"], "issuer_ended")
            self.assertEqual(report["issuer_end_path"], "exit")
            self.assertNotIn("issuer_fault_path", report)
            self.assertFalse(report["criterion_claimed"])
            self.assertEqual(report["volume_sha256"], seed_sha)
            guest["volume_final_sha256"] = "3" * 64
            with patch.object(run_task_grant, "BUILD", build), \
                    patch.object(run_task_grant, "source_hash", return_value=frozen), \
                    patch.object(run_task_grant, "run_guest", return_value=guest), \
                    patch.object(run_task_grant.volume_disk, "create_image",
                                 side_effect=lambda path, _: path.write_bytes(b"seed")), \
                    patch.object(sys, "argv", ["run_task_grant.py", "--case", run_task_grant.I5_CASE]):
                self.assertEqual(run_task_grant.main(), 1)

    def test_fault_mutant_accepts_only_ready_then_fault_failure(self):
        import run_task_grant
        from common import with_acpi_markers

        case = run_task_grant.I5_FAULT_CASE
        self.assertEqual(run_task_grant.FEATURES[case], "test-task-grant-volume-ks-i5-fault")
        fault = list(with_acpi_markers(run_task_grant.I5_FAULT_REQUIRED))
        run_task_grant.verify_negative_guest(case, self.guest(fault))
        self.assertNotIn(run_task_grant.I5_EXIT, fault)
        ready = fault.index(run_task_grant.I5_READY)
        for name, markers in (
            # The discriminator: an exit witness must never appear on the fault path.
            ("exit-witness", fault[:-1] + [run_task_grant.I5_EXIT, fault[-1]]),
            ("exit-sequence", list(with_acpi_markers(run_task_grant.I5_REQUIRED))),
            ("missing-ready", fault[:ready] + fault[ready + 1:]),
            ("missing-failure", fault[:-1]),
            ("process-fault", fault[:-1] + ["TASKGRANT:FAIL:PROCESS_FAULT"]),
        ):
            with self.subTest(case=name), self.assertRaises(ValueError):
                run_task_grant.verify_negative_guest(case, self.guest(markers))

    def test_forged_identity_mutant_fails_closed_before_injection(self):
        import run_task_grant
        from common import with_acpi_markers

        case = run_task_grant.I1A_FORGED_CASE
        self.assertEqual(run_task_grant.FEATURES[case], "test-task-grant-volume-ks-i1a-forged")
        forged = list(with_acpi_markers(run_task_grant.I1A_FORGED_REQUIRED))
        run_task_grant.verify_negative_guest(case, self.guest(forged))
        for name, markers in (
            ("identity-pass", forged[:-1] + [run_task_grant.KS_INJECTED_IDENTITY]),
            ("pass-then-fail", forged[:-1] + [run_task_grant.KS_INJECTED_IDENTITY, forged[-1]]),
            ("injected-negative", forged[:-1] + ["TASKGRANT:FAIL:KS_INJECTED_NEGATIVE"]),
            ("issuer-ended", forged[:-1] + [run_task_grant.KS_ISSUER_ENDED]),
            ("continued", forged + list(run_task_grant.VOLUME_START)),
        ):
            with self.subTest(case=name), self.assertRaises(ValueError):
                run_task_grant.verify_negative_guest(case, self.guest(markers))
        green = self.guest(forged)
        green["raw_qemu_exit"] = 33
        with self.assertRaises(ValueError):
            run_task_grant.verify_negative_guest(case, green)

    def test_normal_case_rejects_i5_marker(self):
        import run_task_grant

        frozen = "0" * 64
        with tempfile.TemporaryDirectory() as temporary:
            build = Path(temporary)
            (build / "manifest.json").write_text(json.dumps({
                "kernel_feature": run_task_grant.FEATURES["volume-ks1"],
                "source_sha256": frozen,
                "kernel": {"sha256": "1" * 64},
                "loader": {"sha256": "2" * 64},
            }))
            guest = {"stdout": run_task_grant.I5_READY, "raw_qemu_exit": 33, "passed": True}
            with patch.object(run_task_grant, "BUILD", build), \
                    patch.object(run_task_grant, "source_hash", return_value=frozen), \
                    patch.object(run_task_grant, "run_guest", return_value=guest), \
                    patch.object(sys, "argv", ["run_task_grant.py", "--case", "volume-ks1"]):
                self.assertEqual(run_task_grant.main(), 1)


if __name__ == "__main__":
    unittest.main()
