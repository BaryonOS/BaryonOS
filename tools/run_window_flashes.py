#!/usr/bin/env python3
"""Count how often the screen of the product image flashes (EN 301 549 and WCAG 2.3.1).

The desktop is photographed almost 30 times a second in each theme, first untouched and then while
the keyboard opens and closes search, the menu and the session page and changes windows, also with a
key that is held down and repeats. The next key waits until the screen shows what the last one did.

A flash is a rise and a fall, within a second, of the relative luminance of at least a tenth with
the darker side below 0.8. A change from or to a saturated red counts whatever the other colour is,
which is stricter than WCAG 2.2. More than three within one second fail when together they cover a
quarter of the area that WCAG names, 341 by 256 points, anywhere on the screen: in one place, or as
flashes that each cover that much but move from place to place.

The report records the selected QEMU machine and accelerator. Emulator timing can differ from a
physical display. This check covers neither app media nor testing with people.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import shutil
import time
import uuid

from build import environment, source_hash
from capture_graphics import encode_png
from common import BUILD, qemu_accel, qemu_machine, sha256
from evidence_paths import report_error
from run_fpu import private_path, publish, publish_json
import run_materiaal_cold as cold
import run_materiaal_preview as preview
from run_window_files_projects import Desktop
import run_window_session_net as net
import volume_disk as v

FEATURE = "native-window-session-net"
STEP = 8  # one measured pixel in each square of 8 by 8
AREA = 341 * 256 // 4 // (STEP * STEP)
LIMIT = 3  # flashes in one second
LINEAR = [value / 255 / 12.92 if value <= 10 else ((value / 255 + 0.055) / 1.055) ** 2.4 for value in range(256)]

# Photos in a second: enough to see fifteen flashes, five times the limit.
PHOTOS = 30
SEEN = 0.0015  # another active window in high contrast is a line and a few letters, the clock is less
FEWEST = 20  # below this ten flashes in a second could hide between the photos


def measured(frame: bytes) -> tuple[bytes, bytes, bytes]:
    """The red, green and blue of every measured pixel."""
    width, height, pixels = preview.ppm(frame)
    rows = [pixels[y * width * 3:(y + 1) * width * 3] for y in range(STEP // 2, height, STEP)]
    return tuple(b"".join(row[(STEP // 2) * 3 + channel::STEP * 3] for row in rows) for channel in range(3))


def levels(point: tuple[int, int, int]) -> tuple[float, float]:
    """Relative luminance, and whether the colour is a saturated red."""
    red, green, blue = (LINEAR[value] for value in point)
    total = red + green + blue
    saturated = total > 0 and red / total >= 0.8
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue, float(saturated)


def turns(values: list[tuple[float, float]], bright: float) -> list[tuple[float, bool]]:
    """When a value began to go the other way by a tenth, and if that is up; a flash is two of these."""
    found, low, high, direction = [], values[0][1], values[0][1], 0
    for moment, value in values[1:]:
        low, high = min(low, value), max(high, value)
        if direction <= 0 and value - low >= 0.1 and low < bright:
            found.append((moment, True))
            direction, high = 1, value
        elif direction >= 0 and high - value >= 0.1 and value < bright:
            found.append((moment, False))
            direction, low = -1, value
    return found


def most_flashes(times: list[float]) -> int:
    """Within any one second."""
    most = first = 0
    for at, moment in enumerate(times):
        while moment - times[first] > 1:
            first += 1
        most = max(most, at - first + 1)
    return most // 2


def flashes_together(ends: Counter, changes: Counter) -> list[float]:
    """When flashes ended that together cover enough; both count (moment, brighter) for each pixel.

    What ends within a tenth of a second is one. So is what ends later, as long as nothing large
    enough changed the other way since: a fade reaches one pixel after another. Of flashes that
    overlap, the last two can therefore count as one: the screen got brighter and darker once.
    """
    found, begin, area, way = [], float("-inf"), 0, Counter()
    for moment in sorted({at for at, _ in ends}):
        if moment - begin > 0.1 and (area < AREA or AREA <= sum(
                size for (at, up), size in changes.items()
                if begin <= at <= moment and up != (way[True] > way[False]))):
            begin, area, way = moment, 0, Counter()
        here = Counter({up: ends[moment, up] for up in (True, False)})
        if area < AREA <= area + here.total():
            found.append(begin)
        area += here.total()
        way += here
    return found


def judge(frames: list[tuple[float, tuple[bytes, bytes, bytes]]]) -> dict:
    """How many measured pixels flash too often, and the most flashes of any of them."""
    known: dict[tuple[int, int, int], tuple[float, float]] = {}
    changed = [frames[0]]
    changed += [frame for before, frame in zip(frames, frames[1:]) if frame[1] != before[1]]
    moments = [moment for moment, _ in changed]
    worst = too_often = 0
    ends, changes = (Counter(), Counter()), (Counter(), Counter())
    for history in zip(*(zip(*channels) for _, channels in changed)):
        if len(set(history)) == 1:
            continue
        values = [known.setdefault(point, levels(point)) for point in history]
        most = 0
        for kind, bright in ((0, 0.8), (1, float("inf"))):
            times = turns(list(zip(moments, (value[kind] for value in values))), bright)
            most = max(most, most_flashes([moment for moment, _ in times]))
            changes[kind].update(times)
            ends[kind].update(end for start, end in zip(times[::2], times[1::2]) if end[0] - start[0] <= 1)
        worst = max(worst, most)
        too_often += most > LIMIT
    # Two photos cannot tell a whole second from one that is half a photo shorter.
    groups = dict(luminance=flashes_together(ends[0], changes[0]), red=flashes_together(ends[1], changes[1]))
    anywhere = max(sum(0 <= end - start < 1 - 0.5 / PHOTOS for end in together)
                   for together in groups.values() for start in together or [0.0])
    seconds = frames[-1][0] - frames[0][0]
    return dict(frames=len(frames), changed=len(changed) - 1, seconds=round(seconds, 2),
                frames_per_second=round((len(frames) - 1) / seconds, 1) if seconds else 0.0,
                most_flashes=worst, pixels_too_often=too_often,
                flash_groups_seconds=groups, most_flashes_anywhere=anywhere,
                passed=too_often < AREA and anywhere <= LIMIT)


def differs(one: tuple[bytes, bytes, bytes], other: tuple[bytes, bytes, bytes]) -> float:
    """The share of the measured pixels that is not the same."""
    return sum(a != b for a, b in zip(zip(*one), zip(*other))) / len(one[0])


class Watched(Desktop):
    def photograph(self, seconds: float, act=None) -> list:
        """Photos for `seconds`; `act` gets the time that has passed and the photos so far."""
        frames, start = [], time.monotonic()
        while (now := time.monotonic() - start) < seconds or len(frames) < 2:
            self.serial()
            if act and act(now, frames):
                break
            taken = time.monotonic()
            frames.append((taken - start, measured(self.frame())))
            # Photos without a pause leave the virtual machine no time to draw.
            time.sleep(max(0.0, 1 / PHOTOS - (time.monotonic() - taken)))
        return frames

    def send(self, code: str) -> None:
        self.control.command("send-key", {"hold-time": 30, "keys": [
            {"type": "qcode", "data": key} for key in code.split("+")]})

    def press(self, code: str, down: bool) -> None:
        self.control.command("input-send-event", {"events": [
            {"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": code}}}]})

    def taps(self, *codes: str, every: float):
        """An `act` that sends a key each time that `every` has passed."""
        waiting = list(codes)

        def act(now: float, _frames: list) -> None:
            if waiting and now >= (len(codes) - len(waiting) + 1) * every:
                self.send(waiting.pop(0))
        return act

    def plays(self, codes: tuple[str, ...], seen: list[float]):
        """An `act` that sends the next key when the screen shows what the last one did.

        `seen` gets how long each key took. The end comes a second after the last one."""
        before, sent = None, 0.0

        def act(now: float, frames: list) -> bool:
            nonlocal before, sent
            if len(frames) < 4:
                return False
            if before is not None:
                still = all(differs(frames[-1][1], frames[at][1]) < 0.001 for at in (-2, -3, -4))
                if now - sent < 0.5 or not still or differs(before, frames[-1][1]) < SEEN:
                    return False
                seen.append(round(now - sent, 2))
                before = None
            if len(seen) < len(codes):
                before, sent = frames[-1][1], now
                self.send(codes[len(seen)])
                return False
            return now - sent > seen[-1] + 1
        return act

    def holds(self, code: str, seconds: float):
        """An `act` that keeps a key down; a keyboard sends the press again and again."""
        def act(now: float, _frames: list) -> None:
            self.press(code, now < seconds)
        return act


# What the keyboard does; one name is a key that is held down.
SCENES = (
    ("untouched", ()),
    ("search opens and closes", ("f3", "esc") * 3),
    ("the menu opens and closes", ("meta_l+a", "esc") * 3),
    ("the session page opens and closes", ("compose", "esc") * 3),
    ("windows change place", ("alt+tab",) * 6),
    ("F3 is held", "f3"),
    ("the menu key is held", "compose"),
)
# From the desktop to the choice of theme, which is the first control of Accessibility.
THEME = (*net.run_settings.MOTION_KEYS[:-2], "ret", "esc")
THEMES = ("dark", "light", "contrast")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bios-rom", type=Path, required=True)
    parser.add_argument("--vga-rom", type=Path, required=True)
    parser.add_argument("--theme", choices=THEMES, required=True, help="one run for each theme; they can run together")
    parser.add_argument("--timeout", type=int, default=600)
    args = parser.parse_args()
    manifest = json.loads(private_path(BUILD / "manifest.json", regular=True).read_text())
    if manifest.get("kernel_feature") != FEATURE or manifest.get("source_sha256") != source_hash():
        raise SystemExit(f"Build {FEATURE} from this source first")
    net.check_esp(BUILD / "esp", manifest)
    env = environment()
    qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]) or "missing")
    path = BUILD / f"window-flashes-{args.theme}-report.json"
    path.unlink(missing_ok=True)  # a failed run must not leave an older pass behind
    report = dict(schema_version=1, passed=False, feature=FEATURE, source_sha256=manifest["source_sha256"], theme=args.theme,
                  qemu_sha256=None, machine=None, acceleration=None,
                  scope=__doc__.split("\n\n", 1)[1], scenes={}, error=None)
    try:
        report["machine"] = qemu_machine()
        report["acceleration"] = qemu_accel()
        report["qemu_sha256"] = sha256(qemu)
        root = private_path(BUILD / "run" / ("window-flashes-" + uuid.uuid4().hex))
        root.mkdir(parents=True)
        v.create_image(root / "blank.img", "empty", v.VOLUME_SECTORS_V5)
        with Watched(root / "desktop", (root / "blank.img").read_bytes(), args, qemu, env) as desktop:
            desktop.until("desktop", lambda: cold.product_ready(desktop.serial(), viewer=True))
            desktop.settle()
            shown: list = []
            for theme in THEMES[:THEMES.index(args.theme) + 1]:
                if theme != THEMES[0]:
                    report["scenes"][f"to {theme}"] = judge(desktop.photograph(8, desktop.taps(*THEME, every=0.3)))
                    desktop.settle()
                picture = measured(desktop.last)
                # The name of a theme says nothing when a key was lost on the way to it.
                if any(differs(picture, other) < 0.25 for other in shown):
                    raise ValueError(f"the theme did not change: {theme}")
                shown.append(picture)
            publish(root / f"{theme}.png", encode_png(desktop.last))
            for name, keys in SCENES:
                seen: list[float] = []
                if isinstance(keys, str):
                    frames = desktop.photograph(4, desktop.holds(keys, 3))
                elif keys:
                    frames = desktop.photograph(150, desktop.plays(keys, seen))
                    if len(seen) < len(keys):
                        raise ValueError(f"key {len(seen) + 1} was not seen on the screen: {theme}: {name}")
                else:
                    frames = desktop.photograph(5)
                result = report["scenes"][f"{theme}: {name}"] = judge(frames) | dict(seconds_per_key=seen)
                if isinstance(keys, str) and not result["changed"]:
                    raise ValueError(f"nothing changed on the screen: {theme}: {name}")
                desktop.settle()
                publish(root / f"{theme} {name}.png", encode_png(desktop.last))
                desktop.keys("esc")
                desktop.settle()
        slow = [name for name, result in report["scenes"].items() if result["frames_per_second"] < FEWEST]
        if slow:
            raise ValueError(f"too few photos: {', '.join(slow)}")
        failed = [name for name, result in report["scenes"].items() if not result["passed"]]
        if failed:
            raise ValueError(f"flashes too often: {', '.join(failed)}")
        report["passed"] = True
    except (OSError, RuntimeError, ValueError) as error:
        report["error"] = report_error(error)
    publish_json(path, report)
    print(json.dumps({key: report[key] for key in ("passed", "error", "scenes")}, indent=1))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
