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


if __name__ == "__main__":
    unittest.main()
