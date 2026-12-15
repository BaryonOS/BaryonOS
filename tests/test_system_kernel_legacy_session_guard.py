"""K1c follow-up: the legacy m2 kernel (native-smp-legacy) never compiles
kernel/src/m2/m3.rs, so a guard there cannot reject test-session-principal on
that kernel. The crate-root guard in kernel/src/main.rs must fire instead.
The same holds for native-task-grant-volume, which also compiles the session
module (A03 slice K, #536), and for every native-system-nas-probe stage
(P04 box 1). Both builds fail without the NOS_*_ELF inputs, so
the tests assert the guard message, not the exit code. Native check only; it
never boots anything."""
from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]
GUARD = "test-session-principal exists only in the current m2 kernel"
VOLUME_GUARD = "native-task-grant-volume exists only in the current m2 kernel"
# P04 box 1: every NAS stage admits its administrator through the session calls.
NAS_GUARD = "native-system-nas-probe exists only in the current m2 kernel"


@unittest.skipUnless(shutil.which("cargo"), "cargo is unavailable on this host")
class LegacySessionGuardTests(unittest.TestCase):
    def check(self, features: str) -> subprocess.CompletedProcess:
        environment = {**os.environ, "CARGO_TARGET_DIR": os.environ.get(
            "NOS_LEGACY_GUARD_TARGET", str(ROOT / "target/kernel-legacy-session-guard"))}
        command = ["cargo", "+1.100.0", "check", "--locked", "-p", "os-kernel",
                   "--target", "x86_64-unknown-none", "--features", features]
        return subprocess.run(command, cwd=ROOT, env=environment, capture_output=True, text=True,
                              check=False, timeout=1800)

    def test_keylock_requires_current_window_init_and_key_service(self):
        for other in ("native-smp-legacy", "native-hid-input-probe"):
            with self.subTest(other=other):
                result = self.check("native-window-session-keylock," + other)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("window LOCK requires the current window init and Key Service", result.stderr)

    def test_session_fixture_on_the_legacy_kernel_hits_the_guard(self):
        result = self.check("test-session-principal,native-smp-legacy")
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(GUARD, result.stderr)

    def test_the_guard_is_specific_to_the_legacy_kernel(self):
        result = self.check("test-session-principal")
        self.assertNotIn(GUARD, result.stderr)

    def test_volume_profile_on_the_legacy_kernel_hits_the_guard(self):
        result = self.check("native-task-grant-volume,native-smp-legacy")
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(VOLUME_GUARD, result.stderr)

    def test_the_volume_guard_is_specific_to_the_legacy_kernel(self):
        result = self.check("native-task-grant-volume")
        self.assertNotIn(VOLUME_GUARD, result.stderr)

    def test_nas_profile_on_the_legacy_kernel_hits_the_guard(self):
        for stage in ("native-system-nas-probe", "test-system-nas-recover",
                      "test-system-nas-admin-unbound", "test-system-nas-admin-locked",
                      "test-system-nas-recover-other-user",
                      "test-system-nas-overview", "test-system-nas-overview-unbound"):
            with self.subTest(stage=stage):
                result = self.check(f"{stage},native-smp-legacy")
                self.assertNotEqual(result.returncode, 0, result.stdout)
                self.assertIn(NAS_GUARD, result.stderr)

    def test_the_nas_guard_is_specific_to_the_legacy_kernel(self):
        result = self.check("native-system-nas-probe")
        self.assertNotIn(NAS_GUARD, result.stderr)


if __name__ == "__main__":
    unittest.main()
