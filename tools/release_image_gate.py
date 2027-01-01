#!/usr/bin/env python3
"""Report-only release-image checks R-1..R-4 (J-70, #1209) for a built ESP and a product package.

R-1  No debug sections in the shipped kernel, loader or app binaries.
R-2  No build-host path prefixes in shipped names or bytes (generic patterns only; the
     report names the pattern and file, never the matched bytes).
R-3  The package carries third-party notices covering what it ships: OVMF
     (edk2 BSD-2-Clause-Patent and the OpenSSL notice) when OVMF is beside the
     image, the UI fonts (OFL-1.1, Apache-2.0 for Open Sans) and model weights.
     shortcut: checks each licence's identifier in the notices file, not its full
     terms; the notice text itself is reviewed by Specialist J.
R-4  No QEMU or SeaBIOS anywhere in the package; no OVMF inside the OS image.
R-6  Only with --release: every UEFI program in the OS image is a loader that asks for Secure Boot,
     and none has TEST anchors.

Report-only by default: exit 0 with findings. `--enforce` exits 1 on any finding;
a missing or empty --esp always fails.
shortcut: byte-pattern scans, not ELF/PE section parsing; a section-level parser
is worth it once R-1 blocks a release (it would also catch stripped name tables).
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import itertools
import json
import lzma
import re
import sys
import zipfile
import zlib
from pathlib import Path, PurePosixPath

DEBUG_MARKER = re.compile(rb"\.z?debug_")  # .zdebug_*: GNU compressed debug sections
# Generic build-host markers only: this file is public (owner rule, no local paths).
# Every pattern has a bounded match length (255 = the usual path-component limit),
# so OVERLAP below can carry any match across a chunk boundary.
HOST_PATTERNS = {
    # The user name ends at any non-name byte ("/", NUL, quote, ...). The byte is part of the
    # match, so a name cut by a chunk boundary is never counted early; see the end sentinel.
    "/home/": re.compile(rb"/home/[A-Za-z0-9._-]{1,255}[^A-Za-z0-9._-]"),
    "/Users/": re.compile(rb"/Users/[A-Za-z0-9._-]{1,255}[^A-Za-z0-9._-]"),
    # Ends at one backslash, so a match cannot grow across a chunk boundary and be counted twice.
    "C:\\Users\\": re.compile(rb"[A-Za-z]:\\\\?Users\\"),
    "/workspace/": re.compile(rb"/workspace/"),
    "/tmp/": re.compile(rb"/tmp/[A-Za-z0-9._-]"),
    "worktree marker": re.compile(rb"/\.git/worktrees/|/worktrees?/[A-Za-z0-9._-]{1,255}/(?:src|tools|kernel)/"),
}
SEABIOS_NAMES = re.compile(r"(?:^|/)(?:bios(?:-256k)?\.bin|vgabios[^/]*\.bin|VGA\.rom)$", re.I)
# Any QEMU program (qemu-system-*, qemu-img, qemu-nbd, qemu-io, ...). Linux programs have no extension, so every
# extensionless qemu-* name counts (fail-closed); a name with another extension, such as a .md document, never does.
QEMU_NAMES = re.compile(r"(?:^|/)qemu-[A-Za-z0-9_-]+(?:\.exe)?$", re.I)
OVMF_NAMES = re.compile(r"(?:^|/)OVMF[^/]*\.fd$", re.I)
MODEL_NAMES = re.compile(r"\.(?:gguf|onnx|safetensors|tflite)$", re.I)
NOTICE_NAMES = re.compile(r"(?:^|/)THIRD-PARTY-NOTICES(?:\.txt|\.md)?$", re.I)
BINARY_SUFFIXES = (".elf", ".efi")
# QEMU_VERSION is the banner every QEMU program prints for -version; it finds a renamed QEMU binary.
QEMU_VERSION = b"QEMU emulator version"
BYTE_MARKERS = (b"SeaBIOS", b"EDK II", b"OvmfPkg", QEMU_VERSION)
CHUNK_BYTES = 8 << 20  # memory per file stays CHUNK_BYTES + OVERLAP
# The loader of a trial installation prints this at every start (issue #2398). Lower-case, as the
# scan compares.
TRIAL_MARK = b"boot:trial_installation:not_a_release"
# And its kernel this one, when it may open the disk and the TPM of a physical computer.
COMPUTER_MARK = b"boot:trial_computer:not_a_release"
# `KIND` in boot/loader/src/signed.rs. Lower-case, as the scan compares.
TEST_ANCHORS, ASKS_SECURE_BOOT = b"test:loader_anchors", b"rule:secure_boot_on"
OVERLAP = 1024  # longer than the longest possible match of any pattern or marker here
# UnicodeDecodeError: a ZIP name flagged UTF-8 that is not valid UTF-8.
READ_ERRORS = (OSError, EOFError, RuntimeError, NotImplementedError, UnicodeDecodeError, zipfile.BadZipFile, zlib.error,
               lzma.LZMAError)


def host_path(name: str) -> bool:
    # ZIP writers often strip the leading slash. Names can contain Unicode
    # account names outside the ASCII patterns used for arbitrary binary data.
    path = "/" + PurePosixPath(name.replace("\\", "/")).as_posix().lstrip("/")
    # PurePosixPath drops the trailing separator of ZIP directory records.
    if name.endswith(("/", "\\")) and not path.endswith("/"):
        path += "/"
    return bool(re.search(r"/(?:home|users|workspace|tmp|\.git/worktrees|worktrees?/[^/]+/(?:src|tools|kernel))/",
                          path, re.IGNORECASE))


def finding(rule: str, where: str, detail: str) -> dict:
    # Other rules may independently report the same private member.
    if host_path(where):
        where = "[redacted build path]"
    return {"rule": rule, "where": where, "detail": detail}


def is_binary(name: str, head: bytes) -> bool:
    return (name.lower().endswith(BINARY_SUFFIXES) or bool(MODEL_NAMES.search(name))
            or head[:4] == b"\x7fELF" or head[:2] == b"MZ")


def scan_stream(stream, markers: tuple[bytes, ...] = (), digest=None) -> tuple[bytes, dict[str, int], set[bytes]]:
    """Scan in fixed chunks: first bytes, pattern match counts, and which markers occur.

    Each buffer is the previous OVERLAP bytes plus a new chunk; a match is counted only
    when it ends past the carried-over tail, so a match is neither missed nor counted twice.
    `markers` are matched case-insensitively (pass them lower-case).
    """
    patterns = {"debug": DEBUG_MARKER, **HOST_PATTERNS}
    counts = dict.fromkeys(patterns, 0)
    seen: set[bytes] = set()
    head = tail = b""
    def blocks():
        while block := stream.read(CHUNK_BYTES):
            if digest is not None:
                digest.update(block)
            yield block

    # The final b"\n" lets a pattern that must end on a non-name byte match at end of file.
    for block in itertools.chain(blocks(), [b"\n"]):
        buffer = tail + block
        head = head or buffer[:4]
        for label, pattern in patterns.items():
            counts[label] += sum(1 for m in pattern.finditer(buffer) if m.end() > len(tail))
        seen.update(m for m in BYTE_MARKERS if m in buffer)
        if b"\0" in buffer:
            seen.add(b"\0")  # binary content, whatever the file name says
        lower = buffer.lower()
        seen.update(m for m in markers if m in lower)
        tail = buffer[-OVERLAP:]
    return head, counts, seen


def scan(name: str, opener, found: list[dict], markers: tuple[bytes, ...] = (), *, digest=None):
    """Scan one file; R-1/R-2 findings go to `found`. An unreadable file is a finding, never a skip."""
    try:
        with opener() as stream:
            head, counts, seen = scan_stream(stream, (*markers, TRIAL_MARK, COMPUTER_MARK), digest)
    except READ_ERRORS as error:
        found.append(finding("scan", name, f"could not be read ({type(error).__name__})"))
        return None
    if counts["debug"] and is_binary(name, head):
        found.append(finding("R-1", name, f"{counts['debug']} debug section name(s)"))
    if TRIAL_MARK in seen:
        found.append(finding("R-5", name, "is of a trial installation, never of a release"))
    if COMPUTER_MARK in seen:
        found.append(finding("R-5", name, "opens the disk and TPM of one physical computer, never in a release"))
    for label in HOST_PATTERNS:  # R-2 covers every shipped file, text included
        if counts[label]:
            found.append(finding("R-2", name, f"{counts[label]} match(es) of build-host pattern {label!r}"))
    return seen


def check_esp(esp: Path, *, hashes: dict[str, str] | None = None, release: bool = False) -> list[dict]:
    if not esp.is_dir():
        raise ValueError("--esp is not a directory")  # a mistyped path must not pass as a clean image
    files = sorted(p for p in esp.rglob("*") if p.is_file())
    if not files:
        raise ValueError("--esp holds no files")  # an empty image must not pass as a clean one
    found = []
    loaders = 0
    for path in files:
        name = "esp/" + path.relative_to(esp).as_posix()
        if host_path(name):
            found.append(finding("R-2", name, "build-host path in image file name"))
        digest = hashlib.sha256() if hashes is not None else None
        seen = scan(name, lambda path=path: path.open("rb"), found, (TEST_ANCHORS, ASKS_SECURE_BOOT), digest=digest)
        if hashes is not None and seen is not None:
            hashes[name.removeprefix("esp/")] = digest.hexdigest()
        # Marker bytes count only in binary content: documentation may name both strings.
        if OVMF_NAMES.search(name) or (seen and b"\0" in seen and {b"EDK II", b"OvmfPkg"} <= seen):
            found.append(finding("R-4", name, "OVMF firmware inside the OS image"))
        if release and seen and TEST_ANCHORS in seen:
            found.append(finding("R-6", name, "TEST anchors: starts without Secure Boot and trusts public keys"))
        elif release and (path.suffix.lower() == ".efi" or path.read_bytes()[:2] == b"MZ"):
            loaders += name.lower() == "esp/efi/boot/bootx64.efi"
            if not seen or ASKS_SECURE_BOOT not in seen:
                found.append(finding("R-6", name, "does not say that it asks for Secure Boot"))
    if release and not loaders and not any(f["rule"] == "R-6" for f in found):
        found.append(finding("R-6", "esp", "no loader at EFI/BOOT/BOOTX64.EFI"))
    return found


def check_account(inventory: Path, receipt: Path, hashes: dict[str, str]) -> list[dict]:
    """Bind the scanned ESP bytes to the private TEST inventory and installation receipt."""
    mismatch = [finding("scan", "account", "account inventory, installation and scanned files do not match")]
    try:
        report = json.loads(receipt.read_bytes())
        bundle = json.loads(inventory.read_bytes())
        source, medium = report["source_sha256"], report["install"]["medium_sha256"]
        if (report["passed"] is not True or report["medium"] != "usb"
                or report["kernel_feature"] != "native-window-session-net"
                or report["release_feature"] != "native-window-session-product"
                or hashes["a2.elf"] != hashes["i2.elf"]
                or not re.fullmatch("[0-9a-f]{64}", source) or not re.fullmatch("[0-9a-f]{64}", medium)
                or bundle["medium_sha256"] != medium or report["release_sha256"] != hashes["i2.elf"]):
            return mismatch
        loader = "EFI/BOOT/BOOTX64.EFI"
        roles = {"installer": "s2.elf", "release": "i2.elf", "recovery": "a2.elf"}
        if hashes.keys() != {loader, *roles.values()}:
            return mismatch
        for role, kernel in roles.items():
            image = bundle["images"][role]
            installer = role == "installer"
            expected = {
                "baryonos:source-sha256": source,
                "baryonos:loader-feature": "signed-desktop-test",
                "baryonos:kernel-feature": report["kernel_feature" if installer else "release_feature"],
                "baryonos:profile": "signed-installer" if installer else "signed-release",
            }
            properties = image["metadata"]["properties"]
            for name, value in expected.items():
                if [p["value"] for p in properties if p["name"] == name] != [value]:
                    return mismatch
            for part, file in (("kernel.elf", kernel), (loader, loader)):
                component, = (c for c in image["components"] if c["bom-ref"] == "esp:" + part)
                if component["hashes"] != [{"alg": "SHA-256", "content": hashes[file]}]:
                    return mismatch
    except (OSError, ValueError, KeyError, TypeError):
        return mismatch
    return []


def check_package(package: Path) -> list[dict]:
    """Every problem, including an unreadable ZIP or unsafe member names, is a finding."""
    found = []
    # Each requirement: (what, marker shown in the finding, accepted spellings).
    required = [("UI fonts", "OFL-1.1", ("OFL-1.1",)), ("Open Sans", "Apache-2.0", ("Apache-2.0",))]
    ovmf = [("OVMF beside the image", "BSD-2-Clause-Patent", ("BSD-2-Clause-Patent",)),
            ("OVMF OpenSSL", "OpenSSL", ("OpenSSL",))]
    model = [("model weights", "model licence", ("model licence", "model license"))]
    wanted = tuple(s.lower().encode() for _, _, spellings in required + ovmf + model for s in spellings)
    try:
        with zipfile.ZipFile(package) as archive:
            entries = archive.infolist()
            for info in entries:
                if host_path(info.filename):
                    found.append(finding("R-2", info.filename, "build-host path in package member name"))
            members = [info for info in entries if not info.is_dir()]
            names = [info.filename for info in members]
            for name in names:
                # ZIP names use "/" only; a backslash or drive letter is a Windows path that extractors may honour.
                if ("\\" in name or re.match(r"[A-Za-z]:", name) or PurePosixPath(name).is_absolute()
                        or ".." in PurePosixPath(name).parts):
                    found.append(finding("scan", name, "unsafe package member name"))
            for name in sorted(n for n, count in collections.Counter(names).items() if count > 1):
                found.append(finding("scan", name, "duplicate package member name"))  # a later entry shadows an earlier one
            has_ovmf = any(OVMF_NAMES.search(n) for n in names)
            noticed: set[bytes] = set()
            for info in members:
                name = info.filename
                notice = bool(NOTICE_NAMES.search(name))
                seen = scan(name, lambda info=info: archive.open(info), found, wanted if notice else ()) or set()
                if notice:
                    noticed |= seen
                elif b"\0" in seen and {b"EDK II", b"OvmfPkg"} <= seen:
                    has_ovmf = True  # OVMF bytes under another name still need the OVMF notices
                if QEMU_NAMES.search(name):
                    found.append(finding("R-4", name, "QEMU in the package"))
                elif b"\0" in seen and QEMU_VERSION in seen:
                    found.append(finding("R-4", name, "QEMU bytes in the package"))
                if SEABIOS_NAMES.search(name):
                    found.append(finding("R-4", name, "SeaBIOS in the package"))
                elif b"\0" in seen and b"SeaBIOS" in seen:
                    found.append(finding("R-4", name, "SeaBIOS bytes in the package"))
    except READ_ERRORS as error:
        return found + [finding("scan", "package", f"could not be read ({type(error).__name__})")]
    if not any(NOTICE_NAMES.search(n) for n in names):
        found.append(finding("R-3", "package", "no THIRD-PARTY-NOTICES file"))
    required += ovmf if has_ovmf else []
    required += model if any(MODEL_NAMES.search(n) for n in names) else []
    for what, marker, spellings in required:
        if not any(s.lower().encode() in noticed for s in spellings):
            found.append(finding("R-3", "THIRD-PARTY-NOTICES", f"{what}: no {marker} text"))
    return found


def cell(text: str) -> str:
    """One table cell: a member name may hold |, ` or line breaks."""
    return text.replace("|", "\\|").replace("`", "'").replace("\r", " ").replace("\n", " ")


def markdown(findings: list[dict]) -> str:
    rows = ["| Rule | Where | Finding |", "|---|---|---|"]
    rows += [f"| {f['rule']} | `{cell(f['where'])}` | {cell(f['detail'])} |" for f in findings]
    counts = ", ".join(f"{rule}: {sum(f['rule'] == rule for f in findings)}" for rule in ("R-1", "R-2", "R-3", "R-4", "R-6", "scan"))
    return "\n".join(rows) + "\n\n" + counts + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--esp", type=Path, help="built ESP directory (the OS image contents)")
    parser.add_argument("--release", action="store_true",
                        help="also require loaders that ask for Secure Boot, without TEST anchors (R-6)")
    parser.add_argument("--package", type=Path, help="product package ZIP")
    parser.add_argument("--account-evidence", nargs=2, type=Path, metavar=("INVENTORY", "REPORT"),
                        help="require the scanned TEST account files to match the inventory and installed USB run")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--enforce", action="store_true", help="exit 1 on any finding")
    args = parser.parse_args(argv)
    if not args.esp and not args.package:
        parser.error("give --esp, --package or both")
    if args.release and not (args.esp and args.enforce):
        parser.error("--release requires --esp and --enforce")
    if args.account_evidence and not (args.esp and args.enforce):
        parser.error("--account-evidence requires --esp and --enforce")
    hashes = {} if args.account_evidence else None
    findings = check_esp(args.esp, hashes=hashes, release=args.release) if args.esp else []
    if args.account_evidence:
        findings.extend(check_account(*args.account_evidence, hashes))
    if args.package:
        findings.extend(check_package(args.package))
    print(json.dumps(findings, indent=2) if args.json else markdown(findings), end="")
    return 1 if args.enforce and findings else 0


if __name__ == "__main__":
    sys.exit(main())
