"""Trial for issue 2287, never merged: the second clock under KVM, on the product and on the test image."""
import os, subprocess, sys, pathlib, json, glob
roms = sys.argv[sys.argv.index("--bios-rom"):]
print(next(l for l in open("/proc/cpuinfo") if l.startswith("model name")), flush=True)
print("host flags", [f for f in next(l for l in open("/proc/cpuinfo") if l.startswith("flags")).split() if f in ("constant_tsc", "nonstop_tsc", "arat", "x2apic", "tsc_deadline_timer")], flush=True)
os.system("sudo chmod 666 /dev/kvm; ls -l /dev/kvm")
os.environ["NOS_QEMU_ACCEL"] = "kvm"; os.environ["CARGO_NET_OFFLINE"] = "true"
py = [sys.executable, "-B", "-u"]
bad = 0
def go(*a):
    global bad
    code = subprocess.run([*py, *a]).returncode; bad += code != 0; print("RAN", a[0], a[1:3], code, flush=True)
for n in range(5): go("tools/run_second_clock.py", *roms)
go("tools/run_window_session_net.py", "--case", "default", *roms)
go("tools/run_session_stop.py", *roms)
go("tools/build.py", "--kernel-feature", "test-window-session-net-second-clock")
go("tools/run_second_clock.py", "--seconds", "300", *roms)
print("TRIAL-DONE bad", bad, flush=True)
sys.exit(1)
