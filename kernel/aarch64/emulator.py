#!/usr/bin/env python3
"""Runs baryon_os_aarch64.bin in the QEMU `virt` emulator and checks the boot marker plus a
clean PSCI power-off. This proves the program logic only; no real hardware is exercised, so a
passing run is not hardware acceptance.

Self-checks (assert-based, exit non-zero on any failure):
  1. EL1 boot (default virt, PSCI conduit hvc): the marker prints exactly once and QEMU exits.
  2. EL2 boot (virtualization=on, PSCI conduit smc): same, proving the conduit heuristic.
  3. SYSTEM_OFF (not RESET): run WITHOUT -no-reboot; a real power-off exits with one marker,
     whereas a stray SYSTEM_RESET would reboot and print the marker again (or hang).
  4. Fault path (EL1 hvc and EL2 smc): corrupt an instruction after the vectors are installed;
     the exception vectors must PSCI-reset (QEMU exits under -no-reboot) and no marker is printed.
"""
import pathlib
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
BIN = HERE / "baryon_os_aarch64.bin"
QEMU = "qemu-system-aarch64"
MARKER = "BaryonOS AArch64 boot: OK"
EXPECTED = MARKER + "\n"
DSB_SY = 0xD5033F9F  # `dsb sy`, emitted in _start after the exception vectors are installed


def qemu(kernel, machine="virt", no_reboot=True, timeout=20):
    # The task's literal command adds `-nographic` and `-serial stdio`; QEMU then also tries to
    # mux the monitor onto stdio ("cannot use stdio by multiple character devices"). Appending
    # `-monitor none` is the only change needed to make the literal command run; deviation noted.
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


def report(name, ok, detail):
    print(f"[{'PASS' if ok else 'FAIL'}] {name}: {detail}", flush=True)
    return ok


def main():
    assert BIN.exists(), f"missing {BIN}; run build.sh first"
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

    # 4. Fault path at both ELs: corrupted image must reset via the vectors with no marker.
    with tempfile.TemporaryDirectory() as d:
        broken = make_broken(pathlib.Path(d))
        if broken is None:
            results.append(report("fault -> reset", False, "could not locate `dsb sy` to corrupt"))
        else:
            for name, machine in (("fault->reset EL1", "virt"),
                                  ("fault->reset EL2", "virt,virtualization=on")):
                rc, out = qemu(broken, machine=machine)
                results.append(report(name, rc is not None and MARKER not in out,
                                      f"rc={rc} markers={out.count(MARKER)} (exited, no marker)"))

    ok = all(results)
    print(f"{sum(results)}/{len(results)} checks passed", flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
