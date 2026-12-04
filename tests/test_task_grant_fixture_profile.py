"""A03 slice 1, K's Q4 condition (#536): the unscoped FIXTURE paths of the
task-grant broker (`Broker::handle`, `Broker::trusted_grant`) exist only under
the Cargo feature `fixture-profile`, which only the `native-task-grant` broker
build may set. The volume-profile broker build must never set it. Host check
only; nothing is compiled or booted."""
from __future__ import annotations

import importlib.util
import sys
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
            "volume-ask", "volume-ask-denied", "volume-ask-timeout",
        })
        for case, (markers, _) in run_task_grant.VOLUME_CASES.items():
            if case in run_task_grant.ASK_CASES:
                self.assertIn(run_task_grant.N7_ASK, markers)
            else:
                self.assertNotIn(run_task_grant.N7_ASK, markers)
        self.assertEqual(run_task_grant.N7_HELPER_OF, "TASKGRANT:N7_HELPER_SESSION_OF:")


class KsProfileTests(unittest.TestCase):
    """B I4a/I4b (#536): the KS TEST issuer is a leaf Cargo feature on the non-ask
    volume profile, built as one gated case per build and in no other list."""

    KS1 = "test-task-grant-volume-ks1"
    N5B = "test-task-grant-volume-ks1-n5b"
    N15 = "test-task-grant-volume-ks1-n15"
    KS3 = "test-task-grant-volume-ks3"
    KS4 = "test-task-grant-volume-ks4"
    KS5 = "test-task-grant-volume-ks5"

    def test_ks_is_a_leaf_feature_on_the_volume_profile(self):
        import tomllib
        cargo = tomllib.loads((ROOT / "kernel/Cargo.toml").read_text(encoding="utf-8"))["features"]
        self.assertEqual(cargo["test-task-grant-volume-ks"], ["native-task-grant-volume"])
        for leaf in (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5):
            self.assertEqual(cargo[leaf], ["test-task-grant-volume-ks"])
        users = sorted(name for name, implied in cargo.items()
                       if any(item.startswith("test-task-grant-volume-ks") for item in implied))
        self.assertEqual(users, [self.KS1, self.N15, self.N5B, self.KS3, self.KS4, self.KS5])
        m3 = (ROOT / "kernel/src/m2/m3.rs").read_text(encoding="utf-8")
        for guard in ('compile_error!("the KS session-end cases use the non-ask volume profile only")',
                      'compile_error!("choose exactly one KS case")'):
            self.assertIn(guard, m3)

    def test_build_accepts_one_ks_case_in_no_product_list(self):
        import build
        self.assertEqual(build.TASK_GRANT_KS_FEATURES, (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5))
        self.assertNotIn("test-task-grant-volume-ks", build.KERNEL_FEATURES)
        for leaf in (self.KS1, self.N5B, self.N15, self.KS3, self.KS4, self.KS5):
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


if __name__ == "__main__":
    unittest.main()
