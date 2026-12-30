#!/usr/bin/env python3
"""Measurement branch only, never merged: the desktop and init sleep (after) or look every tick (before)."""
import os, re, subprocess, sys
from pathlib import Path
print("cpu:", next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), flush=True)
env = os.environ | {"CARGO_NET_OFFLINE": "true"}
def show(path):
    parts = re.split(r"(?=PRB:T:)", Path(path).read_bytes().decode("ascii", "replace"))[1:]
    print("PARTS", " ".join(l[5:] for l in parts[-3].splitlines() if l.startswith("PART:")), flush=True)
    for part in (parts[-7], parts[-2]):
        print("SAMPLE", " ".join(l[4:] for l in part.splitlines() if l.startswith("PRB:")), flush=True)
code = 0
for step, name in enumerate(("after", "before", "after", "before")):
    if step:
        subprocess.check_call(["git", "apply", *(["-R"] if name == "before" else []), "tools/sleep.patch"])
        code |= subprocess.call([sys.executable, "-B", "tools/build.py", "--kernel-feature", "native-window-session-net"], env=env, stdout=subprocess.DEVNULL)
    for turn in (step // 2,):
        env["PROBE_SERIAL"] = f"/tmp/probe-{name}-{turn}"
        print("RUN", name, turn, flush=True)
        code |= subprocess.call([sys.executable, "-B", "tools/idle_minute.py", *sys.argv[1:]], env=env)
        if Path(env["PROBE_SERIAL"]).exists(): show(env["PROBE_SERIAL"])
sys.exit(code)
