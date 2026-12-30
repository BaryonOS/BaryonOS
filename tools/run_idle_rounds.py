"""Trial for issue 2287, never merged: is the first tick seen under KVM, and does the start stop without the timer chip?"""
import os, subprocess, sys, re, pathlib, time
sys.path.insert(0, str(pathlib.Path(__file__).parent))
B = [a for a in sys.argv[1:]]; roms = B[B.index("--bios-rom"):]
print(next(l for l in open("/proc/cpuinfo") if l.startswith("model name")), flush=True)
os.system("sudo chmod 666 /dev/kvm; ls -l /dev/kvm")
os.environ["NOS_QEMU_ACCEL"] = "kvm"
bad = 0
for n in range(5):
    bad += subprocess.run([sys.executable, "-B", "tools/run_window_session_net.py", "--case", "default", *roms]).returncode != 0
bad += subprocess.run([sys.executable, "-B", "tools/run_session_stop.py", *roms]).returncode != 0
for n in range(4):
    bad += subprocess.run([sys.executable, "-B", "tools/run_session_stop.py", "--case", "no-clock", *roms]).returncode != 0
print("TRIAL-DONE bad", bad, flush=True)
sys.exit(1)
