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
        ends = flashes.Counter({(at * 0.07, False): flashes.AREA for at in range(8)})
        changes = ends + flashes.Counter({(at * 0.07 - 0.03, True): flashes.AREA for at in range(8)})
        self.assertEqual(len(flashes.flashes_together(ends, changes)), 4)

    def test_only_a_large_change_the_other_way_starts_another_flash(self) -> None:
        ends = flashes.Counter({(0.5, False): flashes.AREA, (0.7, False): flashes.AREA})
        for at, up, size, count in ((0.6, True, flashes.AREA, 2), (0.6, True, flashes.AREA - 1, 1),
                                    (0.6, False, flashes.AREA, 1), (0.5, True, flashes.AREA, 2),
                                    (0.7, True, flashes.AREA, 2), (0.4, True, flashes.AREA, 1)):
            with self.subTest(at=at, up=up, size=size):
                changes = ends + flashes.Counter({(at, up): size})
                self.assertEqual(len(flashes.flashes_together(ends, changes)), count)

    def test_what_a_place_did_before_hides_no_flash(self) -> None:
        # Two of the four places were lit before, so for them a flash ends when they light up.
        def lit(place: int, at: int) -> bool:
            return place in (1, 3) and at < 10 or at >= 15 and (at - 15) // 6 % 4 == place and (at - 15) % 6 < 2

        frames = [(at / 30, (b"".join((b"\xff" if lit(place, at) else b"\0") * 400 for place in range(4)),) * 3)
                  for at in range(120)]
        result = flashes.judge(frames)
        self.assertEqual((result["pixels_too_often"], result["passed"]), (0, False))

    def test_a_panel_that_fades_away_in_parts_is_one_flash(self) -> None:
        # Shown twice a second; every tenth of a second another quarter of it is dark again.
        def shown(since: int) -> bytes:
            return flashes.measured(frame(WHITE, max(0.0, 1 - max(0, since - 3) / 12)))

        result = flashes.judge([(at / 30, shown(at % 15 if at else 15)) for at in range(90)])
        self.assertEqual((result["most_flashes"], result["most_flashes_anywhere"], result["passed"]), (2, 2, True))

    def test_flashes_that_overlap_and_move_count_apart(self) -> None:
        # Six a second, each in the next quarter and gone only after the next one began.
        def at_moment(at: int) -> bytes:
            row = WIDTH * 3 * (HEIGHT // 4)
            lit = {n % 4 for n in (at // 5, at // 5 - 1) if n >= 0 and at - n * 5 < 7}
            return b"P6\n%d %d\n255\n" % (WIDTH, HEIGHT) + b"".join((b"\xff" if n in lit else b"\0") * row for n in range(4))

        result = flashes.judge([(at / 30, flashes.measured(at_moment(at))) for at in range(90)])
        self.assertLessEqual(result["most_flashes"], 2)
        self.assertFalse(result["passed"])

    def test_a_screen_that_is_painted_in_strips_is_one_change(self) -> None:
        frames = [(at / 30, flashes.measured(frame(WHITE, min(1.0, at / 20)))) for at in range(60)]
        result = flashes.judge(frames)
        self.assertEqual((result["most_flashes_anywhere"], result["passed"]), (0, True))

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
