"""Negative artifact-binding checks; these mocks do not execute guest code."""
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build_nas


class NasBuildTests(unittest.TestCase):
    def setUp(self):
        root = build_nas.ROOT / "build"
        root.mkdir(exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(prefix="nas-build-test-", dir=root)
        self.addCleanup(self.temporary.cleanup)
        self.base = Path(self.temporary.name)
        self.build = self.base / "build"
        self.output = self.build / "users/nas"
        self.target = self.base / "target"
        self.plan = {"entry": 0x40000000, "segments": [{"flags": 5}]}
        self.mutation = None
        self.commands = []
        for name, value in (
            ("BUILD", self.build),
            ("TARGET", self.target),
            ("inspect_user", lambda _: self.plan),
            ("run_logged", self.fake_build),
        ):
            context = patch.object(build_nas, name, value)
            context.start()
            self.addCleanup(context.stop)

    def fake_build(self, command, label, extra_env=None):
        if label == "build-nas-keyring":
            # ADR-P02-GUEST-VOLUME-20261209 item 4: unmodified Key Service ELF, own target dir.
            self.assertEqual(command[-1], str(build_nas.ROOT / "sdk/examples/keyring/build.py"))
            self.assertEqual(extra_env, {"CARGO_TARGET_DIR": str(self.target / "nas-keyring")})
            binary = self.target / "nas-keyring/x86_64-unknown-none/release/keyring-service"
            binary.parent.mkdir(parents=True, exist_ok=True)
            binary.write_bytes(b"keyring-service")
            return
        self.assertEqual(label, "build-nas-users")
        self.assertIsNone(extra_env)
        self.assertEqual(command[-4:], ["--target-dir", str(self.target / "nas-native"),
                                        "--output-dir", str(self.output)])
        self.commands.append(command)
        fault = "--volume-fault" in command
        self.output.mkdir(parents=True, exist_ok=True)
        binaries = {}
        for name in ("nas-probe", "nas-volume"):
            data = name.encode()
            (self.output / f"{name}.elf").write_bytes(data)
            binaries[name] = {
                "sha256": hashlib.sha256(data).hexdigest(),
                "bytes": len(data),
                "elf": self.plan,
                "features": ["native", *(["test-volume-fault"]
                                         if fault and name == "nas-volume" else [])],
            }
        report = {"gate": "crosscompile-and-elf-inspection-only",
                  "native_execution": False, "binaries": binaries}
        if self.mutation:
            self.mutation(report)
        (self.output / "build-report.json").write_text(json.dumps(report))

    def test_slots_bind_only_the_inspected_binaries(self):
        bindings, report = build_nas.build_users()
        probe = str(self.output / "nas-probe.elf")
        key_service = self.target / "nas-keyring/x86_64-unknown-none/release/keyring-service"
        self.assertEqual(bindings, {
            "NOS_SYSTEM_INIT_ELF": probe,
            "NOS_SYSTEM_APP_ELF": probe,
            "NOS_KEYRING_SERVICE_ELF": probe,
            "NOS_VOLUME_SERVICE_ELF": str(self.output / "nas-volume.elf"),
            "NOS_NAS_KEY_SERVICE_ELF": str(key_service.resolve()),
        })
        self.assertEqual(report["key_service"]["sha256"],
                         hashlib.sha256(b"keyring-service").hexdigest())
        self.assertIs(report["native_execution"], False)
        standalone = json.loads((self.output / "build-report.json").read_text(encoding="utf-8"))
        self.assertEqual(standalone, report)

    def test_only_an_explicit_fault_build_compiles_the_volume_fault(self):
        build_nas.build_users()
        self.assertNotIn("--volume-fault", self.commands[-1])
        _, report = build_nas.build_users(volume_fault=True)
        self.assertIn("--volume-fault", self.commands[-1])
        self.assertEqual(report["binaries"]["nas-volume"]["features"],
                         ["native", "test-volume-fault"])
        self.assertEqual(report["binaries"]["nas-probe"]["features"], ["native"])

    def test_kernel_build_maps_the_fault_only_to_the_two_fault_stages(self):
        import build
        self.assertEqual(build.NAS_VOLUME_FAULT_FEATURES,
                         ("test-system-nas-fault-purge", "test-system-nas-fault-commit"))
        self.assertLess(set(build.NAS_VOLUME_FAULT_FEATURES), set(build.NAS_FEATURES))
        self.assertNotIn("native-system-nas-probe", build.NAS_VOLUME_FAULT_FEATURES)

    def test_a_feature_set_other_than_the_requested_one_is_rejected(self):
        for volume_fault, name, features in (
                # S condition 2: a normal or S09-stage build carrying the fault.
                (False, "nas-volume", ["native", "test-volume-fault"]),
                (True, "nas-volume", ["native"]),
                (False, "nas-probe", ["native", "test-volume-fault"]),
                (False, "nas-volume", None)):
            with self.subTest(volume_fault=volume_fault, name=name, features=features):
                self.mutation = lambda report: report["binaries"][name].update({"features": features})
                with self.assertRaisesRegex(ValueError, "feature set differs"):
                    build_nas.build_users(volume_fault=volume_fault)

    def test_digest_size_and_load_plan_tampering_are_rejected(self):
        for field, value in (("sha256", "0" * 64), ("bytes", 1), ("elf", {})):
            with self.subTest(field=field):
                self.mutation = lambda report: report["binaries"]["nas-probe"].update({field: value})
                with self.assertRaisesRegex(ValueError, "differs from actual ELF"):
                    build_nas.build_users()

    def test_unearned_native_claim_or_wrong_gate_is_rejected(self):
        for field, value in (("native_execution", True), ("native_execution", 0), ("gate", "native")):
            with self.subTest(field=field, value=value):
                self.mutation = lambda report: report.update({field: value})
                with self.assertRaisesRegex(ValueError, "must not claim native"):
                    build_nas.build_users()

    def test_preexisting_symlink_is_rejected_before_builder_runs(self):
        self.output.mkdir(parents=True)
        victim = self.base / "unrelated"
        victim.write_bytes(b"unchanged")
        (self.output / "nas-volume.elf").symlink_to(victim)
        with patch.object(build_nas, "run_logged") as builder:
            with self.assertRaisesRegex(ValueError, "Symlink"):
                build_nas.build_users()
            builder.assert_not_called()
        self.assertEqual(victim.read_bytes(), b"unchanged")


if __name__ == "__main__":
    unittest.main()
