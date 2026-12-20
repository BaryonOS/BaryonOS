#!/usr/bin/env python3
"""Run and validate the L01 S1 artifact-window profile (`native-ai-artifact`).

`--load` runs the R3c sub-feature `native-ai-artifact-load` instead: the same sequence plus
the ring-3 fill syscalls 0xA4/0xA5, which the base profile keeps reserved (-2).
`--weights` runs the R4c profile `native-ai-artifact-weights`: a kernel-filled synthetic
weight artifact of 65,535 pages from the separately accounted weight pool in a 1,536 MiB guest.

ADR-L01-ARTIFACT-MAP-20261127, design `docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md`
section 5 (native tests 7-16) and the contract rows 0xA0-0xA3. This runner is the
single source of the synthetic artifact length and of its reference digest (a host
SHA-256 of the public pattern, the pinned descriptor the kernel compares byte for
byte). The ring-3 verifier hashes what it reads itself (GOLF L01 R3a); the runner
recomputes both generations' digests from the exact bytes the kernel fills and
requires the verifier's reported digests to equal them.
"""
from __future__ import annotations

import functools
import hashlib
from pathlib import Path
import re
import shutil
import struct
import uuid

from common import ROOT, BUILD, environment, qemu_machine, regular_files_below, save_json, sha256, source_hash, without_acpi_diagnostics
from build_users import inspect_user
from evidence_paths import build_reference, report_error
from run import AI_MEMORY_MIB, guest_record, run_guest
from run_fpu import FORBIDDEN, check_guest_run, load_json, private_path, publish_json

FEATURE = "native-ai-artifact"
LOAD_FEATURE = "native-ai-artifact-load"
WEIGHTS_FEATURE = "native-ai-artifact-weights"
PAGE = 4096
PAGES = 3072
LENGTH = (PAGES - 1) * PAGE + 8
TABLES = 1 + -(-PAGES // 512)
FLIP_WORD = LENGTH // 8 - 1  # generation 1: bit 0 of this word flipped (kernel FLIP_WORD)
BASE = 0x8000_0000
READ_CHUNK = 65536
READ_CALLS = -(-LENGTH // READ_CHUNK) + 1
ARTIFACT_FIRST_SECTOR = 4
SECTOR_BYTES = 512
ARTIFACT_SECTORS = -(-LENGTH // SECTOR_BYTES)
ARTIFACT_IMAGE_SECTORS = ARTIFACT_FIRST_SECTOR + ARTIFACT_SECTORS
ARTIFACT_READS = -(-LENGTH // 128)
USER_QUOTA = 2048
BOOT = ("BOOT:EBS_OK", "KERNEL:ENTRY", "BOOTINFO:OK", "KS-01:PASS", "KS-02:PASS", "KS-03:PASS", "M2:PASS")
END = ("AIART:CLEANUP:PASS", "AIART:PASS", "M1:PASS")
# R3c 2b (B, C), load profile only: the never-sealed generation 3 and its refusals, three fill aborts
# (B F7) and the ring-3 refill of generation 6. Unique load-only markers; `expected_lines` orders them.
FILLING = ["AIART:FILLING_CREATED:PASS", "AIART:FILL_ARGUMENTS_REFUSED:PASS", "AIART:FILL_SOURCES_REFUSED:PASS",
           "AIART:FILLING_NOT_READABLE:PASS", "AIART:FILL_HANDLE_NOT_DELEGABLE:PASS",
           "AIART:FILL_HANDLE_FOREIGN_REFUSED:PASS", "AIART:FILL_EXIT_ABORTED:PASS", "AIART:FILL_FAULT_ABORTED:PASS",
           "AIART:FILL_CLOSE_ABORTED:PASS", "AIART:FILLER_SLOT_REUSE_GRANTED:PASS", "AIART:READ_ALL_REFILLED:PASS",
           "AIART:RING3_FILLED_VERIFIED_MAPPED:PASS"]
SCOPE = ("Opt-in native-ai-artifact TEST profile (L01 S1, R3a): a kernel-filled 3,072-page synthetic artifact "
         "(no model bytes) sealed, read by a named system verifier through artifact_read and hashed in ring 3 "
         "with sha2 0.10.9 (force-soft; FIPS 180-4 known answers checked natively); the verifier's own digest "
         "is compared with a build-time host SHA-256 reference (generation 1 carries one flipped bit and is "
         "rejected, generation 2 verifies; the verifier is trusted, design 4.4 V2), and mapped read-only/NX "
         "at PDPT entry 2 into a named system holder; refusals, faults, unlink on exit/fault, slot reuse and "
         "frame recovery are checked. Evidence limits: QEMU TCG qemu64, one CPU, 256 MiB; no physical "
         "hardware, SMP, sleep/wake, performance, real-model or inference claim.")
LOAD_SCOPE = ("Opt-in native-ai-artifact-load TEST profile (L01 S1, R3a-R3c): a 3,072-page synthetic artifact "
              "(no model bytes); generations 1 and 2 come from the kernel test fill and are checked as in the base profile. A named "
              "system filler holds the single ARTIFACT_FILL grant of generations 3 to 6: malformed, foreign and "
              "delegated fills are refused on generation 3; generations 3 to 5 are each aborted after one accepted "
              "chunk by filler exit, fault and handle close, released and zeroed, with no resumed fill; generation "
              "6 is filled in ring 3 through artifact_write, sealed with artifact_seal, read and hashed by the "
              "verifier entry relaunched into the filler's slot (sha2 0.10.9, force-soft), verified against the "
              "build-time host SHA-256 reference and mapped read-only/NX into the holder. Evidence limits: QEMU TCG "
              "qemu64, one CPU, 256 MiB; no physical hardware, SMP, sleep/wake, performance, real-model or "
              "inference claim.")


def pattern(i: int) -> int:
    """Public synthetic content: little-endian word i (mirrors the kernel and the probe)."""
    return ((i * 0x9E3779B97F4A7C15) & 0xFFFF_FFFF_FFFF_FFFF) ^ 0xA5A5_5A5A_C3C3_3C3C


def artifact_bytes(length: int = LENGTH, flip_word: int | None = None) -> bytes:
    if length % 8:
        raise ValueError("Artifact length must be a whole number of words")
    return struct.pack(f"<{length // 8}Q", *(pattern(i) ^ (i == flip_word) for i in range(length // 8)))


def reference_digest(length: int = LENGTH) -> str:
    return hashlib.sha256(artifact_bytes(length)).hexdigest()


def create_artifact_disk(path: Path) -> dict:
    """Place the public TEST artifact in one bounded extent of a new raw image."""
    data = artifact_bytes()
    padding = (-len(data)) % SECTOR_BYTES
    with path.open("xb") as disk:
        disk.write(bytes(ARTIFACT_FIRST_SECTOR * SECTOR_BYTES))
        disk.write(data)
        disk.write(bytes(padding))
    return {"path": str(path), "sha256": sha256(path), "artifact_sha256": hashlib.sha256(data).hexdigest(),
            "first_sector": ARTIFACT_FIRST_SECTOR, "sector_count": ARTIFACT_SECTORS,
            "capacity_sectors": ARTIFACT_IMAGE_SECTORS, "bytes": path.stat().st_size}


def generation_digests() -> tuple[str, str]:
    """Host SHA-256 of the exact bytes the kernel fills: (generation 1, generation 2)."""
    first = hashlib.sha256(artifact_bytes(flip_word=FLIP_WORD)).hexdigest()
    second = hashlib.sha256(artifact_bytes()).hexdigest()
    if second != reference_digest() or first == second:
        raise ValueError("Generation digests must be reference (2) and differ (1)")
    return first, second


# R4c weight-pool profile (kernel `ai_artifact_weights.rs`): a kernel-filled synthetic weight artifact of
# 65,535 pages with an 8-byte last page, the largest the verifier probe's READALL bound (4,096 calls of
# 64 KiB) reads in one pass. It mirrors the kernel constants; the pinned model needs 241,235 pages.
WEIGHT_PAGES = 65_535
WEIGHT_LENGTH = (WEIGHT_PAGES - 1) * PAGE + 8


WEIGHT_TABLES = 1 + -(-WEIGHT_PAGES // 512)
WEIGHT_READ_CALLS = -(-WEIGHT_LENGTH // READ_CHUNK) + 1
WEIGHTS_SCOPE = ("Opt-in native-ai-artifact-weights TEST profile (L01 R4c): a separately accounted weight pool is "
                 "admitted from the firmware map above the general pool; the kernel fills a synthetic 65,535-page "
                 "artifact (no model bytes) through it; generation 1 carries one flipped bit, is read and hashed "
                 "in ring 3, rejected and never mapped; generation 2 verifies against the build-time host SHA-256 "
                 "reference, maps read-only/NX into the holder, is scanned including the zero tail, unmapped, "
                 "released, zeroed and returned to the pool. The zero proof (every word read back) is reported by the kernel itself. Evidence limits: QEMU TCG qemu64, one CPU, 1,536 MiB; "
                 "no physical hardware, SMP, sleep/wake, performance, real-model or inference claim.")


@functools.cache
def weights_digest(length: int = WEIGHT_LENGTH, flip_word: int | None = None) -> str:
    """Host SHA-256 of the synthetic pattern over `length` bytes, streamed in 1 MiB chunks."""
    if length % 8:
        raise ValueError("Artifact length must be a whole number of words")
    digest, words, step = hashlib.sha256(), length // 8, 1 << 17
    for start in range(0, words, step):
        end = min(start + step, words)
        digest.update(struct.pack(f"<{end - start}Q", *(pattern(i) ^ (i == flip_word) for i in range(start, end))))
    return digest.hexdigest()


def weights_digests() -> tuple[str, str]:
    """(generation 1, generation 2) of the weights profile: kernel FLIP is the last word."""
    return weights_digest(flip_word=WEIGHT_LENGTH // 8 - 1), weights_digest()


def build_users(weights: bool = False) -> tuple[dict, dict]:
    """Shared builder hook: kernel ELF/digest environment and inspected probe report."""
    from build_users import build_users as build_probe
    probe = private_path(build_probe("artifact").resolve(), regular=True)
    digest = reference_digest()
    report = {"probe_elf": inspect_user(probe), "probe_sha256": sha256(probe),
              "length": LENGTH, "pages": PAGES, "reference_digest": digest}
    env = {"NOS_AI_ARTIFACT_ELF": str(probe), "NOS_AI_ARTIFACT_SHA256": digest}
    if weights:
        env["NOS_AI_WEIGHTS_SHA256"] = report["weights_reference_digest"] = weights_digest()
        report.update(weights_length=WEIGHT_LENGTH, weights_pages=WEIGHT_PAGES)
    return env, report


def number(value: int) -> str:
    return f"{value:020d}"


def expected_lines(digest: str, flipped: str, load: bool = False) -> list[str]:
    """The exact serial sequence after M2:PASS; '#' marks a checked free number."""
    def created(generation: int) -> list[str]:
        return [f"AIART:GENERATION:{number(generation)}", f"AIART:PAGES:{number(PAGES)}",
                f"AIART:TABLES:{number(TABLES)}", f"AIART:LENGTH:{number(LENGTH)}", "AIART:FILL_SEAL:PASS"]

    def released(generation: int) -> list[str]:
        return [f"AIART:RELEASED_GENERATION:{number(generation)}", f"AIART:ZERO_PAGES:{number(PAGES)}"]

    def fault(code: int, cr2: int) -> list[str]:
        return [f"AIART:FAULT:VECTOR:{number(14)}", f"AIART:FAULT:CODE:{number(code)}",
                f"AIART:FAULT:CR2:{number(cr2)}"]

    def abort(cause: str) -> str:
        return f"AIART:FILL_ABORT:CAUSE={cause}:FILLED:{number(64)}"

    def load_tail(digest: str) -> list[str]:
        """R3c 2b, load only: generation 3 refusals, the F7 aborts (3-5) and the ring-3 refill (6)."""
        return [*FILLING[:6], abort("EXIT"), *released(3), FILLING[6], abort("FAULT"), *fault(4, BASE),
                *released(4), FILLING[7], abort("CLOSE"), *released(5), FILLING[8],
                # The block-backed fill runs before the seal, which prints created(6).
                "AIART:BLOCK_RIGHTS_AND_RANGE:PASS", "AIART:BLOCK_WRITE_FLUSH_DENIED:PASS",
                f"AIART:BLOCK_READS:{number(ARTIFACT_READS)}", *created(6), FILLING[9],
                FILLING[10], "AIART:VERIFIED:PASS", f"AIART:VERIFIER_DIGEST:{digest}", f"AIART:LINK:LINKS:{number(1)}",
                FILLING[11], f"AIART:UNMAP:LINKS:{number(0)}", *released(6)]

    link, unlink_exit, unlink_fault = (f"AIART:LINK:LINKS:{number(1)}", f"AIART:UNLINK:CAUSE=EXIT:LINKS:{number(0)}",
                                       f"AIART:UNLINK:CAUSE=FAULT:LINKS:{number(0)}")
    return [
        "AIART:BUDGET_PLUS_ONE:PASS", *created(1), "AIART:APP_GRANT_REFUSED:PASS",
        "AIART:DUAL_RIGHT_REFUSED:PASS", f"AIART:DIGEST:REFERENCE:{digest}", "AIART:MANIFEST:PASS",
        "AIART:KAT:PASS", "AIART:MAP_BEFORE_VERIFIED_REFUSED:PASS", "AIART:READ_PLAN_REFUSED_BEFORE_COPY:PASS",
        "AIART:WINDOW_POINTERS_REFUSED:PASS", f"AIART:READ_PLAN_PAGES:{number(17)}", "AIART:READ_ALL_GEN1:PASS",
        f"AIART:VERIFIER_DIGEST:{flipped}", "AIART:MISMATCH_REJECTED:PASS", *released(1), "AIART:REUSE_WHILE_STALE_REFUSED:PASS",
        "AIART:REVOKED_HANDLE_REFUSED:PASS", *created(2), "AIART:GENERATION_2_CREATED:PASS",
        f"AIART:READ_CALLS:{number(READ_CALLS)}", "AIART:READ_ALL_GEN2:PASS", "AIART:VERIFIED:PASS",
        f"AIART:VERIFIER_DIGEST:{digest}", link, "AIART:HOLDER_PRIVATE_FRAMES:#", f"AIART:SCANNED_WORDS:{number(LENGTH // 8)}",
        "AIART:MAPPED_PATTERN_AND_ZERO_TAIL:PASS", "AIART:WINDOW_BUFFERS_REFUSED:PASS",
        "AIART:RIGHTS_DISTINCT:PASS", *(["AIART:FILL_REFUSED_WITHOUT_RIGHT:PASS"] if load else []),
        "AIART:RESERVED_ENOSYS:PASS", *fault(4, BASE), "AIART:PEER_DENIED:PASS",
        unlink_exit, "AIART:EXIT_WHILE_LINKED:PASS",
        link, unlink_fault, *fault(7, BASE + 0x123), "AIART:WRITE_FAULTS:PASS",
        link, unlink_fault, *fault(21, BASE), "AIART:EXEC_FAULTS:PASS",
        link, f"AIART:UNMAP:LINKS:{number(0)}", *fault(4, BASE + 8), "AIART:UNMAP_FLUSHED:PASS",
        link, f"AIART:UNLINK:CAUSE=CLOSE:LINKS:{number(0)}", *fault(4, BASE),
        "AIART:CLOSE_WHILE_LINKED_UNLINKS:PASS",
        "AIART:STALE_HANDLE_AFTER_SLOT_REUSE:PASS", *released(2), *(load_tail(digest) if load else []),
        f"AIART:LIFETIMES:{number(19 if load else 11)}", f"AIART:FAULTS:{number(6 if load else 5)}",
        f"AIART:UNLINKS:{number(6 if load else 5)}", f"AIART:RELEASES:{number(6 if load else 2)}", "AIART:FREE_FRAMES:#", *END,
    ]


def weights_lines(digest: str, flipped: str) -> list[str]:
    """Exact serial sequence of `ai_artifact_weights.rs` after M2:PASS; '#' marks a checked free number."""
    w = "AIART:WEIGHTS:"

    def created(generation: int) -> list[str]:
        return [f"{w}FILL_CYCLES:#", f"{w}GENERATION:{number(generation)}", f"{w}PAGES:{number(WEIGHT_PAGES)}",
                f"{w}TABLES:{number(WEIGHT_TABLES)}", f"{w}LENGTH:{number(WEIGHT_LENGTH)}", "AIART:WEIGHTS_FILL_SEAL:PASS"]

    def read(digest: str, verified: bool) -> list[str]:
        # The unchanged verify handler prints VERIFIED before the profile reports the digest (native preview).
        return [f"{w}READ_CALLS:{number(WEIGHT_READ_CALLS)}", f"{w}READ_CYCLES:#",
                *(["AIART:VERIFIED:PASS"] if verified else []), f"{w}VERIFIER_DIGEST:{digest}"]

    def released(generation: int) -> list[str]:
        return [f"{w}RELEASED_GENERATION:{number(generation)}", f"{w}ZERO_PAGES:{number(WEIGHT_PAGES)}"]

    return [
        f"{w}KERNEL_END:#", f"{w}GENERAL_FREE:#", f"{w}ADMITTED:#", f"{w}HIGHEST:#",
        f"{w}QUOTA:{number(WEIGHT_PAGES)}", f"{w}ADMIT_CYCLES:#", f"{w}RESERVE_CYCLES:#",
        f"{w}DIGEST:REFERENCE:{digest}", "AIART:WEIGHTS_MANIFEST:PASS",
        *created(1), "AIART:WEIGHTS_MAP_UNVERIFIED_REFUSED:PASS", *read(flipped, False),
        "AIART:WEIGHTS_REJECTED_NOT_MAPPED:PASS", *released(1),
        f"{w}RESERVE_CYCLES:#", "AIART:WEIGHTS_GENERATION_2_CREATED:PASS", *created(2), *read(digest, True),
        f"AIART:LINK:LINKS:{number(1)}", "AIART:WEIGHTS_VERIFIED_MAPPED:PASS", f"AIART:UNMAP:LINKS:{number(0)}",
        *released(2), f"{w}RELEASES:{number(2)}", f"{w}POOL_FREE:#", "AIART:FREE_FRAMES:#",
        "AIART:WEIGHTS:CLEANUP:PASS", "AIART:WEIGHTS:PASS", "M1:PASS",
    ]


def validate_sequence(stdout: str, digest: str, flipped: str, load: bool = False, weights: bool = False) -> dict:
    """Strict serial parser: exact order, exact values, nothing extra."""
    if not isinstance(stdout, str) or len(stdout) > 128 * 1024 or any(word in stdout for word in FORBIDDEN):
        raise ValueError("Malformed or failed native serial output")
    if not all(re.fullmatch(r"[0-9a-f]{64}", value) for value in (digest, flipped)) or flipped == digest:
        raise ValueError("Malformed reference or generation 1 digest")
    lines = without_acpi_diagnostics(stdout).splitlines()
    if lines.count(BOOT[0]) != 1:
        raise ValueError("Missing or repeated EBS handoff")
    start = lines.index(BOOT[0])
    if any(re.search(r"(?:BOOT:|BOOTINFO:|KERNEL:|KS-|M[0-9]+:|AIART:)", line) for line in lines[:start]):
        raise ValueError("Unexpected marker before EBS")
    observed = lines[start:]
    expected = list(BOOT) + (weights_lines(digest, flipped) if weights else expected_lines(digest, flipped, load))
    if len(observed) != len(expected):
        raise ValueError(f"Expected {len(expected)} native lines after EBS, observed {len(observed)}")
    free = {}
    for line, want in zip(observed, expected):
        if want.endswith(":#"):
            label = want[:-1]
            match = re.fullmatch(re.escape(label) + r"([0-9]{20})", line)
            if not match:
                raise ValueError(f"Malformed numeric field {label}")
            free[label] = int(match.group(1))
        elif line != want:
            raise ValueError(f"Missing, reordered or unexpected marker (expected {want})")
    if weights:
        admitted, pool_free = free["AIART:WEIGHTS:ADMITTED:"], free["AIART:WEIGHTS:POOL_FREE:"]
        if admitted < WEIGHT_PAGES or pool_free != admitted or free["AIART:FREE_FRAMES:"] == 0:
            raise ValueError("Weight pool short, not fully returned, or no free general frames")
        return {"weights_admitted": admitted, "weights_pool_free_after_cleanup": pool_free,
                "weights_highest_frame": free["AIART:WEIGHTS:HIGHEST:"],
                "free_frames_after_cleanup": free["AIART:FREE_FRAMES:"], "artifact_bytes": WEIGHT_LENGTH,
                "artifact_pages": WEIGHT_PAGES, "read_calls": WEIGHT_READ_CALLS}
    private = free["AIART:HOLDER_PRIVATE_FRAMES:"]
    frames = free["AIART:FREE_FRAMES:"]
    if not 0 < private < USER_QUOTA or frames == 0:
        raise ValueError("Private frames not below USER_QUOTA or no free frames")
    return {"holder_private_frames": private, "free_frames_after_cleanup": frames,
            "artifact_bytes": LENGTH, "artifact_pages": PAGES, "read_calls": READ_CALLS}


def validate_build(build: Path, frozen: str, feature: str = FEATURE) -> dict:
    private_path(build)
    manifest = load_json(private_path(build / "manifest.json", regular=True))
    if (manifest.get("kernel_feature") != feature or manifest.get("loader_feature") is not None
            or manifest.get("source_fingerprint_version") != 3 or manifest.get("source_sha256") != frozen
            or manifest.get("sdk_runtime") is not False or manifest.get("document_session") is not False):
        raise ValueError(f"Build the {feature} profile on the current source first")
    probe = private_path(build / "users/artifact_probe.elf", regular=True)
    report = manifest.get("ai_artifact")
    flipped, digest = generation_digests()
    if feature == WEIGHTS_FEATURE:
        flipped, digest = weights_digests()
        if (not isinstance(report, dict) or report.get("weights_reference_digest") != digest
                or report.get("weights_length") != WEIGHT_LENGTH or report.get("weights_pages") != WEIGHT_PAGES):
            raise ValueError("Unbound, stale or malformed weights build report")
    if (not isinstance(report, dict) or report.get("probe_sha256") != sha256(probe)
            or report.get("probe_elf") != inspect_user(probe) or report.get("length") != LENGTH
            or report.get("pages") != PAGES or report.get("reference_digest") != reference_digest()):
        raise ValueError("Unbound, stale or malformed artifact probe build report")
    kernel_bytes = private_path(build / "esp/kernel.elf", regular=True).read_bytes()
    if probe.read_bytes() not in kernel_bytes:
        raise ValueError("Artifact probe bytes are not embedded in the kernel")
    expected = {"esp/kernel.elf": manifest["kernel"]["sha256"], "esp/EFI/BOOT/BOOTX64.EFI": manifest["loader"]["sha256"]}
    for name, value in expected.items():
        if not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]{64}", value) or sha256(private_path(build / name, regular=True)) != value:
            raise ValueError("Kernel or loader hash mismatch")
    files = {path.relative_to(build).as_posix() for path in regular_files_below(build / "esp", validate_path=private_path)}
    if files != set(expected):
        raise ValueError("Unexpected ESP artifact")
    return {"manifest": manifest, "expected": expected, "digest": digest, "flipped": flipped,
            "probe_sha256": report["probe_sha256"]}


def check_artifact_image(guest: dict, disk: dict, digest: str) -> None:
    """Bind the load run to the exact readonly image the host created (run.py artifact fixture fields)."""
    if disk.get("artifact_sha256") != digest:
        raise ValueError("Artifact image extent does not hold the reference bytes")
    if (guest.get("artifact_image_readonly") is not True or guest.get("artifact_run_directory_bound") is not True
            or guest.get("artifact_image_path_bound") is not True):
        raise ValueError("Readonly artifact image fixture was not attached and bound")
    if not guest.get("artifact_image_initial_sha256") == guest.get("artifact_image_final_sha256") == disk.get("sha256"):
        raise ValueError("Readonly artifact image differs from the host image or changed during the run")


def run_ai_artifact(load: bool = False, weights: bool = False) -> dict:
    if load and weights:
        raise ValueError("Choose one artifact sub-feature")
    feature = WEIGHTS_FEATURE if weights else LOAD_FEATURE if load else FEATURE
    build = private_path(BUILD).resolve(strict=True)
    if not build.is_relative_to(ROOT):
        raise ValueError("NOS_BUILD_DIR must be inside the checkout")
    result_path = private_path(build / f"{feature}-result.json")
    # A failure before the guarded block must not leave an earlier passing result behind.
    result_path.unlink(missing_ok=True)
    frozen = source_hash()
    bound = validate_build(build, frozen, feature)
    qemu = shutil.which("qemu-system-x86_64", path=environment()["PATH"])
    if qemu is None:
        raise RuntimeError("Missing QEMU")
    qemu_hash = sha256(Path(qemu))
    run_root = private_path(build / "run")
    inputs = private_path(build / ("ai-artifact-inputs-" + uuid.uuid4().hex[:10]))
    inputs.mkdir()
    shutil.copyfile(build / "users/artifact_probe.elf", inputs / "artifact_probe.elf")
    save_json(inputs / "build-manifest.json", bound["manifest"])
    checks = {"before_launch_source_unchanged": source_hash() == frozen}
    report = {"schema_version": 1, "scope": WEIGHTS_SCOPE if weights else LOAD_SCOPE if load else SCOPE, "kernel_feature": feature, "passed": False, "checks": checks,
              "source_fingerprint_version": 3, "source_sha256": frozen,
              "reference_digest": bound["digest"], "expected_verifier_digests":
              {"generation_1": bound["flipped"], "generation_2": bound["digest"]}, "artifact_length": WEIGHT_LENGTH if weights else LENGTH,
              "probe_sha256": bound["probe_sha256"], "qemu_entry_path": Path(qemu).name, "qemu_entry_sha256": qemu_hash,
              "inputs_directory": build_reference(inputs, ROOT)}
    required = (BOOT + ("AIART:WEIGHTS_MANIFEST:PASS", "AIART:WEIGHTS:PASS", "M1:PASS") if weights
                else BOOT + ("AIART:MANIFEST:PASS",) + END)
    try:
        if not all(checks.values()):
            raise ValueError("Source changed while freezing build inputs")
        # Only the load profile gets the separate readonly virtio-blk image; the base profile stays unchanged.
        disk = None
        if load:
            run_root.mkdir(exist_ok=True)
            disk = create_artifact_disk(run_root / f"ai-artifact-image-{uuid.uuid4().hex[:10]}.raw")
            report["artifact_disk"] = dict(disk, path=build_reference(disk["path"], ROOT))
        guest = run_guest(feature, timeout=600 if weights else 300, required_markers=required, expected_exit=33, live_paths=True,
                          memory_mib=AI_MEMORY_MIB if weights else 256,
                          forbidden_markers=FORBIDDEN, expected_kernel_sha256=bound["expected"]["esp/kernel.elf"],
                          expected_loader_sha256=bound["expected"]["esp/EFI/BOOT/BOOTX64.EFI"],
                          **({"artifact_readonly_image": disk["path"]} if load else {}))
        report["guest"] = guest_record(guest)
        report["raw_qemu_exit"] = guest.get("raw_qemu_exit")
        check_guest_run(guest, bound, frozen, qemu_machine(), qemu, build, required,
                        AI_MEMORY_MIB if weights else 256, artifact_image=load)
        checks["guest_exit_command_and_artifacts"] = True
        if load:
            check_artifact_image(guest, disk, bound["digest"])
            checks["readonly_artifact_image_bound_and_unchanged"] = True
        report["observed"] = validate_sequence(guest["stdout"], bound["digest"], bound["flipped"], load, weights)
        checks["serial_sequence_strict"] = True
        checks["after_run_source_unchanged"] = source_hash() == frozen
        checks["qemu_entry_unchanged"] = sha256(Path(qemu)) == qemu_hash
        checks["probe_snapshot"] = sha256(inputs / "artifact_probe.elf") == bound["probe_sha256"]
        checks["build_manifest_snapshot"] = load_json(inputs / "build-manifest.json") == bound["manifest"]
        validate_build(build, frozen, feature)
        checks["build_artifacts_unchanged"] = True
        report["passed"] = all(checks.values())
    except Exception as error:  # Any failure still publishes a failing report (e.g. TimeoutExpired).
        report["error"] = report_error(error)
    publish_json(result_path, report)
    return report


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--load", action="store_true", help=f"run the {LOAD_FEATURE} sub-feature")
    group.add_argument("--weights", action="store_true", help=f"run the {WEIGHTS_FEATURE} sub-feature")
    arguments = parser.parse_args()
    result = run_ai_artifact(arguments.load, arguments.weights)
    feature = WEIGHTS_FEATURE if arguments.weights else LOAD_FEATURE if arguments.load else FEATURE
    print(f"{feature} passed={result['passed']} raw_qemu_exit={result.get('raw_qemu_exit')} "
          f"result={build_reference(BUILD / f'{feature}-result.json', ROOT)}" + (f" error={result['error']}" if "error" in result else ""))
    raise SystemExit(0 if result["passed"] else 1)
