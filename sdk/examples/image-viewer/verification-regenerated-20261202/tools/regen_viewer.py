#!/usr/bin/env python3
"""Regenerate the R22 image-viewer leaf gates inside a bwrap sandbox.

The checkout is mounted at /work, the toolchain at /opt/rustup and the cargo
home at /opt/cargo, with HOME=/nonexistent, so the raw output carries no
personal path. Usage: regen_viewer.py <checkout> <out_dir>
"""
import json
import os
import subprocess
import sys
import time

checkout, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
home = os.path.expanduser("~")
tc = "/opt/rustup/toolchains/1.90.0-x86_64-unknown-linux-gnu"
m = "sdk/examples/image-viewer/Cargo.toml"
gates = [
    ("viewer-final-tests", ["cargo", "test", "--locked", "--offline", "--manifest-path", m]),
    ("viewer-final-clippy", ["cargo", "clippy", "--locked", "--offline", "--manifest-path", m,
                             "--all-targets", "--", "-D", "warnings"]),
    ("viewer-final-fmt", ["cargo", "fmt", "--manifest-path", m, "--", "--check"]),
    ("viewer-final-target", ["cargo", "build", "--locked", "--offline", "--release", "--lib",
                             "--manifest-path", m, "--target", "x86_64-unknown-none"]),
]
sandbox = [
    "bwrap", "--unshare-all", "--die-with-parent",
    "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
    "--symlink", "usr/lib64", "/lib64", "--ro-bind", "/etc/ld.so.cache", "/etc/ld.so.cache",
    "--ro-bind", "/etc/alternatives", "/etc/alternatives",
    "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp",
    "--bind", checkout, "/work",
    "--ro-bind", os.path.join(home, ".rustup"), "/opt/rustup",
    "--bind", os.path.join(home, ".cargo"), "/opt/cargo",
    "--chdir", "/work", "--clearenv",
    "--setenv", "HOME", "/nonexistent",
    "--setenv", "PATH", f"{tc}/bin:/usr/bin",
    "--setenv", "RUSTUP_HOME", "/opt/rustup",
    "--setenv", "CARGO_HOME", "/opt/cargo",
    "--setenv", "CARGO_TARGET_DIR", "/work/target/r22-viewer",
    "--setenv", "CARGO_NET_OFFLINE", "true",
]
os.makedirs(out, exist_ok=True)
results = []
for name, cmd in gates:
    start = time.time()
    p = subprocess.run(sandbox + cmd, capture_output=True)
    dur = time.time() - start
    for ext, data in (("stdout.txt", p.stdout), ("stderr.txt", p.stderr)):
        with open(os.path.join(out, f"{name}.{ext}"), "wb") as f:
            f.write(data)
    rec = {"command": cmd, "cwd": "/work", "started_unix": start, "duration_s": dur,
           "returncode": p.returncode}
    with open(os.path.join(out, f"{name}.json"), "w") as f:
        json.dump(rec, f, indent=2)
        f.write("\n")
    results.append((name, p.returncode))
    print(name, p.returncode)
sys.exit(0 if all(rc == 0 for _, rc in results) else 1)
