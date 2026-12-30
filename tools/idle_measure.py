#!/usr/bin/env python3
"""Measurement branch only, never merged: idle desktop with KVM, before and after part 1 of #1896."""
import os, re, shutil, subprocess, sys
from pathlib import Path
print("cpu:", next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), flush=True)
env = os.environ | {"CARGO_NET_OFFLINE": "true"}
def show(path):
    data = Path(path).read_bytes().decode("ascii", "replace")
    parts = re.split(r"(?=PRB:T:)", data)[1:]
    for line in data.splitlines():
        if line.startswith("PRL:"): print("LAP", line, flush=True)
    for part in (parts[-7], parts[-2]) if len(parts) > 7 else parts[-2:]:
        print("SAMPLE", " ".join(l[4:] for l in part.splitlines() if l.startswith("PRB:")), flush=True)
code = 0
for name in ("after",):
    if name == "before":
        shutil.copy("tools/wait-main.rs.txt", "kernel/src/m2/m3/wait.rs")
        code |= subprocess.call([sys.executable, "-B", "tools/build.py", "--kernel-feature", "native-window-session-net"], env=env, stdout=subprocess.DEVNULL)
    for turn in range(2):
        env["PROBE_SERIAL"] = f"/tmp/probe-{name}-{turn}"
        print("RUN", name, turn, flush=True)
        code |= subprocess.call([sys.executable, "-B", "tools/idle_minute.py", *sys.argv[1:]], env=env)
        if Path(env["PROBE_SERIAL"]).exists(): show(env["PROBE_SERIAL"])
subprocess.check_call(["git", "checkout", "-q", "kernel/src/m2/m3/wait.rs"])
for extra in ():
    result = subprocess.run([sys.executable, "-B", "tools/run_ipc_wait.py", *extra], env=env, stdout=subprocess.DEVNULL)
    print("IPC_WAIT", extra, "exit", result.returncode, flush=True); code |= result.returncode
sys.exit(code)
