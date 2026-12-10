"""FR-A05 interim: host checks of the download-portal build opt-in.

These tests never claim a guest run. The native evidence is
tools/run_download_portal.py --smoke.
"""
import os
import sys
from pathlib import Path
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_download_portal as runner


class FormatAppOptIn(unittest.TestCase):
    def test_other_profiles_are_refused_before_building(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "download-portal"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()

    def test_runner_targets_the_portal_binary(self):
        self.assertEqual(runner.ELF.name, "download-portal-app.elf")
        self.assertTrue(runner.MANIFEST.is_file())


if __name__ == "__main__":
    unittest.main()
