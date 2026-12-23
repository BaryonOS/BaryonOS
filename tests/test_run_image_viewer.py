"""A-FMT-1: host checks of the image-viewer smoke oracle and build opt-in.

These tests exercise only the host oracle and the profile refusal; they never
claim a guest run. The native evidence is tools/run_image_viewer.py --smoke.
"""
import os
import sys
from pathlib import Path
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import build
import run_image_viewer as viewer


class ExpectedBody(unittest.TestCase):
    def test_fit_letterboxes_and_samples_nearest(self):
        # 2x1 red|green, opaque, into a 4x4 body: fit to 4x2, centred rows 1-2.
        rgba = bytes((255, 0, 0, 255, 0, 255, 0, 255))
        body = viewer.expected_body(rgba, (2, 1), (0, 0, 4, 4), (9, 9, 9))
        rows = [body[row * 12:(row + 1) * 12] for row in range(4)]
        self.assertEqual(rows[0], bytes((9, 9, 9)) * 4)
        self.assertEqual(rows[3], bytes((9, 9, 9)) * 4)
        self.assertEqual(rows[1], bytes((255, 0, 0)) * 2 + bytes((0, 255, 0)) * 2)
        self.assertEqual(rows[2], rows[1])

    def test_alpha_blends_over_background_with_rounding(self):
        transparent = viewer.expected_body(bytes((200, 100, 50, 0)), (1, 1), (0, 0, 1, 1), (32, 32, 32))
        half = viewer.expected_body(bytes((255, 0, 0, 128)), (1, 1), (0, 0, 1, 1), (0, 0, 0))
        self.assertEqual(transparent, bytes((32, 32, 32)))
        self.assertEqual(half, bytes(((255 * 128 + 127) // 255, 0, 0)))

    def test_real_fixture_oracle_covers_the_slot_body(self):
        rgba = viewer.FIXTURE.read_bytes()
        width, height = viewer.FIXTURE_SIZE
        self.assertEqual(len(rgba), width * height * 4)
        body = viewer.CALCULATOR_BODY
        oracle = viewer.expected_body(rgba, viewer.FIXTURE_SIZE, body, viewer.BACKGROUND)
        self.assertEqual(len(oracle), body[2] * body[3] * 3)
        self.assertEqual(oracle[:3], bytes(viewer.BACKGROUND))

    def test_the_turned_oracle_turns_right_and_then_mirrors_left_to_right(self):
        picture = b"".join(bytes((n, 0, 0, 255)) for n in (1, 2, 3, 4, 5, 6))  # 1 2 3 / 4 5 6
        right, mirrored = viewer.turned_and_mirrored(picture, (3, 2))
        self.assertEqual((list(right[0][::4]), right[1]), ([4, 1, 5, 2, 6, 3], (2, 3)))
        self.assertEqual((list(mirrored[0][::4]), mirrored[1]), ([1, 4, 2, 5, 3, 6], (2, 3)))

    def test_wrong_fixture_size_is_refused(self):
        with self.assertRaises(ValueError):
            viewer.expected_body(b"\0" * 3, (1, 1), (0, 0, 1, 1), (0, 0, 0))

    def test_readonly_counts_only_r_segments(self):
        elf = {"segments": [{"flags": 4, "memsz": 10}, {"flags": 5, "memsz": 99}, {"flags": 6, "memsz": 7}]}
        self.assertEqual(viewer.readonly_bytes(elf), 10)


class FormatAppOptIn(unittest.TestCase):
    def test_other_profiles_are_refused_before_building(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "image-viewer"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()

    def test_unknown_app_is_refused(self):
        with patch.dict(os.environ, {"NOS_FORMAT_APP": "spreadsheet"}), \
                patch.object(build, "source_hash", return_value="0" * 64), \
                patch.object(build, "ensure_lockfile"), \
                patch.object(build, "run_logged") as run_logged:
            with self.assertRaisesRegex(ValueError, "NOS_FORMAT_APP"):
                build.build(None, None)
            run_logged.assert_not_called()


if __name__ == "__main__":
    unittest.main()
