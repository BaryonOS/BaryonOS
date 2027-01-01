#!/usr/bin/env python3
"""Build the AArch64 early-boot image (the crate builds itself; tools/build.py is untouched)
and run it in the QEMU `virt` emulator, checking the boot marker, a clean PSCI power-off, the
fault/reset path and two device-tree-dependent cases. This proves the program logic only; no
real hardware is exercised, so a passing run is not hardware acceptance.

Self-checks (assert-based, exit non-zero on any failure):
  1. EL1 boot (default virt, PSCI conduit hvc): the marker prints exactly once and QEMU exits.
  2. EL2 boot (virtualization=on, PSCI conduit smc): same, proving the conduit heuristic and,
     through the fault case below, the hvc->smc reset fallback.
  3. SYSTEM_OFF (not RESET): run WITHOUT -no-reboot; a real power-off exits with one marker,
     whereas a stray SYSTEM_RESET would reboot and print the marker again (or hang).
  4. Fault path (EL1 hvc and EL2 smc): corrupt an instruction after the vectors are installed;
     the exception vectors must PSCI-reset (QEMU exits under -no-reboot) and no marker is printed.
  5. Device-tree skip-disabled case: a crafted -dtb whose first pl011 node is disabled at
     serial0's base (0x09000000) and whose second, enabled node is serial1 (0x09040000). Booted
     with serial0 to a file and serial1 to stdout, the marker reaches stdout only if the reader
     parses the tree and skips the disabled node; failing to skip it sends the marker to serial0
     (the file) instead. The second `virt` PL011 (serial1) exists only in QEMU >= 9.1.0, so on an
     older QEMU this one case is skipped with an explicit message and the rest still run.
  6. No-serial-node case: a crafted -dtb with RAM but no pl011 node at all. With no fallback the
     reader finds no usable UART, so the program must write no marker and stop via SYSTEM_OFF.
     Run without -no-reboot: a clean power-off exits with empty output, whereas a wrong write or
     a crash-and-reset would print the marker or loop. Host `cargo test` covers address
     validation and the None result of discovery directly.
  7. Screen case: a crafted -dtb with a simple-framebuffer in reserved RAM. The memory is read
     back after the power-off: exactly the visible pixels changed, with the expected picture.
  8. The same framebuffer without its reservation is ordinary RAM: nothing may be drawn.
"""
import json
import os
import pathlib
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TARGET = pathlib.Path(os.environ.get("NOS_TARGET_DIR", str(ROOT / "target"))).resolve()
BIN = TARGET / "arm64-early-boot" / "arm64_early_boot.bin"
QEMU = "qemu-system-aarch64"
RUST = "1.101.0"
TRIPLE = "aarch64-unknown-none-softfloat"
MARKER = "Baryon OS AArch64 boot: OK"
EXPECTED = MARKER + "\n"
DSB_SY = 0xD5033F9F  # `dsb sy`, emitted in _start after the exception vectors are installed

# First QEMU release exposing a second NonSecure `virt` PL011 (serial1 at 0x09040000) under a
# second -serial option: commit e7100972 "hw/arm/virt: allow creation of a second NonSecure
# UART", which shipped in 9.1.0 (not in 9.0.x). Check 5 needs it; older QEMU has only serial0.
SECOND_UART_QEMU = (9, 1, 0)

# The crafted device tree for check 5: the disabled decoy is serial0 (0x09000000) and the enabled
# node is serial1 (0x09040000). The marker lands on serial1 only when the tree is read and the
# disabled node skipped; failing to skip it sends the marker to serial0 instead. `virt` exposes
# serial1 when QEMU (>= 9.1.0) is given two -serial options.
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

# The crafted device tree for check 6: RAM but no pl011 node, so the reader finds no UART and,
# with no fallback, must stop silently (no marker, clean SYSTEM_OFF).
NO_UART_DTS = """/dts-v1/;
/ {
    #address-cells = <2>;
    #size-cells = <2>;
    psci { compatible = "arm,psci-0.2"; method = "hvc"; };
    memory@40000000 { device_type = "memory"; reg = <0x0 0x40000000 0x0 0x10000000>; };
};
"""

# The crafted tree for checks 7 and 8. The stride is wider than the picture, so a write into the
# gap after each row shows. RESERVED is dropped for check 8.
FB, FB_W, FB_H, FB_STRIDE = 0x4C000000, 640, 480, 2624
RESERVED = f"""    reserved-memory {{
        #address-cells = <2>; #size-cells = <2>; ranges;
        picture@4c000000 {{ reg = <0x0 {FB:#x} 0x0 0x200000>; no-map; }};
    }};
"""
SCREEN_DTS = NO_UART_DTS.replace("\n};\n", f"""
{RESERVED}    chosen {{
        #address-cells = <2>; #size-cells = <2>;
        framebuffer@4c000000 {{
        compatible = "simple-framebuffer"; reg = <0x0 {FB:#x} 0x0 0x200000>;
        width = <{FB_W}>; height = <{FB_H}>; stride = <{FB_STRIDE}>; format = "a8r8g8b8";
        }};
    }};
}};
""")


def build():
    """Build the standalone crate itself (tools/build.py is a shared, fingerprinted file and must
    stay untouched). rustup's precompiled core for the extra target is fetched once over the
    network, then the build runs offline; llvm-objcopy flattens the ELF to the flat .bin."""
    if "RUSTFLAGS" in os.environ or "CARGO_ENCODED_RUSTFLAGS" in os.environ:
        sys.exit("refusing to build: RUSTFLAGS/CARGO_ENCODED_RUSTFLAGS is set, which makes cargo "
                 "ignore the crate's .cargo/config.toml link args; unset it and retry")
    out = BIN.parent
    installed = subprocess.run(["rustup", "target", "list", "--toolchain", RUST, "--installed"],
                               stdout=subprocess.PIPE, text=True, check=True).stdout.split()
    if TRIPLE not in installed:
        subprocess.run(["rustup", "target", "add", "--toolchain", RUST, TRIPLE], check=True)
    # Run from the crate dir so cargo reads its .cargo/config.toml (the -Tlink.ld link arg).
    subprocess.run(["cargo", f"+{RUST}", "build", "--release", "--locked", "--offline",
                    "--target", TRIPLE, "--target-dir", str(out)], cwd=HERE, check=True)
    elf = out / TRIPLE / "release" / "arm64_early_boot"
    subprocess.run(["llvm-objcopy", "-O", "binary", str(elf), str(BIN)], check=True)


def qemu_version():
    """(major, minor, patch) of qemu-system-aarch64, or None when it cannot be parsed."""
    out = subprocess.run([QEMU, "--version"], stdout=subprocess.PIPE, text=True, check=True).stdout
    m = re.search(r"version (\d+)\.(\d+)\.(\d+)", out)
    return tuple(int(g) for g in m.groups()) if m else None


def qemu(kernel, machine="virt", no_reboot=True, timeout=20, dtb=None):
    # -nographic with -serial stdio also tries to mux the monitor onto stdio ("cannot use stdio
    # by multiple character devices"); -monitor none frees it without changing the serial path.
    # -nic none: the virt machine otherwise adds a default virtio-net whose option ROM
    # (efi-virtio.rom) is absent on minimal QEMU installs (e.g. the CI runner's); no network is used.
    cmd = [QEMU, "-M", machine, "-cpu", "cortex-a57", "-m", "256", "-nic", "none",
           "-nographic", "-kernel", str(kernel), "-serial", "stdio", "-monitor", "none"]
    if dtb:
        cmd += ["-dtb", str(dtb)]
    if no_reboot:
        cmd.append("-no-reboot")
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                           timeout=timeout)  # stderr stays in the log, out of the compared text
        return p.returncode, p.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        out = e.stdout.decode("utf-8", "replace") if e.stdout else ""
        return None, out  # None return code == did not exit within the timeout (hang/reboot loop)


def qemu_tree(kernel, dtb, s0_path, timeout=20):
    """Boot with the crafted tree: serial0 -> file, serial1 -> stdout. Returns (rc, stdout, s0)."""
    cmd = [QEMU, "-M", "virt", "-cpu", "cortex-a57", "-m", "256", "-nic", "none", "-display", "none",
           "-monitor", "none", "-kernel", str(kernel), "-dtb", str(dtb),
           "-serial", f"file:{s0_path}", "-serial", "stdio", "-no-reboot"]
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                           timeout=timeout)
        rc, out = p.returncode, p.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as e:
        rc, out = None, (e.stdout.decode("utf-8", "replace") if e.stdout else "")
    s0 = pathlib.Path(s0_path)
    return rc, out, (s0.read_text(errors="replace") if s0.exists() else "")


def qemu_screen(tmp, dtb, kernel=BIN, timeout=20, machine="virt", mapped=None):
    """Boot until the guest powers off, then return the framebuffer with a 4 KiB margin each side.
    `mapped` collects what the guest's own translation makes of a few addresses."""
    sock, dump = tmp / "qmp", tmp / "pixels"
    cmd = [QEMU, "-M", machine, "-cpu", "cortex-a57", "-m", "256", "-nic", "none", "-display", "none",
           "-serial", "none", "-monitor", "none", "-kernel", str(kernel), "-dtb", str(dtb),
           "-no-reboot", "-no-shutdown", "-S", "-qmp", f"unix:{sock},server=on,wait=off"]
    process = subprocess.Popen(cmd, stdin=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + timeout
        while not sock.exists():
            if process.poll() is not None or time.monotonic() > deadline:
                raise RuntimeError("QEMU did not start")
            time.sleep(0.05)
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(timeout)
            connection.connect(str(sock))
            stream = connection.makefile("rw")
            stream.readline()  # greeting
            reasons = []

            def ask(command, **arguments):
                stream.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
                stream.flush()
                while True:
                    line = stream.readline()
                    if not line:
                        raise RuntimeError("QEMU closed the connection")
                    reply = json.loads(line)
                    if reply.get("event") == "SHUTDOWN":
                        reasons.append(reply["data"]["reason"])
                    if "error" in reply:
                        raise RuntimeError(reply["error"])
                    if "return" in reply:
                        return reply["return"]

            ask("qmp_capabilities")
            ask("cont")  # started paused, so the shutdown event cannot be missed
            # The status alone is also "shutdown" after a reset under -no-reboot.
            while ask("query-status")["status"] != "shutdown" or not reasons:
                if time.monotonic() > deadline:
                    raise RuntimeError("no power-off")
                time.sleep(0.05)
            if reasons != ["guest-shutdown"]:
                raise RuntimeError(f"not a power-off: {reasons}")
            for address in mapped or ():
                mapped[address] = ask("human-monitor-command", **{"command-line": f"gva2gpa {address:#x}"}).strip()
            ask("pmemsave", val=FB - 4096, size=FB_STRIDE * FB_H + 8192, filename=str(dump))
        return dump.read_bytes()
    finally:
        process.kill()
        process.wait()


def expected_picture():
    ground, line = (struct.pack("<I", colour) for colour in (0xFF090B12, 0xFFD7DCE3))
    gap = bytes(FB_STRIDE - FB_W * 4)
    third = FB_W // 3
    plain = ground * FB_W + gap
    lit = ground * third + line * third + ground * (FB_W - 2 * third) + gap
    rows = [lit if FB_H // 2 <= y < FB_H // 2 + 8 else plain for y in range(FB_H)]
    return bytes(4096) + b"".join(rows) + bytes(4096)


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


def compile_dts(tmp, text, name):
    """Compile a crafted device tree with dtc, or None if dtc is unavailable."""
    if shutil.which("dtc") is None:
        return None
    dts = tmp / f"{name}.dts"
    dtb = tmp / f"{name}.dtb"
    dts.write_text(text)
    subprocess.run(["dtc", "-I", "dts", "-O", "dtb", "-o", str(dtb), str(dts)],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return dtb


def report(name, ok, detail):
    print(f"[{'PASS' if ok else 'FAIL'}] {name}: {detail}", flush=True)
    return ok


def main():
    build()
    assert BIN.exists(), f"missing {BIN}; the crate build should have produced it"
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
                results.append(report(name, rc == 0 and MARKER not in out,
                                      f"rc={rc} markers={out.count(MARKER)} (clean exit, no marker)"))

        # 5. Device-tree skip-disabled: the marker only appears if the disabled decoy node is
        #    skipped and the enabled node is read from the tree. This needs the second `virt`
        #    PL011 (serial1), which exists only in QEMU >= 9.1.0; on an older QEMU skip ONLY this
        #    case with an explicit reason (a version limit, never a reader fault) and run the rest.
        ver = qemu_version()
        if ver is not None and ver < SECOND_UART_QEMU:
            need = ".".join(map(str, SECOND_UART_QEMU))
            found = ".".join(map(str, ver))
            print(f"[SKIP] device-tree skip-disabled: needs QEMU >= {need} for the second virt "
                  f"PL011 (serial1); found {found} -- skipping (version limitation, not a reader "
                  "fault)", flush=True)
        else:
            tree = compile_dts(tmp, TREE_DTS, "tree")
            if tree is None:
                results.append(report("device-tree skip-disabled", False,
                                      "dtc not found; required to build the crafted -dtb"))
            else:
                rc, out, s0 = qemu_tree(BIN, tree, tmp / "serial0.txt")
                ok = rc == 0 and out == EXPECTED and MARKER not in s0
                results.append(report("device-tree skip-disabled", ok,
                                      f"rc={rc} stdout={out!r} serial0={s0!r} "
                                      "(marker on serial1 needs tree-read + disabled-skip)"))

        # 6. No-serial-node: a tree with RAM but no pl011. With no fallback the reader finds no
        #    UART, so the program must write nothing and power off cleanly. Run WITHOUT -no-reboot
        #    so a clean SYSTEM_OFF gives empty output, whereas a wrong write prints the marker and
        #    a crash-and-reset would loop (timeout) -- "no marker" alone would not prove a stop.
        no_uart = compile_dts(tmp, NO_UART_DTS, "no-uart")
        if no_uart is None:
            results.append(report("no-uart -> silent stop", False,
                                  "dtc not found; required to build the crafted -dtb"))
        else:
            rc, out = qemu(BIN, machine="virt", no_reboot=False, dtb=no_uart)
            ok = rc == 0 and out == ""
            results.append(report("no-uart -> silent stop", ok,
                                  f"rc={rc} out={out!r} (no marker, clean SYSTEM_OFF)"))

        # A reset must not count as the power-off that checks 7 and 8 wait for.
        tree = compile_dts(tmp, SCREEN_DTS, "screen")
        if broken and tree:
            try:
                qemu_screen(tmp, tree, kernel=broken)
                results.append(report("screen: reset is refused", False, "a reset passed"))
            except (RuntimeError, OSError) as error:
                results.append(report("screen: reset is refused", "guest-reset" in str(error), str(error)))

        # The picture is drawn through a map of the program and the picture only: with translation
        # off every address would answer with itself. The same at EL1 and EL2.
        last = FB + FB_STRIDE * FB_H - 1
        for name, machine in (("EL1", "virt"), ("EL2", "virt,virtualization=on")):
            tree = compile_dts(tmp, SCREEN_DTS, "screen")
            if tree is None:
                results.append(report(f"screen: mapped {name}", False, "dtc not found"))
                continue
            (tmp / "qmp").unlink(missing_ok=True)
            inside, outside = (FB, last), (FB - 1, (last | 4095) + 1, 0x0900_0000)
            mapped = dict.fromkeys(inside + outside)
            try:
                got = qemu_screen(tmp, tree, machine=machine, mapped=mapped)
                ok = (got == expected_picture() and all(mapped[a] == f"gpa: {a:#x}" for a in inside)
                      and all(mapped[a] == "Unmapped" for a in outside))
                results.append(report(f"screen: mapped {name}", ok, str(mapped)))
            except (RuntimeError, OSError) as error:
                results.append(report(f"screen: mapped {name}", False, str(error)))

        # 7-8. Screen: the exact picture in a reserved buffer, and no write at all without it.
        for name, text, want in (
                ("screen: exact picture", SCREEN_DTS, expected_picture()),
                ("screen: unreserved memory untouched", SCREEN_DTS.replace(RESERVED, ""),
                 bytes(FB_STRIDE * FB_H + 8192))):
            tree = compile_dts(tmp, text, "screen")
            if tree is None:
                results.append(report(name, False, "dtc not found; required to build the crafted -dtb"))
                continue
            (tmp / "qmp").unlink(missing_ok=True)
            try:
                got = qemu_screen(tmp, tree)
                results.append(report(name, got == want, f"{len(got)} bytes compared"))
            except (RuntimeError, OSError) as error:
                results.append(report(name, False, str(error)))

    ok = all(results)
    print(f"{sum(results)}/{len(results)} checks passed", flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
