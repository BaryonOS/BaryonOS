#!/usr/bin/env python3
"""Package the NAS probe as a separately bootable, clearly labelled TEST image.

The output folder `nas-probe-TEST/` holds the inspected loader and kernel of
the `native-system-nas-probe` build, a fresh synthetic empty data disk, a
plain-English README and a hash manifest. It is meant to be added unchanged
next to the Windows QEMU desktop bundle; it is not the desktop and not a
product NAS. Packaging never boots the image: tools/test_nas.py remains the
acceptance gate.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
# Reuse the desktop packager's validated file, ESP and commit helpers.
import package_windows_qemu as bundle  # noqa: E402
from common import source_hash  # noqa: E402
import volume_disk  # noqa: E402

FEATURE = "native-system-nas-probe"
FOLDER = "nas-probe-TEST"
KIND = "nas-probe-test"
PASS_EXIT = 33
# The launch of tools/test_nas.py run_case for the normal stage, relative to
# the folder. The replay-token debugcon (port 0x4f8) and fw_cfg input are
# deliberately absent: the guest's token export then reaches no host file.
# {OVMF_CODE} and {OVMF_VARS} are firmware paths supplied by the launcher.
QEMU_ARGS = (
    "-machine", "pc-q35-8.2", "-accel", "tcg,thread=single", "-cpu", "qemu64",
    "-smp", "1", "-m", "256M", "-nodefaults", "-display", "none", "-monitor", "none",
    "-serial", "stdio", "-nic", "none", "-no-reboot",
    "-drive", "if=pflash,unit=0,format=raw,readonly=on,file={OVMF_CODE}",
    "-drive", "if=pflash,unit=1,format=raw,file={OVMF_VARS}",
    "-drive", "if=virtio,index=0,format=raw,readonly=on,file=fat:esp",
    "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
    "-drive", "if=none,id=volume,format=raw,cache=writeback,readonly=off,file=volume.img",
    "-device", "virtio-blk-pci,drive=volume,id=volblk,addr=0x5,disable-legacy=on,num-queues=1,queue-size=8",
    "-object", "rng-random,id=rng0,filename=/dev/urandom",
    "-device", "virtio-rng-pci,rng=rng0,id=rng,addr=0x6,disable-legacy=on,max-bytes=1048576,period=1000",
)
LIMITATIONS = [
    "TEST image of the NAS IPC probe (NAS-IPC-PROBE-1); not the desktop, not a product NAS, not an installer.",
    "No network peer or LAN evidence: networking is disabled and all roles exchange local IPC inside one VM.",
    "TEST keys and synthetic fixtures only; no real documents, accounts, keys or personal data.",
    "No confidentiality-at-rest claim for the data disk.",
    "QEMU only; not hardware evidence.",
    (
        "Packaging does not boot the image; a pass needs raw QEMU exit 33 and the exact NAS marker "
        "sequence that tools/test_nas.py checks."
    ),
]


def readme() -> str:
    lines = ["qemu-system-x86_64"]
    for argument in QEMU_ARGS:  # One option and its value per line.
        if argument.startswith("-"):
            lines.append(argument)
        else:
            lines[-1] += " " + argument
    command = " \\\n  ".join(lines).replace(
        "{OVMF_CODE}", "/path/to/OVMF_CODE.fd").replace("{OVMF_VARS}", "OVMF_VARS.fd")
    return f"""# NAS probe — TEST image

This folder is a **TEST image of the Baryon OS NAS probe**.
It is **not the desktop** and **not a product NAS**.
When booted, it runs one scripted self-test inside a single virtual machine:
an administrator, a NAS service, a guest and the volume service exchange
local IPC messages and write to the data disk, then the machine exits by itself.

- It uses only a disposable, empty 1 MiB data disk (`volume.empty.img`).
- It has no network: QEMU starts with `-nic none`.
- It contains no real data: only TEST keys and synthetic fixtures.
- It is not a product NAS, makes no confidentiality-at-rest claim and is not
  hardware evidence.

## Contents

| File | Purpose |
|---|---|
| `esp/EFI/BOOT/BOOTX64.EFI` | UEFI loader of the `{FEATURE}` build |
| `esp/kernel.elf` | Kernel with the NAS probe processes bound in |
| `volume.empty.img` | Empty data-disk template; never boot it directly |
| `manifest.json` | Kind, label, source commit, SHA-256 of every file, limitations |

## Running it with QEMU

Run from inside this folder with QEMU 10.2.1 or newer and x86_64 OVMF
firmware. Use a fresh writable copy of the OVMF variables template and a
fresh copy of the empty disk for every run; the self-test writes to the disk.

```sh
cp volume.empty.img volume.img
cp /path/to/OVMF_VARS.fd OVMF_VARS.fd
{command}
echo "raw exit: $?"
```

A raw exit status of **{PASS_EXIT}** means the guest reported success; the
last serial lines then end with `NAS:CASE:NORMAL:PASS` and `M1:PASS`. Any
other status, or a line containing `FAIL` or `PANIC`, is a failure.
`tools/test_nas.py` additionally checks the exact marker sequence and the
disk contents. Hosts without `/dev/urandom` (Windows) replace only the
`-object rng-random,...` argument with `-object rng-builtin,id=rng0`; that
variant has not been run for this image.

Do not attach an `isa-debugcon` device at port `0x4f8` or a `-fw_cfg` file:
those are private channels of the acceptance harness, not of this image.
Delete `volume.img` and `OVMF_VARS.fd` after the run.
"""


def validate_build(build_directory: Path, *, verify_source: bool = True) -> tuple[Path, dict]:
    build = build_directory.resolve(strict=True)
    manifest = bundle.load_json(build / "manifest.json", "build manifest")
    if (manifest.get("kernel_feature") != FEATURE
            or not isinstance(manifest.get("nas_probe"), dict) or not manifest["nas_probe"]
            or type(manifest.get("source_fingerprint_version")) is not int
            or manifest["source_fingerprint_version"] != 3
            or not isinstance(manifest.get("source_sha256"), str)
            or not bundle.HEX.fullmatch(manifest["source_sha256"])):
        raise ValueError(f"Build manifest is not a {FEATURE} build")
    if verify_source and manifest["source_sha256"] != source_hash():
        raise ValueError("Build source fingerprint differs from the current checkout")
    bundle.check_esp(build, manifest)
    return build, manifest


def write_new(path: Path, data: bytes) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as stream:
        stream.write(data)
    return bundle.file_record(path, path.name, len(data))[1]


def package(build_directory: Path, out: Path, *, verify_source: bool = True) -> dict:
    out = Path(os.path.abspath(out))
    if out.name != FOLDER:
        raise ValueError(f"Output folder must be named {FOLDER}")
    if out.is_symlink() or (out.exists() and (not out.is_dir() or any(out.iterdir()))):
        raise FileExistsError(f"Refusing to use an existing non-empty output: {out}")
    build, manifest = validate_build(build_directory, verify_source=verify_source)
    out.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=FOLDER + ".", dir=out.parent))
    try:
        files = {}
        for relative, key in (("esp/kernel.elf", "kernel"), ("esp/EFI/BOOT/BOOTX64.EFI", "loader")):
            data, record = bundle.file_record(build / relative, relative, bundle.MAX_FIRMWARE_BYTES)
            if record["sha256"] != manifest[key]["sha256"]:
                raise ValueError(f"Build artifact changed while packaging: {relative}")
            files[relative] = write_new(staging / relative, data)
        with tempfile.TemporaryDirectory(prefix="nas-probe-volume-") as temporary:
            # create_image also writes a JSON sidecar; ship only the image.
            disk = Path(temporary) / "volume.empty.img"
            volume_disk.create_image(disk, "empty")
            data = bundle.file_record(disk, "empty volume", volume_disk.IMAGE_SECTORS * volume_disk.SECTOR)[0]
        files["volume.empty.img"] = write_new(staging / "volume.empty.img", data)
        files["README.md"] = write_new(staging / "README.md", readme().encode())
        if verify_source and source_hash() != manifest["source_sha256"]:
            raise ValueError("Source changed while packaging")
        result = {
            "schema_version": 1,
            "kind": KIND,
            "label": "TEST",
            "scope": (f"Own x86_64 UEFI kernel; {FEATURE}; one scripted local NAS IPC self-test "
                      "on a fresh disposable empty data disk, then exit through isa-debug-exit; "
                      "network disabled; read-only ESP exposed via fat:esp."),
            "source_commit": bundle.git_commit(),
            "source_fingerprint_version": manifest["source_fingerprint_version"],
            "source_sha256": manifest["source_sha256"],
            "kernel_feature": FEATURE,
            "loader_feature": manifest.get("loader_feature"),
            "qemu": {"minimum_version": "10.2.1", "pass_exit": PASS_EXIT,
                     "per_run_copies": {"volume.img": "volume.empty.img",
                                        "{OVMF_VARS}": "the OVMF variables template"},
                     "args": list(QEMU_ARGS)},
            "files": files,
            "limitations": LIMITATIONS,
        }
        write_new(staging / "manifest.json", (json.dumps(result, indent=2, sort_keys=True) + "\n").encode())
        staging.chmod(0o755)
        if out.exists():
            out.rmdir()  # Empty, checked above.
        os.rename(staging, out)
    except BaseException:
        shutil.rmtree(staging, ignore_errors=True)
        raise
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--build-dir", type=Path, required=True,
                        help="NAS probe build directory (NOS_BUILD_DIR, inside the checkout)")
    parser.add_argument("--out", type=Path, required=True, help=f"new or empty folder named {FOLDER}")
    parser.add_argument("--build", action="store_true",
                        help=f"first build {FEATURE} into --build-dir with tools/build.py")
    args = parser.parse_args()
    try:
        if args.build:
            env = dict(os.environ, NOS_BUILD_DIR=str(args.build_dir.resolve()))
            subprocess.run([sys.executable, "-B", str(ROOT / "tools/build.py"), "--kernel-feature", FEATURE],
                           cwd=ROOT, env=env, check=True)
        result = package(args.build_dir, args.out)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f"package_test_image: {error}", file=sys.stderr)
        return 1
    print(json.dumps({"out": str(Path(os.path.abspath(args.out))), "files": result["files"]}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
