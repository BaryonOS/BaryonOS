#!/usr/bin/env python3
"""Processor time of the idle desktop during one minute. Run in the root of a checkout, after
`python3 -B tools/build.py --kernel-feature native-window-session-net`:
    NOS_QEMU_ACCEL=kvm python3 -B idle_minute.py --bios-rom ... --vga-rom ...
It prints the host's processor time of the emulator and the kernel's own count per process."""
import json, os, shutil, sys, time, uuid
from pathlib import Path
sys.path.insert(0, str(Path.cwd() / "tools"))
import run_idle_rounds as r

p = r.argparse.ArgumentParser(); p.add_argument("--bios-rom", type=Path, required=True)
p.add_argument("--vga-rom", type=Path, required=True); p.add_argument("--seconds", type=int, default=60)
a = p.parse_args(); a.timeout = 1500
env = r.environment(); qemu = Path(shutil.which("qemu-system-x86_64", path=env["PATH"]))
root = r.private_path(r.BUILD / "run" / ("idle-minute-" + uuid.uuid4().hex)); root.mkdir(parents=True)
r.v.create_image(root / "blank.img", "empty", r.v.VOLUME_SECTORS_V5)

def children(pid):
    out = [pid]
    for t in Path(f"/proc/{pid}/task").iterdir():
        for c in (t / "children").read_text().split(): out += children(int(c))
    return out
def busy():  # user and system time of every emulator that this script started
    total = 0
    for pid in children(os.getpid()):
        name, rest = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)
        if "qemu" in name: total += sum(map(int, rest.split()[11:13]))
    return total / os.sysconf("SC_CLK_TCK")

def changed_soon(one, other):
    return 0 if one == other else r.changed(one, other)
with r.Worked(root / "desktop", (root / "blank.img").read_bytes(), a, qemu, env) as d:
    d.until("desktop", lambda: r.cold.product_ready(d.serial(), viewer=True)); d.settle(); time.sleep(10)
    first, start, used = d.idle(), time.monotonic(), busy()
    time.sleep(a.seconds)
    used, wall = busy() - used, time.monotonic() - start
    last = d.idle()
    Path(os.environ["PROBE_SERIAL"]).write_bytes(d.serial())
    # From the key to the picture that shows it: Diagnostics in front, 80 times the next line or tab.
    for _ in range(4): d.does("next window", ("alt+tab",))
    shot, spent = d.directory / "now.ppm", []
    def look():
        d.control.command("screendump", {"filename": shot.name}); return shot.read_bytes()
    for turn in range(125):
        # The last 25 come after a rest that is long enough for the deepest sleep.
        time.sleep((0.25 if turn < 100 else 3) + (turn * 7 % 10) / 1000)
        before, begin = look(), time.monotonic()
        d.control.command("send-key", {"keys": [{"type": "qcode", "data": "tab"}], "hold-time": 20})
        while changed_soon(before, look()) < 40:
            if time.monotonic() - begin > 5: spent.append(-1); break
        else: spent.append(round(1000 * (time.monotonic() - begin), 1))
    print("RESTED", json.dumps(sorted(spent[100:])), flush=True)
    good = sorted(x for x in spent[:100] if x >= 0)
    print("RAW", json.dumps([round(x) for x in good]), flush=True)
    print("KEYS", json.dumps(dict(n=len(good), none=spent.count(-1), mean=round(sum(good)/len(good), 1),
          median=good[len(good)//2], p90=good[len(good)*9//10], worst=good[-1])), flush=True)
ticks = last["ticks"] - first["ticks"]
each = {k: last["busy"][k] - first["busy"].get(k, 0) for k in last["busy"]}
print(json.dumps(dict(accel=os.environ.get("NOS_QEMU_ACCEL", "tcg"), host_seconds=round(used, 2), wall_seconds=round(wall, 1),
                      host_percent=round(100 * used / wall, 1), guest_ticks=ticks, busy_ticks=each,
                      guest_percent=round(100 * sum(each.values()) / ticks, 1))))
