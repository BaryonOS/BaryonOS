"""MPL-2.0 register freeze after the licensing transition (ADR-LICENSING-TRANSITION-20261216).

Transition commit da217b14ddb632439329f36f6b00de0d04d939ab (#1200); cut-off is its first
parent 2c53478dc7b848691790038eb6771e018308fd38. Rules agreed with Specialist J:
- MPL-2.0-FILES.txt keeps its cut-off bytes: no added, removed or changed lines;
- no file carries an MPL-2.0 SPDX header except under the exempt roots below;
- the 19 files whose header #1200 removed stay without it.
A change to any pinned value here needs a reviewed PR with Specialist J.
"""
import hashlib
from pathlib import Path
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]
REGISTER_SHA256 = "4f83233394b55c420d0e9ccfcb81ee3bffefa555ccef7eaf5399880055f96bb6"
# Split so this file does not match its own search.
HEADER = "SPDX-License-Identifier: " + "MPL-2.0"
# CONTRIBUTING.md names the licence in prose; vendored roots keep their upstream headers.
EXEMPT_FILES = {"CONTRIBUTING.md"}
EXEMPT_ROOTS = ("docs/", "plugins/token-guard/", "services/keyring/vendor/", "services/image-codec/vendor/",
                "experiments/quantum/third-party/", "services/pdf-render/vendor/")
STRIPPED_AT_TRANSITION = (
    "crates/capability-core/src/anchor_completion.rs",
    "crates/smp-lock/src/sched.rs",
    "kernel/src/m2/m3/smp_lifecycle.rs",
    "kernel/src/m2/m3/smp_recovery.rs",
    "plugins/token-guard/skills/token-guard/scripts/tokenguard.py",
    "plugins/token-guard/skills/token-guard/scripts/tokenguard_hook.py",
    "plugins/token-guard/skills/token-guard/scripts/tokenguard_mcp.py",
    "tests/test_tokenguard.py",
    "tests/test_tokenguard_hook.py",
    "tests/test_tokenguard_init.py",
    "tests/test_tokenguard_mcp.py",
    "tools/check_english_docs.py",
    "tools/gate.sh",
    "tools/package_token_guard.py",
    "tools/qemu-smoke-test.sh",
    "tools/tests/test_check_english_docs.py",
    "tools/tests/test_gs_discipline.py",
    "tools/tests/test_progress.py",
    "tools/tokenguard.py",
)


def files_with_header() -> list[str]:
    result = subprocess.run(["git", "grep", "-l", "-z", "-F", HEADER], cwd=ROOT, capture_output=True, text=True)
    if result.returncode not in (0, 1):  # 1 means no match
        raise RuntimeError(result.stderr)
    return [path for path in result.stdout.split("\0") if path]


class MplFreezeTests(unittest.TestCase):
    def test_register_keeps_its_cut_off_bytes(self):
        digest = hashlib.sha256((ROOT / "MPL-2.0-FILES.txt").read_bytes()).hexdigest()
        self.assertEqual(digest, REGISTER_SHA256, "MPL-2.0-FILES.txt is frozen; see LICENSING.md")

    def test_no_new_mpl_headers(self):
        offending = [path for path in files_with_header()
                     if path not in EXEMPT_FILES and not path.startswith(EXEMPT_ROOTS)]
        self.assertEqual(offending, [], "new files carry no MPL-2.0 header; see LICENSING.md")

    def test_headers_removed_at_the_transition_stay_removed(self):
        self.assertEqual(sorted(set(files_with_header()) & set(STRIPPED_AT_TRANSITION)), [])
        self.assertEqual(len(STRIPPED_AT_TRANSITION), 19)

    def test_files_stripped_at_the_transition_stay_tracked(self):
        # A rename would move a file out of the check above (plugins/token-guard/ is also exempt from the
        # repository-wide one), so deleting or renaming any of them must update this pinned list with J.
        tracked = subprocess.run(["git", "ls-files", "-z", "--", *STRIPPED_AT_TRANSITION], cwd=ROOT,
                                 capture_output=True, text=True, check=True).stdout.split("\0")
        self.assertEqual(sorted(set(STRIPPED_AT_TRANSITION) - set(tracked)), [])


if __name__ == "__main__":
    unittest.main()
