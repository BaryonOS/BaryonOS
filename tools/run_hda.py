#!/usr/bin/env python3
"""QEMU runner: the kernel plays sound over an emulated Intel HD Audio controller.

One case per disposable guest, with the kernel feature native-hda: the kernel plays. In the cases `service-*`
(feature test-h03-audio-hda) a process plays through call 0xC1. A test device `edu` at a place of its own tells
the kernel which case this is. Oracles independent of the report of the kernel:
- the exact serial lines after the single EBS handoff, and the exit code;
- the recording of QEMU, frame by frame: every frame of the pattern once and in order, and nothing but silence around
  it. After a fault or a power-off: the begin of the pattern, and then silence and no repeat.

Scope: QEMU only, never a physical sound card. The IOMMU is that of QEMU, so its cases show the rules of the kernel and
not those of real hardware.
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import json
import shutil
import struct
import subprocess
import time
import uuid

from common import BUILD, ROOT, environment, firmware, save_json, sha256, source_hash
from evidence_paths import qemu_report_command, report_error
from run import intel_iommu
from run_virtio_snd import (BOOT, END, FAILURES, FRAME, PATTERN_A, QEMU_SERIES, SILENT, audiodev, bounded, check_firmware_unchanged,
                            check_output_bound, fixture_machine, parse_wav, qemu_path, run_bounded, stage_firmware)

FEATURE = "native-hda"
NO_INTEL, INTEL = "ACPI:UNAVAILABLE:NO_DMAR", "ACPI:DISCOVERY:MCFG_DMAR"
FIRST_MARK = 16
# The place of the test device, as in kernel/src/m2/hda_probe.rs. Two of them: the last case of the trial with records.
MARKS = {"normal": (), "no-iommu": (), "no-device": (), "two-cards": (), "recorded": (0,), "used": (1,),
         "silent-codec": (2,), "astray": (3,), "astray-recorded": (3, 0), "stays-on": (4,), "fault": (5,),
         "power-off": (6,), "halfway": (7,), "restart": (8,), "cut-early": (9,), "service-late": (), "service-gone": (10,)}
# A process plays through call 0xC1, in a kernel of its own. It sends one period and nothing more for 200 ms, or it
# ends while more sound follows.
SERVICE = ("service-late", "service-gone")
BUILDS = dict.fromkeys(SERVICE, "test-h03-audio-hda")
CASES = tuple(MARKS)
FRAMES = 200 * 480
WHOLE = ("normal", "recorded", "used", "silent-codec", "stays-on")
# The kernel stops here in the middle of the sound: at most the 100 periods that it had sent by then.
PART = ("fault", "power-off", "restart", "halfway")
FINAL = {"power-off": "POWER:S5:WRITE", "restart": "POWER:RESET:WRITE"}
LONGEST = "HDA:LONGEST_US:"
# One instruction counts as 8 ns here, so this is 50,000 of them for one tick and says nothing about the time of real
# hardware. A wait for the card would go over it.
LIMIT_US = 400
PATTERN = b"".join(struct.pack("<I", ((number + 1) * 0x9E3779B1 & 0xFFFFFFFF) | 0x10001) for number in range(FRAMES))


def service_lines(case: str) -> list[str]:
    from run_h03_audio import IPC, RIGHT
    late = case == "service-late"
    return ["IOMMU:INTERRUPTS:CLOSED", "IOMMU:LEVELS:0000000000000003", "SND:PCM:READY", "KS-03:PASS", "M2:PASS",
            "H03:PCM:WINDOW:OK", "H03:BOOTSTRAP:PASS", RIGHT[0], "H03:PCM:RANGE_REFUSED:PASS", IPC[0],
            f"SND:LATE:{0:016x}", "SND:SERVICE:LATE" if late else "SND:SERVICE:ENDS_WITH_SOUND", "SND:EXIT:SILENT", IPC[1],
            "SND:EXIT:READY_AGAIN", *RIGHT[3:-2], "H03:PCM:SUBMIT:PASS", "H03:PCM:CLIENT_REFUSED:PASS", *IPC[-2:], "HDA:CUT"]


def expected_lines(case: str) -> list[str]:
    if case in SERVICE:
        return service_lines(case)
    lines = ["HDA:BEGIN"]
    if case == "no-device":
        return [*lines, "HDA:ABSENT"]
    if case == "no-iommu":
        return [*lines, "HDA:REFUSED:ISOLATION"]
    if case == "two-cards":
        return [*lines, f"HDA:REFUSED:{1:016x}"]
    lines += ["IOMMU:INTERRUPTS:CLOSED", "IOMMU:LEVELS:0000000000000003", "HDA:CONTAINED"]
    if case.startswith("astray"):
        return [*lines, f"HDA:ASTRAY:{'RECORDED' if case == 'astray-recorded' else 'REFUSED'}", "HDA:CLOSED"]
    if case == "cut-early":
        return [*lines, "HDA:CUT", "HDA:CLOSED"]
    lines += ["HDA:READY", "HDA:OUTPUT:LINE"]
    if case == "fault":
        return [*lines, "HDA:FAULT", "M2:FAIL:KERNEL_EXCEPTION", "HDA:CUT"]
    if case == "power-off":
        return [*lines, "HDA:POWER_OFF", "HDA:CUT"]
    if case == "restart":
        return [*lines, "HDA:RESTART", "HDA:CUT"]
    if case != "halfway":
        lines += [f"HDA:PLAYED:{200:016x}", f"HDA:STARVED:{0:016x}", f"HDA:LATE:{0:016x}"]
    return [*lines, "HDA:STOP:NOT_CONFIRMED" if case == "stays-on" else "HDA:STOPPED", "HDA:CLOSED"]


def check_serial(case: str, stdout: str, raw_exit, timed_out: bool) -> None:
    wanted = {"fault": 35, "power-off": 0, "restart": 0}.get(case, 33)
    if timed_out or raw_exit != wanted:
        raise ValueError(f"raw exit {raw_exit} (timed_out={timed_out}), expected {wanted}")
    lines = stdout.splitlines()
    if case != "fault" and any(marker in line for line in lines for marker in FAILURES):
        raise ValueError("failure marker present")
    if lines.count(BOOT[0]) != 1:
        raise ValueError("missing or repeated EBS handoff")
    lines = lines[lines.index(BOOT[0]):]
    longest = [int(line.removeprefix(LONGEST), 16) for line in lines if line.startswith(LONGEST)]
    if len(longest) != (case in (*WHOLE, "halfway")) or any(time > LIMIT_US for time in longest):
        raise ValueError(f"a tick took too long, or its time is missing: {longest}")
    lines = [line for line in lines if not line.startswith(LONGEST)]
    boot = [INTEL if line == NO_INTEL and case != "no-iommu" else line for line in BOOT]
    expected = [*boot, *expected_lines(case)]
    if case in FINAL:
        # What follows is the text of the power-off or the restart itself, up to the write that does it.
        rest = lines[len(expected):]
        if lines[:len(expected)] != expected or rest.count(FINAL[case]) != 1 or not all(
                line.startswith(FINAL[case].removesuffix("WRITE")) for line in rest):
            raise ValueError(f"unexpected lines after the handoff: {lines}")
        return
    if case not in ("fault", *SERVICE):
        expected += END
    if lines != expected:
        raise ValueError(f"unexpected lines after the handoff: {lines}")


def recording(data: bytes) -> bytes:
    """QEMU 11.2 leaves both sizes in the header at 0 when it ends with the output open; 8.2 fills them in."""
    if len(data) >= 44 and data[4:8] == data[40:44] == bytes(4):
        data = data[:4] + struct.pack("<I", len(data) - 8) + data[8:40] + struct.pack("<I", len(data) - 44) + data[44:]
    return parse_wav(data)


def check_sound(case: str, payload: bytes) -> dict:
    """Every sound that came out is the pattern from its begin, without a gap, and silence follows."""
    frames = [payload[at:at + FRAME] for at in range(0, len(payload), FRAME)]
    lead = next((at for at, frame in enumerate(frames) if frame != SILENT), len(frames))
    last = next((at for at in range(len(frames), 0, -1) if frames[at - 1] != SILENT), 0)
    heard = b"".join(frames[lead:last])
    result = {"leading_silent_frames": lead, "sound_frames": len(heard) // FRAME, "silent_frames_after": len(frames) - last}
    if case in SERVICE:
        # The sound of the process, and then of the kernel in its place for as long as the process lives.
        more = b"".join(struct.pack("<I", at | 1 << 16) for at in range(480)) if case == "service-gone" else b""
        periods = len(heard) / FRAME / 480
        if heard != (PATTERN_A[:480 * FRAME] + more * 30)[:len(heard)] or not (1 < periods < 30 if more else periods == 1):
            raise ValueError(f"not the sound of the process, or not its end: {result}")
        # QEMU records as long as the stream runs: 200 ms without new sound, or at once the end.
        if (result["silent_frames_after"] < 48 * 180) != bool(more):
            raise ValueError(f"the stream ended at another moment: {result}")
        return result
    if case not in (*WHOLE, *PART):
        if heard:
            raise ValueError("sound without a card that plays")
        return result
    if heard != PATTERN[:len(heard)]:
        at = next(at for at in range(len(heard)) if heard[at] != PATTERN[at]) // FRAME if len(heard) <= len(PATTERN) else len(PATTERN) // FRAME
        raise ValueError(f"the recording differs from the sound at frame {at}: {result}")
    if case in WHOLE and len(heard) != len(PATTERN):
        raise ValueError(f"not all of the sound came out: {result}")
    # By then 100 periods were sent. At most four still waited, and the codec of QEMU keeps up to three (1.9 to 3.1
    # measured with a timer of 1 ms). One more, because QEMU records in steps of 10 ms.
    if case in PART and not 92 * 480 <= len(heard) // FRAME <= 100 * 480:
        raise ValueError(f"the sound ended at another moment: {result}")
    return result


def qemu_arguments(case: str, qemu: str, rel: str, machine: str) -> list[str]:
    args = [qemu, "-machine", machine, "-accel", "tcg,thread=single", "-icount", "shift=3,sleep=off",
            "-cpu", "max", "-smp", "1", "-m", "512M", "-nodefaults", "-no-user-config", "-display", "none",
            "-monitor", "none", "-serial", "stdio", "-nic", "none", "-no-reboot",
            "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={rel}/OVMF_CODE.fd",
            "-drive", f"if=pflash,unit=1,format=raw,file={rel}/OVMF_VARS.fd",
            "-drive", f"if=none,id=boot,format=raw,readonly=on,file=fat:{rel}/esp",
            "-device", "virtio-blk-pci,drive=boot,bootindex=0,addr=0x3",
            "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04", *audiodev(rel)]
    if case != "no-iommu":
        args += ["-device", intel_iommu()]
    if case != "no-device":
        args += ["-device", "ich9-intel-hda,id=hda,addr=0x1b"]
        if case == "silent-codec":
            args += ["-audiodev", "none,id=nothing", "-device", "hda-output,bus=hda.0,cad=0,audiodev=nothing"]
        args += ["-device", f"hda-output,bus=hda.0,cad={int(case == 'silent-codec')},audiodev=snd0"]
    if case == "two-cards":
        args += ["-device", "intel-hda,addr=0x4"]
    for mark in MARKS[case]:
        args += ["-device", f"edu,addr={FIRST_MARK + mark:#x}"]
    return args


def run_case(case: str, timeout: int) -> dict:
    if case not in CASES or not 0 < timeout <= 240:
        raise ValueError("unknown case or invalid timeout")
    if not BUILD.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("NOS_BUILD_DIR must be inside the checkout for QEMU runs")
    qemu_path(BUILD.resolve().relative_to(ROOT.resolve()).as_posix())
    try:
        return _run_case(case, timeout)
    except Exception as error:
        report = dict(schema_version=1, case=case, kernel_feature=BUILDS.get(case, FEATURE),
                      passed=False, error=report_error(error, root=ROOT, build=BUILD))
        save_json(BUILD / f"hda-{case}-report.json", report)
        print(f"HDA {case}: failed before a complete report: {report['error']}")
        return report


def _run_case(case: str, timeout: int) -> dict:
    machine = fixture_machine()
    frozen, feature = source_hash(), BUILDS.get(case, FEATURE)
    manifest_path = BUILD / "manifest.json"
    manifest_hash = sha256(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if (manifest.get("kernel_feature") != feature or manifest.get("loader_feature") is not None
            or manifest.get("source_fingerprint_version") != 3 or manifest.get("source_sha256") != frozen):
        raise ValueError(f"build {feature} from the current source first")
    env = environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    version = subprocess.run([qemu, "--version"], env=env, capture_output=True, text=True,
                             timeout=30, check=True).stdout.strip()
    if not version.startswith(QEMU_SERIES):
        raise RuntimeError(f"fixture pinned to the QEMU series that it was tried with, found {version!r}")
    code, variables = firmware()
    run_dir = BUILD / "run" / f"hda-{case}-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(BUILD / "esp", run_dir / "esp")
    for name, key in (("esp/kernel.elf", "kernel"), ("esp/EFI/BOOT/BOOTX64.EFI", "loader")):
        if sha256(run_dir / name) != manifest[key]["sha256"]:
            raise ValueError(f"snapshotted {name} does not match the build manifest")
    firmware_hashes = stage_firmware(run_dir, code, variables)
    rel = run_dir.relative_to(ROOT).as_posix()
    args = qemu_arguments(case, qemu, rel, machine)
    started, start = datetime.now(timezone.utc).isoformat(), time.monotonic()
    rc, out, err, timed_out, stats = run_bounded(args, env, timeout=timeout)
    duration = time.monotonic() - start
    stdout, stderr = bounded(out), bounded(err)
    (run_dir / "serial.txt").write_text(stdout, encoding="utf-8")
    (run_dir / "stderr.txt").write_text(stderr, encoding="utf-8")
    report = dict(schema_version=1, case=case, kernel_feature=feature, started_utc=started,
                  duration_s=round(duration, 3), timeout_s=timeout, timed_out=timed_out, raw_qemu_exit=rc,
                  command=qemu_report_command(args), qemu_version=version, qemu_machine=machine,
                  source_fingerprint_version=3, source_sha256=frozen, manifest_sha256=manifest_hash,
                  kernel_sha256=manifest["kernel"]["sha256"], loader_sha256=manifest["loader"]["sha256"],
                  run_directory=rel, **firmware_hashes, **stats,
                  scope="Emulated sound card, never a physical one. " + (
                      "A process sends the first period" if case in SERVICE else "The kernel plays, without a process"),
                  stdout=stdout, stderr=stderr, passed=False)
    try:
        check_output_bound(out, err)
        check_firmware_unchanged(run_dir, firmware_hashes)
        check_serial(case, stdout, rc, timed_out)
        # Without a stream QEMU writes no recording.
        wav = run_dir / "out.wav"
        report["sound"] = check_sound(case, recording(wav.read_bytes()) if wav.exists() and wav.stat().st_size else b"")
        if source_hash() != frozen or sha256(manifest_path) != manifest_hash:
            raise ValueError("source or manifest changed during the run")
        report["passed"] = True
    except Exception as error:
        report["error"] = report_error(error, root=ROOT, build=BUILD)
    save_json(run_dir / "result.json", report)
    save_json(BUILD / f"hda-{case}-report.json", report)
    print(f"HDA {case}: passed={report['passed']} raw={rc} duration={duration:.1f}s {report.get('sound')} {rel}")
    if "error" in report:
        print(report["error"])
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=CASES, action="append", help=f"default: every case of the build {FEATURE}")
    parser.add_argument("--timeout", type=int, default=120)
    arguments = parser.parse_args()
    # Each case has its own directory and a guest with one processor. Three leave one of a hosted runner's four free.
    with ThreadPoolExecutor(3) as pool:
        results = list(pool.map(lambda case: run_case(case, arguments.timeout), dict.fromkeys(arguments.case or (case for case in CASES if case not in BUILDS))))
    for result in results:
        if not result["passed"]:
            print(f"HDA {result['case']} failed: {result['error']}")
    raise SystemExit(0 if all(result["passed"] for result in results) else 1)
