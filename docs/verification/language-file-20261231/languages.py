"""Pictures of four languages, and the start with a good or a damaged language file.

From the repository root, after `python3 -B tools/build.py --kernel-feature native-window-session-net`:
  python3 -B docs/verification/language-file-20261231/languages.py OUT look THEME SCALE
  python3 -B docs/verification/language-file-20261231/languages.py OUT start NAME
THEME is 1 (light) or 2 (dark), SCALE 100 or 200. For the damaged file, flip byte 12 (the
checksum of the header) of `languages.bin` before the kernel is linked.
"""
import re
import shutil
import sys
import time
import uuid
from pathlib import Path

sys.path.insert(0, "tools")
from run_window_files_projects import *  # noqa: E402,F403


class Options:
    bios_rom, vga_rom = (Path("/usr/share/seabios") / name for name in ("bios-256k.bin", "vgabios-stdvga.bin"))
    timeout = 1500


OUT, kind = Path(sys.argv[1]), sys.argv[2]
OUT.mkdir(exist_ok=True, parents=True)
root = BUILD / "run" / f"languages-{uuid.uuid4().hex}"
root.mkdir(parents=True)


def start(name, theme, scale):
    record = run_settings.encode_record(1, theme | scale << 16, None)
    image = run_settings.system_image((run_settings.SLOT_OBJECTS_SYSTEM[0], record))
    return Desktop(root / name, image, Options, Path(shutil.which("qemu-system-x86_64")), environment())


def ready(desktop):
    desktop.until("ready", lambda: b"INITMASK:00000000000000000255" in desktop.serial())
    moment = time.monotonic()
    desktop.settle()
    return moment


def picture(desktop, name):
    desktop.settle()
    (OUT / f"{name}.png").write_bytes(encode_png(desktop.last))


if kind == "look":
    theme, scale = map(int, sys.argv[3:5])
    path = ("f3", "i", "n", "s", "ret", "tab", "ret", "tab", "tab", "ret", "tab") if scale == 200 \
        else run_settings.LANGUAGE_KEYS[:-1]
    # Enter goes to the next language: Dutch is 1 further than English, Polish 18.
    for tag, count in dict(nl=1, bg=2, el=6, pl=18).items():
        with start(tag, theme, scale) as desktop:
            ready(desktop)
            desktop.keys(*path)
            for _ in range(count):
                desktop.keys("ret")
                desktop.settle()
            picture(desktop, f"{theme}{scale}-{tag}-settings")
            desktop.keys("esc")
            picture(desktop, f"{theme}{scale}-{tag}-desktop")
else:
    name = sys.argv[3]
    with start(name, 1, 100) as desktop:
        begin = time.monotonic()
        moment = ready(desktop)
        print(name, round(moment - begin, 1), round(time.monotonic() - begin, 1),
              sorted(set(re.findall(rb"LANGUAGE_FILE:FAIL:\d+", desktop.serial()))))
        picture(desktop, name)
