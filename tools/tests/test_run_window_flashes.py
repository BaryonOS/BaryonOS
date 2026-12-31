"""The judgement of tools/run_window_flashes.py on drawn frames. No emulator."""
import json
import os
from pathlib import Path
import tempfile
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import run_fpu  # noqa: E402
import run_window_flashes as flashes  # noqa: E402

WIDTH, HEIGHT = 640, 480
BLACK, WHITE, GREY, RED = (0, 0, 0), (255, 255, 255), (60, 60, 60), (255, 0, 0)


def frame(colour, part=1.0, behind=BLACK) -> bytes:
    """`colour` on the upper `part` of the screen."""
    rows = round(HEIGHT * part)
    pixels = bytes(colour) * (WIDTH * rows) + bytes(behind) * (WIDTH * (HEIGHT - rows))
    return b"P6\n%d %d\n255\n" % (WIDTH, HEIGHT) + pixels


def blinks(rate: float, one=WHITE, other=BLACK, part=1.0, seconds=3, photos=20) -> dict:
    """The verdict on a screen that shows `one` and `other` in turn, `rate` times a second."""
    pictures = [flashes.measured(frame(colour, part)) for colour in (one, other)]
    return flashes.judge([(at / photos, pictures[int(at / photos * rate * 2) % 2]) for at in range(seconds * photos)])


class FlashTests(unittest.TestCase):
    def test_invalid_emulator_profile_replaces_stale_success(self):
        args = ["flashes", "--theme", "dark", "--bios-rom", "unused", "--vga-rom", "unused"]
        with tempfile.TemporaryDirectory() as tmp, patch.object(run_fpu, "ROOT", Path(tmp)):
            root = Path(tmp) / "build"
            root.mkdir()
            (root / "manifest.json").write_text(json.dumps(dict(kernel_feature=flashes.FEATURE, source_sha256="test")))
            report = root / "window-flashes-dark-report.json"
            for key in ("NOS_QEMU_MACHINE", "NOS_QEMU_ACCEL"):
                report.write_text('{"passed": true}')
                profile = {"NOS_QEMU_MACHINE": "pc-q35-8.2", key: "invalid"}
                with (self.subTest(key=key), patch.object(sys, "argv", args), patch.dict(os.environ, profile),
                      patch.object(flashes, "BUILD", root), patch.object(flashes, "source_hash", return_value="test"),
                      patch.object(flashes.net, "check_esp")):
                    self.assertEqual(flashes.main(), 1)
                    result = json.loads(report.read_text())
                    self.assertFalse(result["passed"])
                    self.assertIn("machine" if key == "NOS_QEMU_MACHINE" else "NOS_QEMU_ACCEL", result["error"])
                    self.assertFalse((root / "run").exists())
                    self.assertFalse(result["scenes"])

    def test_three_flashes_in_a_second_are_allowed_and_five_are_not(self) -> None:
        for rate, most, passed in ((0.5, 0, True), (2, 2, True), (3, 3, True), (5, 5, False), (8, 8, False)):
            with self.subTest(rate=rate):
                result = blinks(rate)
                self.assertEqual(result["passed"], passed)
                self.assertLessEqual(abs(result["most_flashes"] - most), 0 if rate != 0.5 else 1)

    def test_report_distinguishes_repeated_flashes_from_a_steady_scene(self) -> None:
        self.assertEqual(blinks(0)["flash_groups_seconds"], {"luminance": [], "red": []})
        bright = blinks(5, seconds=1, photos=20)
        self.assertEqual(bright["flash_groups_seconds"]["luminance"], [0.2, 0.4, 0.6, 0.8])
        self.assertEqual(bright["flash_groups_seconds"]["red"], [])
        self.assertFalse(bright["passed"])

    def test_a_small_area_does_not_count(self) -> None:
        self.assertTrue(blinks(5, part=0.05)["passed"])
        self.assertFalse(blinks(5, part=0.08)["passed"])

    def test_a_faint_change_does_not_count_and_a_saturated_red_does(self) -> None:
        self.assertEqual(blinks(5, one=GREY)["most_flashes"], 0)
        # As bright as the grey in turn with it: only the change of the red counts.
        self.assertFalse(blinks(5, one=RED, other=(127, 127, 127))["passed"])
        # Between two bright colours nothing flashes.
        self.assertEqual(blinks(5, one=WHITE, other=(240, 240, 240))["most_flashes"], 0)

    def test_a_slow_fade_is_one_change(self) -> None:
        frames = [(at / 20, flashes.measured(frame((at * 4,) * 3))) for at in range(60)]
        result = flashes.judge(frames)
        self.assertEqual((result["most_flashes"], result["passed"]), (0, True))

    def test_flashes_that_move_from_place_to_place_count_together(self) -> None:
        def at_place(place: int) -> bytes:
            row, side = HEIGHT // 4, WIDTH * 3
            rows = [bytes(side * row)] * 4
            rows[place] = b"\xff" * (side * row)
            return b"P6\n%d %d\n255\n" % (WIDTH, HEIGHT) + b"".join(rows)

        dark, places = flashes.measured(frame(BLACK)), [flashes.measured(at_place(place)) for place in range(4)]
        for rate, passed in ((2, True), (6, False)):
            with self.subTest(rate=rate):
                step = [int(at / 30 * rate * 2) for at in range(90)]
                result = flashes.judge([(at / 30, dark if n % 2 else places[n // 2 % 4]) for at, n in enumerate(step)])
                self.assertLessEqual(result["most_flashes"], 2)
                self.assertEqual((result["pixels_too_often"], result["passed"]), (0, passed))

    def test_flashes_close_behind_each_other_are_not_all_one(self) -> None:
        # Seven hundredths apart: every second one is more than a tenth after the start.
        ends = flashes.Counter({at * 0.07: flashes.AREA for at in range(8)})
        self.assertEqual(len(flashes.flashes_together(ends)), 4)

    def test_a_screen_that_is_painted_in_strips_is_one_change(self) -> None:
        frames = [(at / 30, flashes.measured(frame(WHITE, min(1.0, at / 20)))) for at in range(60)]
        result = flashes.judge(frames)
        self.assertEqual((result["most_flashes_anywhere"], result["passed"]), (0, True))

    def test_control_work_shares_the_capture_interval_without_catch_up_bursts(self):
        class Camera:
            now = 0.0

            def advance(self, seconds):
                self.now += seconds

            def serial(self):
                self.advance(0.002)

            def frame(self):
                self.advance(0.004)
                return frame(BLACK)

        camera = Camera()

        inputs = []

        def act(now, frames):
            inputs.append(now)
            camera.advance(0.080 if len(frames) == 2 else 0.015)

        with patch.object(flashes.time, "monotonic", lambda: camera.now), \
                patch.object(flashes.time, "sleep", camera.advance):
            frames = flashes.Watched.photograph(camera, 0.25, act)

        times = [at for at, _ in frames]
        self.assertLess(times[-1], 0.25)
        self.assertEqual(len(inputs), len(times))
        self.assertAlmostEqual(times[1] - times[0], 1 / flashes.PHOTOS)
        self.assertGreaterEqual(times[2] - times[1], 0.080)
        self.assertAlmostEqual(times[3] - times[2], 1 / flashes.PHOTOS)
        # The unchanged frames still expose the delay, even when the average passes.
        result = flashes.judge(frames)
        self.assertGreaterEqual(result["frames_per_second"], flashes.FEWEST)
        self.assertEqual(result["longest_interval_ms"], 86.0)

    def test_late_wakeup_counts_against_the_idle_scene_rate(self):
        class Camera:
            now = 0.0

            def serial(self):
                pass

            def sleep(self, seconds):
                self.now += seconds
                if self.now > 1 / flashes.PHOTOS:
                    self.now += 0.1

            def frame(self):
                return frame(BLACK)

        camera = Camera()
        with patch.object(flashes.time, "monotonic", lambda: camera.now), \
                patch.object(flashes.time, "sleep", camera.sleep):
            frames = flashes.Watched.photograph(camera, 0.08)

        self.assertEqual(len(frames), 3)
        self.assertAlmostEqual(frames[-1][0], 2 / flashes.PHOTOS + 0.1)
        self.assertLess(flashes.judge(frames)["frames_per_second"], flashes.FEWEST)

    def test_input_that_runs_past_the_scene_end_still_has_a_photo(self):
        class Camera:
            now = 0.0
            colour = BLACK

            def advance(self, seconds):
                self.now += seconds

            def serial(self):
                pass

            def frame(self):
                return frame(self.colour)

            def press(self, now, frames):
                if len(frames) == 2:
                    self.colour = WHITE
                    self.advance(0.1)

        camera = Camera()
        with patch.object(flashes.time, "monotonic", lambda: camera.now), \
                patch.object(flashes.time, "sleep", camera.advance):
            frames = flashes.Watched.photograph(camera, 0.08, camera.press)

        self.assertEqual(len(frames), 3)
        self.assertEqual(frames[-1][1], flashes.measured(frame(WHITE)))
        self.assertAlmostEqual(frames[-1][0], 1 / flashes.PHOTOS + 0.1)
        self.assertLess(flashes.judge(frames)["frames_per_second"], flashes.FEWEST)

    def test_the_next_key_waits_until_the_last_one_is_seen(self) -> None:
        class Keyboard:
            sent: list = []

            def send(self, code: str) -> None:
                self.sent.append(code)

        keyboard, seen, frames = Keyboard(), [], []
        act = flashes.Watched.plays(keyboard, ("f3", "esc"), seen)
        dark, light = (flashes.measured(frame(colour)) for colour in (BLACK, WHITE))

        def show(picture, photos: int) -> bool:
            done = False
            for _ in range(photos):
                done = act(len(frames) / 30, frames)
                frames.append((len(frames) / 30, picture))
            return done

        show(dark, 60)
        self.assertEqual(keyboard.sent, ["f3"])
        show(light, 30)
        self.assertEqual(keyboard.sent, ["f3", "esc"])
        self.assertFalse(show(light, 90))
        self.assertEqual(len(seen), 1)
        self.assertTrue(show(dark, 60))
        self.assertEqual(len(seen), 2)

    def test_the_report_says_how_often_it_looked(self) -> None:
        result = blinks(2, seconds=2, photos=10)
        self.assertEqual((result["frames"], result["frames_per_second"]), (20, 10.0))
        still = flashes.judge([(at / 10, flashes.measured(frame(GREY))) for at in range(5)])
        self.assertEqual((still["changed"], still["most_flashes"], still["passed"]), (0, 0, True))


if __name__ == "__main__":
    unittest.main()
