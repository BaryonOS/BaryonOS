"""FR-R02 #749 slice 1: `diag-cycle-memory` compiles only in the single-CPU
K05 supervisor case, which designates its cycle images. Elsewhere a guard must
fire: in m3.rs for other current-kernel profiles, at the crate root for the
legacy m2 kernel (it never compiles m2/m3.rs). The builds fail later without
the NOS_*_ELF inputs, so the tests assert the guard message, not the exit code.
Native check only; it never boots anything."""
from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]
LEGACY = "diag-cycle-memory exists only in the current m2 kernel"
ALLOWLIST = "diag-cycle-memory designates cycle images only in the single-CPU native-supervisor case"


@unittest.skipUnless(shutil.which("cargo"), "cargo is unavailable on this host")
class DiagCycleGuardTests(unittest.TestCase):
    def stderr(self, features: str) -> str:
        environment = {**os.environ, "CARGO_TARGET_DIR": os.environ.get(
            "NOS_CYCLE_GUARD_TARGET", str(ROOT / "target/kernel-cycle-guard"))}
        command = ["cargo", "+1.100.0", "check", "--locked", "-p", "os-kernel",
                   "--target", "x86_64-unknown-none", "--features", features]
        return subprocess.run(command, cwd=ROOT, env=environment, capture_output=True, text=True,
                              check=False, timeout=1800).stderr

    def test_the_supervisor_case_passes_both_guards(self):
        output = self.stderr("test-supervisor-cycle-memory")
        self.assertNotIn(LEGACY, output)
        self.assertNotIn(ALLOWLIST, output)

    def test_other_current_profiles_hit_the_allowlist(self):
        for features in ("diag-cycle-memory,milestone-m4", "test-supervisor-cycle-memory,native-system",
                         "test-supervisor-cycle-memory,native-smp-supervisor"):
            with self.subTest(features=features):
                self.assertIn(ALLOWLIST, self.stderr(features))

    def test_the_legacy_kernel_hits_the_crate_root_guard(self):
        self.assertIn(LEGACY, self.stderr("test-supervisor-cycle-memory,native-smp-legacy"))


if __name__ == "__main__":
    unittest.main()
