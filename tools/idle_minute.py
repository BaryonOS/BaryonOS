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

with r.Worked(root / "desktop", (root / "blank.img").read_bytes(), a, qemu, env) as d:
    d.until("desktop", lambda: r.cold.product_ready(d.serial(), viewer=True)); d.settle(); time.sleep(10)
    first, start, used = d.idle(), time.monotonic(), busy()
    time.sleep(a.seconds)
    used, wall = busy() - used, time.monotonic() - start
    last = d.idle()
    Path(os.environ["PROBE_SERIAL"]).write_bytes(d.serial())
ticks = last["ticks"] - first["ticks"]
each = {k: last["busy"][k] - first["busy"].get(k, 0) for k in last["busy"]}
print(json.dumps(dict(accel=os.environ.get("NOS_QEMU_ACCEL", "tcg"), host_seconds=round(used, 2), wall_seconds=round(wall, 1),
                      host_percent=round(100 * used / wall, 1), guest_ticks=ticks, busy_ticks=each,
                      guest_percent=round(100 * sum(each.values()) / ticks, 1))))
