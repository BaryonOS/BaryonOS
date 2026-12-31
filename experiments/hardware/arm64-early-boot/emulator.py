#!/usr/bin/env python3
"""Build the AArch64 early-boot image through tools/build.py and run it in the QEMU `virt`
emulator, checking the boot marker, a clean PSCI power-off, the fault/reset path and a
device-tree-dependent case. This proves the program logic only; no real hardware is
exercised, so a passing run is not hardware acceptance.

Self-checks (assert-based, exit non-zero on any failure):
  1. EL1 boot (default virt, PSCI conduit hvc): the marker prints exactly once and QEMU exits.
  2. EL2 boot (virtualization=on, PSCI conduit smc): same, proving the conduit heuristic and,
     through the fault case below, the hvc->smc reset fallback.
  3. SYSTEM_OFF (not RESET): run WITHOUT -no-reboot; a real power-off exits with one marker,
     whereas a stray SYSTEM_RESET would reboot and print the marker again (or hang).
  4. Fault path (EL1 hvc and EL2 smc): corrupt an instruction after the vectors are installed;
     the exception vectors must PSCI-reset (QEMU exits under -no-reboot) and no marker is printed.
  5. Device-tree case: a crafted -dtb whose first pl011 node is disabled at serial0's base
     (0x09000000) and whose second, enabled node is serial1 (0x09040000). Booted with serial0
     to a file and serial1 to stdout, the marker reaches stdout only if the reader parses the
     tree and skips the disabled node. Both ignoring the tree (which would use the 0x09000000
     fallback) and failing to skip the disabled node send the marker to serial0 (the file)
     instead, so this catches either defect. Host `cargo test` covers address validation and
     RAM rejection of a candidate base directly.
"""
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = pathlib.Path(os.environ.get("NOS_TARGET_DIR", str(ROOT / "target"))).resolve()
BIN = TARGET / "arm64-early-boot" / "arm64_early_boot.bin"
QEMU = "qemu-system-aarch64"
MARKER = "Baryon OS AArch64 boot: OK"
EXPECTED = MARKER + "\n"
DSB_SY = 0xD5033F9F  # `dsb sy`, emitted in _start after the exception vectors are installed

# The crafted device tree for check 5: the disabled decoy is serial0 (0x09000000, also the
# fallback) and the enabled node is serial1 (0x09040000). The marker then lands on serial1 only
# when the tree is read and the disabled node skipped; ignoring the tree or the disabled status
# both send it to serial0 instead. `virt` exposes serial1 when QEMU is given two -serial options.
TREE_DTS = """/dts-v1/;
/ {
    #address-cells = <2>;
    #size-cells = <2>;
    psci { compatible = "arm,psci-0.2"; method = "hvc"; };
    memory@40000000 { device_type = "memory"; reg = <0x0 0x40000000 0x0 0x10000000>; };
    pl011@9000000 { compatible = "arm,pl011"; reg = <0x0 0x09000000 0x0 0x1000>; status = "disabled"; };
    pl011@9040000 { compatible = "arm,pl011"; reg = <0x0 0x09040000 0x0 0x1000>; };
};
"""


def build():
    subprocess.run([sys.executable, "-B", "tools/build.py", "--aarch64"], cwd=ROOT, check=True)


def qemu(kernel, machine="virt", no_reboot=True, timeout=20):
    # -nographic with -serial stdio also tries to mux the monitor onto stdio ("cannot use stdio
    # by multiple character devices"); -monitor none frees it without changing the serial path.
    cmd = [QEMU, "-M", machine, "-cpu", "cortex-a57", "-m", "256",
           "-nographic", "-kernel", str(kernel), "-serial", "stdio", "-monitor", "none"]
    if no_reboot:
        cmd.append("-no-reboot")
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, timeout=timeout)
        return p.returncode, p.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        out = e.stdout.decode("utf-8", "replace") if e.stdout else ""
        return None, out  # None return code == did not exit within the timeout (hang/reboot loop)


def qemu_tree(kernel, dtb, s0_path, timeout=20):
    """Boot with the crafted tree: serial0 -> file, serial1 -> stdout. Returns (rc, stdout, s0)."""
    cmd = [QEMU, "-M", "virt", "-cpu", "cortex-a57", "-m", "256", "-display", "none",
           "-monitor", "none", "-kernel", str(kernel), "-dtb", str(dtb),
           "-serial", f"file:{s0_path}", "-serial", "stdio", "-no-reboot"]
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, timeout=timeout)
        rc, out = p.returncode, p.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        rc, out = None, (e.stdout.decode("utf-8", "replace") if e.stdout else "")
    s0 = pathlib.Path(s0_path)
    return rc, out, (s0.read_text(errors="replace") if s0.exists() else "")


def make_broken(tmp):
    """Write a copy of the image with the first `dsb sy` replaced by an all-zero (undefined)
    word, so the very next fetch after the vectors are installed faults into the exception
    vectors. Returns the path, or None if the instruction is not found."""
    data = bytearray(BIN.read_bytes())
    at = data.find(struct.pack("<I", DSB_SY))
    if at < 0:
        return None
    data[at:at + 4] = b"\x00\x00\x00\x00"
    out = tmp / "broken.bin"
    out.write_bytes(bytes(data))
    return out


def make_tree(tmp):
    """Compile the crafted device tree with dtc, or None if dtc is unavailable."""
    if shutil.which("dtc") is None:
        return None
    dts = tmp / "tree.dts"
    dtb = tmp / "tree.dtb"
    dts.write_text(TREE_DTS)
    subprocess.run(["dtc", "-I", "dts", "-O", "dtb", "-o", str(dtb), str(dts)],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return dtb


def report(name, ok, detail):
    print(f"[{'PASS' if ok else 'FAIL'}] {name}: {detail}", flush=True)
    return ok


def main():
    build()
    assert BIN.exists(), f"missing {BIN}; tools/build.py --aarch64 should have produced it"
    results = []

    # 1-2. Clean boot: stdout is exactly the marker line, QEMU exits via SYSTEM_OFF.
    for name, machine in (("EL1 boot (hvc)", "virt"), ("EL2 boot (smc)", "virt,virtualization=on")):
        rc, out = qemu(BIN, machine=machine)
        results.append(report(name, rc == 0 and out == EXPECTED, f"rc={rc} out={out!r}"))

    # 3. SYSTEM_OFF, not RESET: without -no-reboot a power-off still exits with one marker line;
    #    a stray SYSTEM_RESET would reboot and print the marker again (or hang).
    rc, out = qemu(BIN, machine="virt", no_reboot=False)
    results.append(report("SYSTEM_OFF not RESET", rc == 0 and out == EXPECTED,
                          f"rc={rc} out={out!r} (reset would loop)"))

    with tempfile.TemporaryDirectory() as d:
        tmp = pathlib.Path(d)

        # 4. Fault path at both ELs: corrupted image must reset via the vectors with no marker.
        broken = make_broken(tmp)
        if broken is None:
            results.append(report("fault -> reset", False, "could not locate `dsb sy` to corrupt"))
        else:
            for name, machine in (("fault->reset EL1", "virt"),
                                  ("fault->reset EL2", "virt,virtualization=on")):
                rc, out = qemu(broken, machine=machine)
                results.append(report(name, rc is not None and MARKER not in out,
                                      f"rc={rc} markers={out.count(MARKER)} (exited, no marker)"))

        # 5. Device-tree case: the marker only appears if the disabled decoy node is skipped and
        #    the enabled node is read from the tree.
        tree = make_tree(tmp)
        if tree is None:
            results.append(report("device-tree skip-disabled", False,
                                  "dtc not found; required to build the crafted -dtb"))
        else:
            rc, out, s0 = qemu_tree(BIN, tree, tmp / "serial0.txt")
            ok = rc == 0 and out == EXPECTED and MARKER not in s0
            results.append(report("device-tree skip-disabled", ok,
                                  f"rc={rc} stdout={out!r} serial0={s0!r} "
                                  "(marker on serial1 needs tree-read + disabled-skip)"))

    ok = all(results)
    print(f"{sum(results)}/{len(results)} checks passed", flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
