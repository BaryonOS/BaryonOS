#!/usr/bin/env python3
"""Report-only release-image checks R-1..R-4 (J-70, #1209) for a built ESP and a product package.

R-1  No debug sections in the shipped kernel, loader or app binaries.
R-2  No build-host path prefixes in shipped bytes (generic patterns only; the
     report names the pattern and file, never the matched bytes).
R-3  The package carries third-party notices covering what it ships: OVMF
     (edk2 BSD-2-Clause-Patent and the OpenSSL notice) when OVMF is beside the
     image, the UI fonts (OFL-1.1, Apache-2.0 for Open Sans) and model weights.
R-4  No QEMU or SeaBIOS anywhere in the package; no OVMF inside the OS image.

Report-only by default: exit 0 with findings. `--enforce` exits 1 on any finding.
shortcut: byte-pattern scans, not ELF/PE section parsing; a section-level parser
is worth it once R-1 blocks a release (it would also catch stripped name tables).
"""
from __future__ import annotations

import argparse
import json
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath

DEBUG_MARKER = b".debug_"
# Generic build-host markers only: this file is public (owner rule, no local paths).
HOST_PATTERNS = {
    "/home/": re.compile(rb"/home/[A-Za-z0-9._-]+/"),
    "/Users/": re.compile(rb"/Users/[A-Za-z0-9._-]+/"),
    "C:\\Users\\": re.compile(rb"[A-Za-z]:\\\\?Users\\\\?"),
    "/workspace/": re.compile(rb"/workspace/"),
    "/tmp/": re.compile(rb"/tmp/[A-Za-z0-9._-]"),
    "worktree marker": re.compile(rb"/\.git/worktrees/|/worktrees?/[A-Za-z0-9._-]+/(?:src|tools|kernel)/"),
}
SEABIOS_NAMES = re.compile(r"(?:^|/)(?:bios(?:-256k)?\.bin|vgabios[^/]*\.bin|VGA\.rom)$", re.I)
QEMU_NAMES = re.compile(r"(?:^|/)qemu-(?:system-[A-Za-z0-9_]+|img)(?:\.exe)?$", re.I)
OVMF_NAMES = re.compile(r"(?:^|/)OVMF[^/]*\.fd$", re.I)
MODEL_NAMES = re.compile(r"\.(?:gguf|onnx|safetensors|tflite)$", re.I)
NOTICE_NAMES = re.compile(r"(?:^|/)THIRD-PARTY-NOTICES(?:\.txt|\.md)?$", re.I)
TEXT_SUFFIXES = (".txt", ".md", ".json", ".ps1")
BINARY_SUFFIXES = (".elf", ".efi")
# Bytes scanned per file; a larger file is reported, never silently half-scanned.
MAX_SCAN_BYTES = 256 << 20


def finding(rule: str, where: str, detail: str) -> dict:
    return {"rule": rule, "where": where, "detail": detail}


def is_binary(name: str, data: bytes) -> bool:
    return name.lower().endswith(BINARY_SUFFIXES) or data[:4] == b"\x7fELF" or data[:2] == b"MZ"


def scan_binary(name: str, data: bytes) -> list[dict]:
    found = []
    if DEBUG_MARKER in data:
        found.append(finding("R-1", name, f"{data.count(DEBUG_MARKER)} debug section name(s)"))
    for label, pattern in HOST_PATTERNS.items():
        hits = len(pattern.findall(data))
        if hits:
            found.append(finding("R-2", name, f"{hits} match(es) of build-host pattern {label!r}"))
    return found


def read_capped(stream, name: str, found: list[dict]) -> bytes:
    data = stream.read(MAX_SCAN_BYTES + 1)
    if len(data) > MAX_SCAN_BYTES:
        found.append(finding("scan", name, f"larger than {MAX_SCAN_BYTES} bytes; not scanned"))
        return b""
    return data


def check_esp(esp: Path) -> list[dict]:
    if not esp.is_dir():
        raise ValueError("--esp is not a directory")  # a mistyped path must not pass as a clean image
    found = []
    for path in sorted(p for p in esp.rglob("*") if p.is_file()):
        name = "esp/" + path.relative_to(esp).as_posix()
        with path.open("rb") as stream:
            data = read_capped(stream, name, found)
        if is_binary(name, data):
            found += scan_binary(name, data)
        if OVMF_NAMES.search(name) or (b"EDK II" in data and b"OvmfPkg" in data):
            found.append(finding("R-4", name, "OVMF firmware inside the OS image"))
    return found


def check_package(package: Path) -> list[dict]:
    found = []
    with zipfile.ZipFile(package) as archive:
        members = [info for info in archive.infolist() if not info.is_dir()]
        names = [info.filename for info in members]
        if any(PurePosixPath(n).is_absolute() or ".." in PurePosixPath(n).parts for n in names):
            raise ValueError("unsafe package member name")
        if len(set(names)) != len(names):
            raise ValueError("duplicate package member name")  # a later entry would shadow an earlier one
        texts = []
        for info in members:
            name = info.filename
            if MODEL_NAMES.search(name):
                continue  # weights only need the name, for the R-3 notice check below
            with archive.open(info) as stream:
                data = read_capped(stream, name, found)
            if NOTICE_NAMES.search(name):
                texts.append(data.decode("utf-8", "replace"))
            if QEMU_NAMES.search(name):
                found.append(finding("R-4", name, "QEMU in the package"))
            if SEABIOS_NAMES.search(name):
                found.append(finding("R-4", name, "SeaBIOS in the package"))
            elif b"SeaBIOS" in data and not name.lower().endswith(TEXT_SUFFIXES):
                found.append(finding("R-4", name, "SeaBIOS bytes in the package"))
            if is_binary(name, data):
                found += scan_binary(name, data)
        text = "\n".join(texts)
    if not any(NOTICE_NAMES.search(n) for n in names):
        found.append(finding("R-3", "package", "no THIRD-PARTY-NOTICES file"))
    required = [("UI fonts", "OFL-1.1"), ("Open Sans", "Apache-2.0")]
    if any(OVMF_NAMES.search(n) for n in names):
        required += [("OVMF beside the image", "BSD-2-Clause-Patent"), ("OVMF OpenSSL", "OpenSSL")]
    if any(MODEL_NAMES.search(n) for n in names):
        required.append(("model weights", "model licence"))
    for what, marker in required:
        if marker.casefold() not in text.casefold():
            found.append(finding("R-3", "THIRD-PARTY-NOTICES", f"{what}: no {marker} text"))
    return found


def markdown(findings: list[dict]) -> str:
    rows = ["| Rule | Where | Finding |", "|---|---|---|"]
    rows += [f"| {f['rule']} | `{f['where']}` | {f['detail']} |" for f in findings]
    counts = ", ".join(f"{rule}: {sum(f['rule'] == rule for f in findings)}" for rule in ("R-1", "R-2", "R-3", "R-4"))
    return "\n".join(rows) + "\n\n" + counts + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--esp", type=Path, help="built ESP directory (the OS image contents)")
    parser.add_argument("--package", type=Path, help="product package ZIP")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--enforce", action="store_true", help="exit 1 on any finding")
    args = parser.parse_args(argv)
    if not args.esp and not args.package:
        parser.error("give --esp, --package or both")
    findings = (check_esp(args.esp) if args.esp else []) + (check_package(args.package) if args.package else [])
    print(json.dumps(findings, indent=2) if args.json else markdown(findings), end="")
    return 1 if args.enforce and findings else 0


if __name__ == "__main__":
    sys.exit(main())
