#!/usr/bin/env python3
"""Measurement branch only, never merged: key to picture, with apps that sleep (after) or ask at every tick (before), alternating."""
import os, subprocess, sys
from pathlib import Path
print("cpu:", next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), flush=True)
env = os.environ | {"CARGO_NET_OFFLINE": "true", "PROBE_SERIAL": "/tmp/probe"}
build, code, now = Path("build"), 0, "after"
def turn_to(name):
    global now
    if name == now: return
    os.rename(build, f"../build-{now}")
    subprocess.check_call(["git", "apply", *(["-R"] if name == "before" else []), "tools/sleep.patch"])
    if Path(f"../build-{name}").exists(): os.rename(f"../build-{name}", build)
    else: subprocess.check_call([sys.executable, "-B", "tools/build.py", "--kernel-feature", "native-window-session-net"], env=env, stdout=subprocess.DEVNULL)
    now = name
for name in ("after", "before", "before", "after", "after", "before"):
    turn_to(name)
    print("RUN", name, flush=True)
    code |= subprocess.call([sys.executable, "-B", "tools/idle_minute.py", "--seconds", "1", *sys.argv[1:]], env=env)
sys.exit(code)
