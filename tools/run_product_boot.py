#!/usr/bin/env python3
"""B03 P1 native cases (ADR-B03-PRODUCT-TPM-20261217): the product trial
loader (`product-boot-test`, here `enroll-file-test`, which also reads ENROLL) classifies the TPM, decides with
`update_core::trial::product_step` and boots only the slot at the UEFI floor.
When no release slot may run, it boots the lowest qualifying signed recovery
image (ADR-B03-RECOVERY-SLOTS-20261222) or halts. The TEST recovery image is the
healthy M1 kernel under the recovery role: it shows the boot path, not a
recovery environment.

One disposable QEMU boot per case, on a freshly packed slot store. The floor-1
variable store is seeded by a real boot of the TEST loader (`signed-boot-test`)
on slot A v1; `nvram-reset` keeps the fresh template. Each case passes only on
the exact ordered loader/kernel markers and the raw exit, plus three no-write
oracles: the store bytes, the floor-variable records in OVMF_VARS and, where a
swtpm is attached, the `tpm_seed.observe` NV facts before and after, with the
contents of the update indices. The endorsement key Name in an `ENROLL` record
is computed by `tpm_seed`, not by the loader's code.

A chain is a series of boots on one store, one variable store and one TPM: a
trial of v3 with its recovery image, its confirmation (written by `tpm_seed` in
place of the trial kernel, which cannot do it yet) and its finalization. The
chain repeats with a power cut after each persistent write of the loader and with
refused or lost TPM writes; every variant must end in the same state. Only a boot
with an injected fault uses the `product-cut-test` loader. The `disk-` chains use a disk
whose write cache survives a restart but not a power failure (issue #2270).
Public TEST keys only; QEMU/TCG only."""
from __future__ import annotations
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from datetime import datetime, timezone
import hashlib
from pathlib import Path
import re
import shutil
import struct
import sys
import tempfile
import time
import uuid
from common import BUILD, ROOT, TARGET, environment, firmware, qemu_machine, save_json, source_hash, tpm_args
from evidence_paths import build_reference, qemu_report_command, report_error
import hw_inventory_image as esp_image
import install_disk
import release_image_gate
import run_secure_boot as rsb
import run_tpm
import run_update as ru
import tpm_seed
import update_disk as disk
from volatile_disk import VolatileDisk, write_sparse

OUT = BUILD / "run" / "product-boot"
TIMEOUT = 300
PREFIXES = ("BOOT:", "KERNEL:", "BOOTINFO:", "M1:")
FLOOR_NAME = "BaryonOsMinVersion\0".encode("utf-16-le")
REQUEST_NAMES = tuple(f"BaryonOs{name}\0".encode("utf-16-le") for name in ("Pending", "Registered", "PolicyAnchor"))
FLOOR_GUID = uuid.UUID("50402e54-a387-47bc-8f75-dcd79cd0a603").bytes_le
VAR_HEADER = 60  # edk2 AUTHENTICATED_VARIABLE_HEADER
VAR_ADDED = 0x3F
EMPTY_A = "BOOT:SLOT:A:REJECTED:FORMAT"
COPIED_A, COPIED_B = "BOOT:SLOT:A:COPIED", "BOOT:SLOT:B:COPIED"
EMPTY_B = "BOOT:SLOT:B:REJECTED:FORMAT"
LOST_A = "BOOT:SLOT:A:REJECTED:DIGEST"
EMPTY_R0, EMPTY_R1 = ("BOOT:RECOVERY:0:REJECTED:FORMAT", "BOOT:RECOVERY:1:REJECTED:FORMAT")
# A computer without any recovery image, and an empty inbox.
NO_RECOVERY = (EMPTY_R0, EMPTY_R1, "BOOT:RECOVERY:NOT_RESTORED:EMPTY")
REQUIRED = "BOOT:RECOVERY:REQUIRED"
SEED = ("BOOT:FLOOR:0", EMPTY_B, "BOOT:SLOT:A:VERSION:1")
FLOOR_1 = ("BOOT:FLOOR:1", "BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:A:VERSION:1")
# loader: which ESP; slots: packed regions (k2 is a test-panic kernel, a
# signed but broken release); active: header hint; mutate: host tampering;
# recovery: recovery slots 0 and 1 (r1 to r3; m2 is the broken release k2, which
# must never run from there);
# floor: seeded floor (None = fresh template); tpm: attach a swtpm, or the name
# of its `tpm_seed` seed; enroll: the ENROLL record on the ESP, naming this TPM
# ("own"), another one ("other") or with one changed signature byte ("forged");
# rng: a virtio-rng device; lines: exact loader lines; boots: whether the healthy
# v1 kernel must run.
CASES = {
    "absent": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=False,
                   lines=(EMPTY_B, "BOOT:TPM:ABSENT", *FLOOR_1), boots=True),
    "regression-20261125": dict(loader="product", slots=("a", "b"), active="B", mutate=[], floor=1, tpm=False,
                                lines=("BOOT:TPM:ABSENT", "BOOT:TRIAL:REFUSED:2", *FLOOR_1), boots=True),
    "floor-slot-lost": dict(loader="product", slots=("a", "b"), active="A", mutate=[("flip_image", "A", 1000)],
                            floor=1, tpm=False,
                            lines=(LOST_A, EMPTY_R0, EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:NO_VALID_SLOT", REQUIRED),
                            boots=False),
    "nvram-reset": dict(loader="product", slots=("a",), active="A", mutate=[], floor=None, tpm=False,
                        lines=(EMPTY_B, EMPTY_R0, EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:UEFI_FLOOR_MISSING",
                               REQUIRED), boots=False),
    "extend-fail": dict(loader="fault", slots=("a",), active="A", mutate=[], floor=1, tpm=True,
                        lines=(EMPTY_B, "BOOT:TPM:FAULT", *FLOOR_1, "BOOT:FAIL:TPM_EXTEND"), boots=False),
    "unenrolled": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=True,
                       lines=(EMPTY_B, EMPTY_R0, EMPTY_R1, "BOOT:FAIL:TPM_UNENROLLED", REQUIRED), boots=False),
    # The lowest qualifying version runs, not the first slot or the newest.
    "recovery-lowest": dict(loader="product", slots=("a", "b"), active="A", mutate=[("flip_image", "A", 1000)],
                            floor=1, tpm=False, recovery=("r3", "r2"),
                            lines=(LOST_A, "BOOT:TPM:ABSENT", "BOOT:FAIL:NO_VALID_SLOT",
                                   "BOOT:MODE:RECOVERY:SLOT:1:VERSION:2"), boots=True),
    # r3 has the size of a desktop image.
    "recovery-damaged": dict(loader="product", slots=("a",), active="A",
                             mutate=[("flip_image", "A", 1000), ("flip_image", "recovery-0", 1000)],
                             floor=1, tpm=False, recovery=("r2", "r3"),
                             lines=(LOST_A, EMPTY_B, "BOOT:RECOVERY:0:REJECTED:DIGEST", "BOOT:TPM:ABSENT",
                                    "BOOT:FAIL:NO_VALID_SLOT", "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3"), boots=True),
    "recovery-nvram-reset": dict(loader="product", slots=("a",), active="A", mutate=[], floor=None, tpm=False,
                                 recovery=("r2",),
                                 lines=(EMPTY_B, EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:UEFI_FLOOR_MISSING",
                                        "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    # An ordinary boot neither runs nor reports a recovery slot, even a damaged one.
    "recovery-unused": dict(loader="product", slots=("a",), active="A", mutate=[("flip_image", "recovery-1", 1000)],
                            floor=1, tpm=False, recovery=("r3", "r2"),
                            lines=(EMPTY_B, "BOOT:TPM:ABSENT", *FLOOR_1), boots=True),
    # The first header, which the update service may write, is lost: its copy still leads to recovery.
    "recovery-header-lost": dict(loader="product", slots=("a",), active="A",
                                 mutate=[("flip_header",), ("flip_image", "A", 1000)], floor=1, tpm=False,
                                 recovery=("r2",),
                                 lines=("BOOT:HEADER:REJECTED:FORMAT", LOST_A, EMPTY_B, EMPTY_R1, "BOOT:TPM:ABSENT",
                                        "BOOT:FAIL:NO_VALID_SLOT", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    # Below the compiled-in minimum, which an NVRAM reset cannot lower.
    "recovery-old": dict(loader="product", slots=("a",), active="A", mutate=[], floor=None, tpm=False,
                         recovery=("r1",),
                         lines=(EMPTY_B, EMPTY_R1, "BOOT:TPM:ABSENT", "BOOT:FAIL:UEFI_FLOOR_MISSING", REQUIRED),
                         boots=False),
    # A release image (here a rejected trial) and a recovery image, each correctly signed, in the other's place.
    "recovery-wrong-role": dict(loader="product", slots=("a",), active="A", mutate=[("place", "A", "r2")],
                                floor=1, tpm=False, recovery=("m2",),
                                lines=("BOOT:SLOT:A:REJECTED:FORMAT", EMPTY_B, EMPTY_R0, EMPTY_R1, "BOOT:TPM:ABSENT",
                                       "BOOT:FAIL:NO_VALID_SLOT", REQUIRED), boots=False),
    "recovery-unenrolled": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=True,
                                recovery=("r2",),
                                lines=(EMPTY_B, EMPTY_R1, "BOOT:FAIL:TPM_UNENROLLED",
                                       "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    "recovery-extend-fail": dict(loader="fault", slots=("a",), active="A", mutate=[("flip_image", "A", 1000)],
                                 floor=1, tpm=True, recovery=("r2",),
                                 lines=(LOST_A, EMPTY_B, EMPTY_R1, "BOOT:TPM:FAULT", "BOOT:FAIL:NO_VALID_SLOT",
                                        "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2", "BOOT:FAIL:TPM_EXTEND"), boots=False),
    # REL-05 section 10.5: an ENROLL record on the ESP, and the proof that this TPM is the enrolled one.
    # It never had a recovery image, and says so.
    "enrolled": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="update-provisioned",
                     enroll="own", rng=True, lines=(EMPTY_B, *NO_RECOVERY, COPIED_B, *FLOOR_1), boots=True),
    # Another system took the limit on wrong attempts away, or made it too wide. The TPM proved itself, so the
    # second copy of the confirmed release is already there when the start stops.
    **{name: dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="provisioned-" + name, enroll="own", rng=True,
                  lines=(EMPTY_B, *NO_RECOVERY, COPIED_B, "BOOT:FAIL:TPM_LIMITS"), boots=False)
       for name in ("limits-off", "limits-wide", "limits-short")},
    # A TPM that cannot prove itself, here without entropy, still offers the sign-in: so its limits count too.
    "limits-unproven": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="provisioned-limits-off",
                            enroll="own", lines=(EMPTY_B, "BOOT:RNG_PROCESSOR:FAILED", "BOOT:FAIL:TPM_LIMITS"), boots=False),
    # A recovery start asks for no password, so it goes on.
    "limits-recovery": dict(loader="product", slots=("a",), active="A", mutate=[("flip_image", "A", 1000)], floor=1,
                            tpm="provisioned-limits-off", enroll="own", rng=True, recovery=("r2",),
                            lines=(LOST_A, EMPTY_B, EMPTY_R1, *FLOOR_1[:2], "BOOT:FAIL:NO_VALID_SLOT",
                                   "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    # Locked out by attempts at good limits: it starts, and the sign-in shows the wait.
    "locked-out": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="provisioned-locked-out",
                       enroll="own", rng=True, lines=(EMPTY_B, *NO_RECOVERY, COPIED_B, *FLOOR_1), boots=True),
    # Only a verified identity may start a trial, and not without an installed recovery image.
    "enrolled-trial-held": dict(loader="product", slots=("a", "b"), active="B", mutate=[], floor=1,
                                tpm="update-provisioned", enroll="own", rng=True,
                                lines=(EMPTY_R0, EMPTY_R1, "BOOT:RECOVERY:INBOX:REJECTED:FORMAT", *FLOOR_1,
                                       "BOOT:RECOVERY:NOT_INSTALLED:2"), boots=True),
    "enrolled-cleared": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="update-cleared",
                             enroll="own", rng=True, recovery=("r2",),
                             lines=(EMPTY_B, EMPTY_R1, "BOOT:TPM:ANCHOR_LOST", "BOOT:FAIL:TPM_ANCHOR",
                                    "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    # The replacement TPM holds the same indices with the same contents: they are no evidence of identity.
    "enrolled-replaced": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="update-provisioned",
                              enroll="other", rng=True, recovery=("r2",),
                              lines=(EMPTY_B, EMPTY_R1, "BOOT:FAIL:TPM_IDENTITY",
                                     "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2"), boots=True),
    "enrolled-forged": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm="update-provisioned",
                            enroll="forged", rng=True,
                            lines=(EMPTY_B, "BOOT:ENROLL:REJECTED:SIGNATURE", EMPTY_R0, EMPTY_R1,
                                   "BOOT:FAIL:TPM_IDENTITY", REQUIRED), boots=False),
    # A recovery image that is not newer than the selected one is refused, so the floor cannot rise.
    "enrolled-install-refused": dict(loader="product", slots=("a",), active="A",
                                     mutate=[("place", "B", "m3"), ("place", "recovery-inbox", "r2")], floor=1,
                                     tpm="update-provisioned", enroll="own", rng=True, recovery=("r2",),
                                     lines=(EMPTY_R1, "BOOT:RECOVERY:INBOX:REJECTED:DOWNGRADE", *FLOOR_1,
                                            "BOOT:RECOVERY:NOT_INSTALLED:3"), boots=True),
    # Without the generator of the firmware the loader needs the processor and the TPM. This processor
    # has no RDSEED, so there is no proof, the TPM is not used and no trial starts.
    "enrolled-no-rng": dict(loader="product", slots=("a", "b"), active="B", mutate=[], floor=1,
                            tpm="update-provisioned", enroll="own",
                            lines=("BOOT:RNG_PROCESSOR:FAILED", "BOOT:TPM:FAULT", "BOOT:TRIAL:REFUSED:2", *FLOOR_1),
                            boots=True),
    "enrolled-absent": dict(loader="product", slots=("a",), active="A", mutate=[], floor=1, tpm=False, enroll="other",
                            lines=(EMPTY_B, "BOOT:TPM:ABSENT:ENROLLED", *FLOOR_1), boots=True),
    # The rule of a loader without TEST anchors, on firmware without Secure Boot: a release that would start, one that
    # would give way to the recovery image, and an installation medium. `--enforcing` has the start.
    **{f"secure-boot-off-{name}": dict(loader="rule", slots=("a",), active="A", floor=1, lines=("BOOT:FAIL:SECURE_BOOT",),
                                       boots=False, **case) for name, case in {
        "release": dict(mutate=[], tpm="update-provisioned", enroll="own", rng=True),
        "recovery": dict(mutate=[("flip_image", "A", 1000)], recovery=("r2",), tpm="update-provisioned", enroll="own",
                         rng=True),
        "medium": dict(mutate=[], tpm=False, medium=True)}.items()},
    # The same rule lets this computer start: firmware that enforces Secure Boot, and a signed loader.
    "secure-boot-on": dict(loader="rule", slots=("a",), active="A", mutate=[], floor=1, tpm=False,
                           lines=(EMPTY_B, "BOOT:TPM:ABSENT", *FLOOR_1), boots=True),
}
# Needs `sbsign` and the TEST firmware of `run_secure_boot.py`, so only with `--enforcing`.
ENFORCING = "secure-boot-on"
# Size of the desktop image, rounded up: r3 is k1 with zero padding behind its last section.
DESKTOP_IMAGE = 6 * 1024 * 1024
LOADERS = {"test": "signed-boot-test", "strict": "product-boot-test", "product": "enroll-file-test", "fault": "product-tpm-fault-test",
           "cut": "product-cut-test", "rule": "secure-boot-rule-test"}
INSTALLED = (EMPTY_R1, "BOOT:RECOVERY:1:INSTALLED")
RETIRED = "BOOT:RECOVERY:0:RETIRED"
LOST_B = "BOOT:SLOT:B:REJECTED:DIGEST"
NO_RELEASE = ("BOOT:FLOOR:3", "BOOT:MODE:KNOWN_GOOD", "BOOT:FAIL:NO_VALID_SLOT")
KNOWN_3 = ("BOOT:FLOOR:3", "BOOT:MODE:KNOWN_GOOD", "BOOT:SLOT:B:VERSION:3")
# A refused TPM write: the TPM is a FAULT for that boot, and only the slot at the floor runs.
REFUSED_1 = ("BOOT:TPM:FAULT", "BOOT:TRIAL:REFUSED:3", *FLOOR_1)
REFUSED_3 = ("BOOT:TPM:FAULT", *KNOWN_3)


def trial(generation, attempt):
    return ("BOOT:FLOOR:1", "BOOT:MODE:TRIAL", f"BOOT:TRIAL:START:{generation}:B:3:{attempt}",
            "BOOT:SLOT:B:VERSION:3")


def final(generation):
    return (f"BOOT:CONFIRM:FINALIZED:{generation}:3", *KNOWN_3)


# Per boot: the content of `\\CUT` (N writes, then P power cut, F refused or L lost TPM write), the exact
# loader lines and the raw exit. Strings are steps of the harness between two boots.
CUT, HALT, RUNS = 37, 35, 33
START = (None, (*INSTALLED, *trial(2, 1)), RUNS)
FINISH = (None, (RETIRED, *final(2)), RUNS)
# The first start that writes no record gives the confirmed release its second copy.
PLAIN = (None, (COPIED_A, *KNOWN_3), RUNS)
FROM_A = (*KNOWN_3[:2], "BOOT:SLOT:A:VERSION:3")
# The header of these stores names slot A, so with two good copies that one starts.
TWICE = (None, FROM_A, RUNS)
# The disk refuses to confirm the new recovery image, and later anything at all: then nothing rises.
UNWRITTEN = (None, (EMPTY_R1, "BOOT:RECOVERY:INBOX:REJECTED:WRITE", *FLOOR_1, "BOOT:RECOVERY:NOT_INSTALLED:3"), RUNS)
UNCONFIRMED = "BOOT:RECOVERY:UNCONFIRMED:3"
WAITS = (None, (*FLOOR_1, UNCONFIRMED), RUNS)
IGNORED = "BOOT:RECOVERY:REQUEST:IGNORED"
# The recovery image is gone, and an ordinary start takes the copy from the inbox (item 10 of
# ADR-B03-RECOVERY-SLOTS-20261222). A slot that is not empty names its damage.
GONE, LOST_R1 = (EMPTY_R0, EMPTY_R1), "BOOT:RECOVERY:1:REJECTED:DIGEST"
RESTORED, RESTORED_1 = "BOOT:RECOVERY:0:RESTORED", "BOOT:RECOVERY:1:RESTORED"
FINISHED = [START, "confirm", FINISH]
NONE_AT_1 = ("BOOT:FLOOR:1", *NO_RELEASE[1:])
# The same start makes the second copy of the release, after the recovery image, or has it already.
RESTORE = (None, (*GONE, RESTORED, COPIED_A, *KNOWN_3), RUNS)
RESTORE_TWICE = (None, (*GONE, RESTORED, *FROM_A), RUNS)
FROM_RESTORED = "BOOT:MODE:RECOVERY:SLOT:0:VERSION:3"


def not_restored(reason, *slots):
    return (None, (*(slots or GONE), f"BOOT:RECOVERY:NOT_RESTORED:{reason}", COPIED_A, *KNOWN_3), RUNS)


# A slot that cannot keep the image leaves the turn to the other one, in the same start.
def in_the_other(reason):
    return (None, (*GONE, f"BOOT:RECOVERY:NOT_RESTORED:{reason}", RESTORED_1, COPIED_A, *KNOWN_3), RUNS)


# A disk that refuses to write makes neither copy, and the release starts.
NEITHER = (None, (*GONE, "BOOT:RECOVERY:NOT_RESTORED:WRITE", "BOOT:SLOT:A:COPY_FAILED:WRITE", *KNOWN_3), RUNS, "A")
# The same for a disk that refuses once the restore has begun: both slots get their turn.
NOT_CLEARED = ("BOOT:RECOVERY:0:ERASE_FAILED", *["BOOT:RECOVERY:NOT_RESTORED:WRITE"] * 2)
BEGUN = (None, (*GONE, *NOT_CLEARED, "BOOT:SLOT:A:COPY_FAILED:WRITE", *KNOWN_3), RUNS, "A")


RECOVERS = (None, (EMPTY_R0, "BOOT:RECOVERY:REQUESTED", "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3"), RUNS)
CHAINS = {
    "update": [START, "confirm", FINISH, PLAIN],
    # Three attempts without a confirmation, then the old release for good.
    "update-exhausted": [START, (None, trial(3, 2), RUNS), (None, trial(4, 3), RUNS),
                         (None, ("BOOT:TRIAL:EXHAUSTED:3", "BOOT:TRIAL:REFUSED:3", *FLOOR_1), RUNS),
                         (None, ("BOOT:TRIAL:REFUSED:3", *FLOOR_1), RUNS)],
    # First boot: 1 recovery image, 2 its manifest, 3 GEN, 4 TRIAL.
    "start-cut-1": [("1P", (EMPTY_R1, "BOOT:CUT"), CUT), START, "confirm", FINISH, PLAIN],
    "start-cut-2": [("2P", (EMPTY_R1, "BOOT:CUT"), CUT), (None, trial(2, 1), RUNS), "confirm", FINISH, PLAIN],
    "start-cut-3": [("3P", (*INSTALLED, "BOOT:CUT"), CUT), (None, trial(3, 1), RUNS), "confirm",
                    (None, (RETIRED, *final(3)), RUNS), PLAIN],
    "start-cut-4": [("4P", (*INSTALLED, "BOOT:CUT"), CUT), (None, trial(3, 2), RUNS), "confirm",
                    (None, (RETIRED, *final(3)), RUNS), PLAIN],
    "start-refused-3": [("2F", (*INSTALLED, *REFUSED_1), RUNS), (None, trial(2, 1), RUNS), "confirm", FINISH, PLAIN],
    "start-refused-4": [("3F", (*INSTALLED, *REFUSED_1), RUNS), (None, trial(3, 1), RUNS), "confirm",
                        (None, (RETIRED, *final(3)), RUNS), PLAIN],
    # Boot after the confirmation: 1 UEFI floor (the commit point), 2 Retire, 3 FLOOR, 4 TRIAL.
    "finish-cut-1": [START, "confirm", ("1P", ("BOOT:CUT",), CUT), FINISH, PLAIN],
    # The old recovery image breaks before Retire: its manifest goes all the same, and the last boot is ordinary.
    "finish-damaged": [START, "confirm", ("1P", ("BOOT:CUT",), CUT), "damage-0",
                       (None, ("BOOT:RECOVERY:0:REJECTED:DIGEST", *FINISH[1]), RUNS), PLAIN],
    "finish-cut-2": [START, "confirm", ("2P", (RETIRED, "BOOT:CUT"), CUT), (None, final(2), RUNS), PLAIN],
    "finish-cut-3": [START, "confirm", ("3P", (RETIRED, "BOOT:CUT"), CUT), (None, final(2), RUNS), PLAIN],
    "finish-cut-4": [START, "confirm", ("4P", (RETIRED, "BOOT:CUT"), CUT), PLAIN],
    "finish-refused-3": [START, "confirm", ("1F", (RETIRED, *REFUSED_3), RUNS), (None, final(2), RUNS), PLAIN],
    "finish-refused-4": [START, "confirm", ("3F", (RETIRED, *REFUSED_3), RUNS), (None, final(2), RUNS), PLAIN],
    # A lost write reports success; only the read in a new proven session shows it.
    "start-lost-4": [("3L", (*INSTALLED, *REFUSED_1), RUNS), (None, trial(3, 1), RUNS), "confirm",
                     (None, (RETIRED, *final(3)), RUNS), PLAIN],
    "finish-lost-3": [START, "confirm", ("1L", (RETIRED, *REFUSED_3), RUNS), (None, final(2), RUNS), PLAIN],
    "exhausted-cut-1": [START, (None, trial(3, 2), RUNS), (None, trial(4, 3), RUNS), ("1P", ("BOOT:CUT",), CUT),
                        (None, ("BOOT:TRIAL:REFUSED:3", *FLOOR_1), RUNS)],
    # The TPM is gone after the commit point: Retire still runs, and the TPM records follow when it returns.
    "finish-cut-1-absent": [START, "confirm", ("1P", ("BOOT:CUT",), CUT), "tpm-out",
                            (None, (RETIRED, "BOOT:TPM:ABSENT:ENROLLED", *KNOWN_3), RUNS), "tpm-in",
                            (None, final(2), RUNS), PLAIN],
    # An old variable store: the floor in the TPM restores the UEFI floor.
    "heal": [START, "confirm", FINISH, "uefi-rollback", (None, (EMPTY_R0, *KNOWN_3), RUNS), PLAIN],
    # A variable store that is lost right after Retire must not bring the old recovery image back.
    "finish-cut-2-nvram": [START, "confirm", ("2P", (RETIRED, "BOOT:CUT"), CUT), "nvram-reset",
                           (None, (EMPTY_R0, "BOOT:FAIL:UEFI_FLOOR_MISSING", REQUIRED), HALT), "unenroll",
                           (None, (EMPTY_R0, "BOOT:FAIL:TPM_UNENROLLED", "BOOT:FAIL:UEFI_FLOOR_MISSING",
                                   "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3"), RUNS)],
    # Somebody asked for one recovery start (issue #1832). A trial and an unfinished floor ignore that, and so does a
    # start without the TPM. A settled computer starts the recovery image once.
    "request": [START, "request", (None, (IGNORED, *trial(3, 2)), RUNS), "confirm", "request",
                (None, (IGNORED, RETIRED, *final(3)), RUNS), "request", RECOVERS, PLAIN, "request", "tpm-out",
                (None, (EMPTY_R0, IGNORED, "BOOT:TPM:ABSENT:ENROLLED", *FROM_A), RUNS), "tpm-in", TWICE],
    # The power goes when the request is erased: the next start is ordinary.
    "request-cut": [START, "confirm", FINISH, "request", ("1P", (EMPTY_R0, "BOOT:CUT"), CUT), PLAIN],
    "request-stale": [START, "confirm", FINISH, "request-stale", (None, (EMPTY_R0, COPIED_A, IGNORED, *KNOWN_3), RUNS), TWICE],
    # Without the first header the generation is not known, so nothing can match it.
    "request-header-lost": [START, "confirm", FINISH, "request", "damage-header",
                            (None, ("BOOT:HEADER:REJECTED:FORMAT", EMPTY_R0, COPIED_A, IGNORED, *KNOWN_3), RUNS)],
    # Without a recovery image that verifies, also in the inbox, the request goes and the release starts.
    "request-damaged": [*FINISHED, "damage-1", "damage-inbox", "request",
                        (None, (EMPTY_R0, LOST_R1, "BOOT:RECOVERY:NOT_RESTORED:DIGEST", COPIED_A, IGNORED, *KNOWN_3), RUNS)],
    "restore": [*FINISHED, "lose-1", RESTORE, TWICE],
    # A good manifest hides a damaged image until a start needs it.
    "restore-needed": [*FINISHED, "damage-1", PLAIN, "damage-A", "damage-B",
                       (None, (LOST_A, LOST_B, EMPTY_R0, LOST_R1, RESTORED, *NO_RELEASE, FROM_RESTORED), RUNS)],
    "restore-request": [*FINISHED, "lose-1", "request",
                        (None, (*GONE, RESTORED, "BOOT:RECOVERY:REQUESTED", FROM_RESTORED), RUNS), PLAIN],
    # The old image is still there because its Retire never ran.
    "restore-stale": [START, "confirm", ("1P", ("BOOT:CUT",), CUT), "lose-1", (None, (EMPTY_R1, *final(2)), RUNS),
                      (None, (EMPTY_R1, RESTORED, COPIED_A, *KNOWN_3), RUNS), TWICE],
    # 1 the old manifest goes, 2 the image, 3 the manifest. 4 begins the second copy of the release.
    "restore-cut-1": [*FINISHED, "lose-1", ("1P", (*GONE, "BOOT:CUT"), CUT), RESTORE, TWICE],
    "restore-cut-2": [*FINISHED, "lose-1", ("2P", (*GONE, "BOOT:CUT"), CUT), RESTORE, TWICE],
    "restore-cut-3": [*FINISHED, "lose-1", ("3P", (*GONE, "BOOT:CUT"), CUT), PLAIN],
    "restore-cut-4": [*FINISHED, "lose-1", ("4P", (*GONE, RESTORED, "BOOT:CUT"), CUT, "A"),
                      (None, (EMPTY_A, COPIED_A, *KNOWN_3), RUNS), TWICE],
    "restore-empty": [*FINISHED, "lose-1", "lose-inbox", not_restored("EMPTY")],
    "restore-old": [*FINISHED, "lose-1", "put:recovery-inbox:r2", not_restored("DOWNGRADE")],
    "restore-role": [*FINISHED, "lose-1", "put:recovery-inbox:m3", not_restored("FORMAT")],
    # An inbox that nobody signed, or with a key that this loader does not know.
    "restore-signature": [*FINISHED, "lose-1", "flip:recovery-inbox:200", not_restored("SIGNATURE")],
    "restore-key": [*FINISHED, "lose-1", "flip:recovery-inbox:68", not_restored("UNKNOWN_KEY")],
    # The update was given up, but its recovery image is newer than the floor and counts.
    "restore-newer": [START, (None, trial(3, 2), RUNS), (None, trial(4, 3), RUNS),
                      (None, ("BOOT:TRIAL:EXHAUSTED:3", "BOOT:TRIAL:REFUSED:3", *FLOOR_1), RUNS), "lose-0", "lose-1",
                      (None, (*GONE, RESTORED, "BOOT:TRIAL:REFUSED:3", *FLOOR_1), RUNS)],
    # An update after a restore works as before.
    "restore-update": ["lose-B", "lose-0", "put:recovery-inbox:r2",
                       (None, (EMPTY_B, *GONE, RESTORED, COPIED_B, *FLOOR_1), RUNS), "put:B:m3", "put:recovery-inbox:r3",
                       *FINISHED, PLAIN],
    # An open trial has its own rule, and without its TPM a computer restores nothing.
    "restore-trial": [START, "lose-0", "lose-1", (None, (*GONE, "BOOT:RECOVERY:0:INSTALLED", *trial(3, 2)), RUNS)],
    "restore-no-tpm": [*FINISHED, "lose-1", "tpm-out", (None, ("BOOT:TPM:ABSENT:ENROLLED", *KNOWN_3), RUNS), "tpm-in",
                       RESTORE, TWICE],
    # A start that still has to write does only that, also when no release can start. The next one restores.
    "restore-heal": [*FINISHED, "lose-1", "uefi-rollback", (None, (*GONE, *KNOWN_3), RUNS), RESTORE, TWICE],
    "restore-heal-halt": [*FINISHED, "lose-1", "damage-B", "uefi-rollback",
                          (None, (LOST_B, *GONE, *NO_RELEASE, REQUIRED), HALT),
                          (None, (LOST_B, *GONE, RESTORED, *NO_RELEASE, FROM_RESTORED), RUNS)],
    # The record of a trial whose image got lost stays open for ever. It must not block the restore.
    "restore-trial-lost": [START, "damage-A", "damage-B", "lose-0", "lose-1",
                           (None, (LOST_A, LOST_B, *GONE, RESTORED, *NONE_AT_1, FROM_RESTORED), RUNS),
                           (None, (LOST_A, LOST_B, EMPTY_R1, *NONE_AT_1, FROM_RESTORED), RUNS)],
    # A request that cannot be erased could count again and again, so it does not count yet.
    "disk-request-refused": [START, "confirm", FINISH, "request", "refuse",
                             (None, (EMPTY_R0, "BOOT:RECOVERY:REQUEST:ERASE_FAILED", *KNOWN_3), RUNS), "power-cut",
                             "allow", RECOVERS, PLAIN],
    # The new recovery image is only in the write cache when the power fails before, during or after its flush.
    "disk-cut-before": ["refuse-copy", UNWRITTEN, WAITS, "power-cut", "allow", START, "confirm", FINISH, "power-cut",
                        PLAIN],
    "disk-cut-during": ["refuse-copy", UNWRITTEN, WAITS, "power-cut-half", "allow",
                        (None, ("BOOT:RECOVERY:1:REJECTED:SIGNATURE", INSTALLED[1], *trial(2, 1)), RUNS), "confirm",
                        FINISH, "power-cut", PLAIN],
    # The start of the trial confirms the copy, so a power failure right after the floor rises costs nothing.
    "disk-cut-after": ["refuse-copy", UNWRITTEN, "allow", (None, trial(2, 1), RUNS), "confirm",
                       ("1P", ("BOOT:CUT",), CUT), "power-cut", FINISH, PLAIN, "damage-B",
                       (None, (LOST_B, COPIED_B, *FROM_A), RUNS)],
    # Both copies are damaged: only the recovery image is left.
    "copy-both-lost": [START, "confirm", FINISH, PLAIN, TWICE, "damage-A", "damage-B",
                       (None, (LOST_A, LOST_B, EMPTY_R0, *NO_RELEASE, "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3"), RUNS)],
    # Either copy is damaged: the other starts and repairs it.
    "copy-repair": [START, "confirm", FINISH, PLAIN, "damage-A", (None, (LOST_A, COPIED_A, *KNOWN_3), RUNS), TWICE,
                    "damage-B", (None, (LOST_B, COPIED_B, *FROM_A), RUNS), TWICE],
    # The copy: 1 the old manifest goes, 2 the image, 3 the manifest. The good slot starts after each cut.
    "copy-cut-1": [START, "confirm", FINISH, ("1P", ("BOOT:CUT",), CUT, "A"),
                   (None, (EMPTY_A, COPIED_A, *KNOWN_3), RUNS), TWICE],
    "copy-cut-2": [START, "confirm", FINISH, ("2P", ("BOOT:CUT",), CUT, "A"),
                   (None, (EMPTY_A, COPIED_A, *KNOWN_3), RUNS), TWICE],
    "copy-cut-3": [START, "confirm", FINISH, ("3P", ("BOOT:CUT",), CUT, "A"), TWICE],
    # A disk that refuses to write stops the copy, never the start.
    "disk-copy-refused": [START, "confirm", FINISH, "refuse",
                          (None, ("BOOT:SLOT:A:COPY_FAILED:WRITE", *KNOWN_3), RUNS, "A"), "power-cut", "allow", PLAIN],
    # A confirmed trial waits as long as the disk refuses, and the old release runs.
    "disk-refused-raise": [START, "confirm", "refuse", WAITS, WAITS, "allow", FINISH, PLAIN],
    # The disk refuses before anything is written, at the image, or loses the copy in its cache.
    "disk-restore-refused": [*FINISHED, "lose-1", "refuse", NEITHER, "allow",
                             (None, (EMPTY_A, *RESTORE[1]), RUNS), "power-cut", TWICE],
    "disk-restore-cut-before": [*FINISHED, "lose-1", "refuse-image", BEGUN, "power-cut", "allow",
                                RESTORE, TWICE],
    # The image is on the disk, and the disk refuses to confirm its manifest.
    "disk-restore-cut-manifest": [*FINISHED, "lose-1", "refuse-manifest", BEGUN, "power-cut", "allow",
                                  RESTORE, TWICE],
    # Half an image under what was a good manifest: that manifest is gone, so an ordinary start looks again.
    "disk-restore-cut-during": [*FINISHED, "lose-1", RESTORE, "damage-0", "damage-A", "damage-B",
                                "refuse-image",
                                (None, (LOST_A, LOST_B, "BOOT:RECOVERY:0:REJECTED:DIGEST", EMPTY_R1,
                                        *NOT_CLEARED, *NO_RELEASE, REQUIRED), HALT),
                                "power-cut-half", "allow", "damage-B",
                                (None, (LOST_A, *RESTORE[1]), RUNS), TWICE],
    "disk-restore-read-only": [*FINISHED, "lose-1", "read_only-0", in_the_other("WRITE"), TWICE],
    "disk-restore-read-only-both": [*FINISHED, "lose-1", "read_only-01",
                                    (None, (*GONE, *["BOOT:RECOVERY:NOT_RESTORED:WRITE"] * 2, COPIED_A, *KNOWN_3), RUNS),
                                    "allow", RESTORE_TWICE, TWICE],
    "disk-restore-differs": [*FINISHED, "damage-0", "lose-1", "lost-0", in_the_other("DIGEST"), TWICE],
    # A slot that cannot be read is unknown and stays.
    "disk-restore-unreadable": [*FINISHED, "lose-1", "unreadable-0",
                                (None, ("BOOT:RECOVERY:0:REJECTED:READ", EMPTY_R1, RESTORED_1, COPIED_A, *KNOWN_3), RUNS),
                                TWICE],
    "disk-restore-unreadable-both": [*FINISHED, "unreadable-01",
                                     not_restored("READ", "BOOT:RECOVERY:0:REJECTED:READ",
                                                  "BOOT:RECOVERY:1:REJECTED:READ"), "allow", TWICE],
    "disk-restore-unreadable-inbox": [*FINISHED, "lose-1", "unreadable-inbox", not_restored("READ"), "allow", RESTORE_TWICE,
                                      TWICE],
    # The image of an open trial cannot be read once. The restore comes in between, and then the trial goes on.
    "disk-restore-trial-unreadable": [START, "damage-A", "lose-0", "lose-1", "unreadable-B",
                                      (None, (LOST_A, "BOOT:SLOT:B:REJECTED:READ", *GONE, RESTORED, *NONE_AT_1,
                                              FROM_RESTORED), RUNS), "allow",
                                      (None, (LOST_A, EMPTY_R1, *trial(3, 2)), RUNS), "confirm",
                                      (None, (LOST_A, EMPTY_R1, *final(3)), RUNS),
                                      (None, (LOST_A, COPIED_A, *KNOWN_3), RUNS), TWICE],
    # A disk that confirms and forgets gets the same copy at each start, and each start says so.
    "disk-restore-liar": [*FINISHED, "power-cut", "lose-1", "lies", RESTORE, "power-cut", RESTORE, "power-cut", RESTORE],
    # A refusal never stops a recovery image, also not one that is only in the write cache.
    "disk-refused-recovery": ["refuse-copy", UNWRITTEN, "damage-A",
                              (None, (LOST_A, "BOOT:FAIL:NO_VALID_SLOT", "BOOT:MODE:RECOVERY:SLOT:0:VERSION:2",
                                      UNCONFIRMED), RUNS), "damage-0",
                              (None, (LOST_A, "BOOT:RECOVERY:0:REJECTED:DIGEST", "BOOT:FAIL:NO_VALID_SLOT",
                                      "BOOT:MODE:RECOVERY:SLOT:1:VERSION:3", UNCONFIRMED), RUNS)],
}


def expected_lines(lines, boots: bool) -> list[str]:
    return [*lines, "BOOT:SIGNED:OK", *ru.BOOT, "M1:PASS"] if boots else list(lines)


def evaluate(lines, boots: bool, stdout: str, rc, timed_out: bool, halt=35) -> list[str]:
    """Exact ordered markers and raw exit: 33 after a healthy kernel, 35 for a
    loader halt (the exact list already excludes KERNEL:ENTRY)."""
    kept = [line for line in stdout.splitlines() if line.startswith(PREFIXES)]
    if kept != expected_lines(lines, boots):
        raise ValueError(f"marker sequence mismatch: {kept}")
    if timed_out or rc != (33 if boots else halt):
        raise ValueError(f"raw exit {rc}, timeout {timed_out}")
    return kept


# The codes of issue 1854 that a person can read out.
CODES = dict(TPM_UNENROLLED="L5", TPM_IDENTITY="L5", TPM_ANCHOR="L5", UEFI_FLOOR_MISSING="L5", TPM_EXTEND="L6",
             NO_STORE="L7", NO_VALID_SLOT="L7", REGISTRATION="L8", COPY="L9", OTHER_UNREAD="L9",
             SECTOR_SIZE="L10", SECURE_BOOT="L12", OLD_STORE="L13", TPM_LIMITS="L11", TPM_LIMITS_UNREAD="L6")


def screen(lines, boots: bool, stdout: str) -> None:
    """What a person sees: a message with the reason of the stop, and nothing at a start. The console of the firmware
    is also on the serial port. A missing floor beside another reason is only an addition."""
    said = stdout.count("Baryon OS did not start."), re.findall(r"^Reason: (.+?)\r?$", stdout, re.M)
    reasons = [line.split(":")[2] for line in lines if line.startswith("BOOT:FAIL:")]
    reasons = ([reason for reason in reasons if reason != "UEFI_FLOOR_MISSING"] or reasons)[-1:]
    reasons = [f"{CODES.get(re.sub('_[0-9]$', '', reason), 'L0')} ({reason})" for reason in reasons]
    if said != ((0, []) if boots or "BOOT:CUT" in lines else (1, reasons)):
        raise ValueError(f"the message on the screen is wrong: {said}")
    text = stdout.partition("Baryon OS did not start.")[2].partition("Reason: ")[0]
    if any(len(line) > 60 for line in text.splitlines()):
        raise ValueError("a line of the message is too long")


def floor_records(variables: bytes, name: bytes = FLOOR_NAME) -> list[tuple[int, int, bytes]]:
    """(state, attributes, data) of every record of the floor variable `name`
    (default BaryonOsMinVersion), deleted ones included, so an unchanged list
    proves no floor write at all."""
    records, index = [], variables.find(name)
    while index >= 0:
        start = index - VAR_HEADER
        if start >= 0 and variables[start:start + 2] == b"\xaa\x55":
            attributes, = struct.unpack_from("<I", variables, start + 4)
            name_size, data_size = struct.unpack_from("<II", variables, start + 36)
            if name_size == len(name) and variables[start + 44:start + 60] == FLOOR_GUID:
                records.append((variables[start + 2], attributes, variables[index + name_size:index + name_size + data_size]))
        index = variables.find(name, index + 1)
    return records


def live_floor(variables: bytes, name: bytes = FLOOR_NAME) -> int | None:
    live = [data for state, _, data in floor_records(variables, name) if state == VAR_ADDED]
    if len(live) > 1:
        raise ValueError("more than one live floor record")
    return int.from_bytes(live[0], "little") if live else None


def prepare(env, *, seed_only: bool = False) -> None:
    """Prepare all boot fixtures, or just the TEST loader and signed v1 for seed()."""
    from build import build
    if OUT.exists():
        shutil.rmtree(OUT)
    OUT.mkdir(parents=True)
    # The desktop boots its own images after seed(). Keep k1 from the
    # product build even when only the TEST loader will boot that kernel.
    for name in (("test", "product") if seed_only else LOADERS):
        feature = LOADERS[name]
        manifest = build(feature, None, f"product-boot-{name}")
        if manifest["loader_feature"] != feature:
            raise ValueError("unexpected build profile")
        shutil.copytree(BUILD / "esp", OUT / f"esp-{name}")
        if (OUT / f"esp-{name}/kernel.elf").exists():
            raise ValueError("a signed loader ESP holds an unsigned kernel")
        if not any("TEST anchors" in f["detail"] for f in release_image_gate.check_esp(OUT / f"esp-{name}", release=True)):
            raise ValueError("the release check lets a loader with TEST anchors through")
        if name == "product":
            shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", OUT / "k1.elf")
    if not seed_only:
        build("product-boot-test", "test-panic", "product-boot-k2")
        shutil.copy2(TARGET / "x86_64-unknown-none/release/os-kernel", OUT / "k2.elf")
        shutil.copy2(OUT / "k1.elf", OUT / "k3.elf")
    for version in ((1,) if seed_only else (1, 2, 3)):
        ru.update_tool(env, "sign", "--keys", str(ROOT / "tools/update-keys"), "--label", "TEST",
                       "--image", str(OUT / f"k{version}.elf"), "--version", str(version),
                       "--out", str(OUT / f"m{version}.bin"))
    if seed_only:
        return
    healthy = (OUT / "k1.elf").read_bytes()
    for version in (1, 2, 3):
        (OUT / f"r{version}.elf").write_bytes(healthy.ljust(DESKTOP_IMAGE, b"\0") if version == 3 else healthy)
        sign(env, f"r{version}", version, "recovery")


def pack(env, path, slots, active) -> None:
    args = ["pack", "--out", str(path), "--active", active, "--generation", "1"]
    for slot in slots:
        version = 1 if slot == "a" else 2
        args += [f"--slot-{slot}-manifest", str(OUT / f"m{version}.bin"),
                 f"--slot-{slot}-image", str(OUT / f"k{version}.elf")]
    ru.update_tool(env, *args)


def sign(env, name: str, version: int, role: str = "release") -> None:
    """OUT/<name>.elf to the TEST-signed manifest OUT/<name>.bin."""
    ru.update_tool(env, "sign", "--keys", str(ROOT / "tools/update-keys"), "--label", "TEST", "--role", role,
                   "--image", str(OUT / f"{name}.elf"), "--version", str(version), "--out", str(OUT / f"{name}.bin"))


def place(store: bytearray, region: str, name: str) -> None:
    """Write a signed bundle into any region, as an attacker with the disk can."""
    manifest, image = f"{name}.bin", f"{name.replace('m', 'k')}.elf"
    for sector, size, file in zip(disk.REGIONS[region], (disk.MANIFEST_SECTORS * disk.SECTOR, disk.MAX_IMAGE_LEN),
                                  (manifest, image)):
        start = sector * disk.SECTOR
        store[start:start + size] = (OUT / file).read_bytes().ljust(size, b"\0")


def enroll(env, state_dir, which: str, directory) -> bytes:
    """A signed ENROLL record for the TPM in `directory`, or for another one."""
    own = directory is not None and which != "other"
    name = tpm_seed.ek_name(*run_tpm.swtpm(), directory if own else run_tpm.fresh_state())
    path = state_dir / "ENROLL"
    ru.update_tool(env, "enroll", "--keys", str(ROOT / "tools/update-keys"), "--label", "TEST",
                   "--ek-name", name.hex(), "--serial", "1", "--min-floor", "1", "--out", str(path))
    record = bytearray(path.read_bytes())
    if which == "forged":
        record[-1] ^= 1
    return bytes(record)


def boot(name, loader, state_dir, qemu, env, tpm_control=None, enrollment=None, rng=False, cut=None,
         store: str | None = None, medium: bool = False, enforcing: bool = False):
    run_dir = OUT / "run" / f"{name}-{uuid.uuid4().hex[:8]}"
    run_dir.mkdir(parents=True)
    shutil.copytree(OUT / f"esp-{loader}", run_dir / "esp")
    shutil.copy2(rsb.SECBOOT_CODE if enforcing else firmware()[0], run_dir / "OVMF_CODE.fd")
    if enforcing:
        loader_file = run_dir / "esp/EFI/BOOT/BOOTX64.EFI"
        rsb.make_loader("signed", loader_file, run_dir, env)
        (run_dir / "BOOTX64.EFI").replace(loader_file)
    if enrollment is not None:
        (run_dir / "esp/ENROLL").write_bytes(enrollment)
    if cut is not None:
        (run_dir / "esp/CUT").write_text(cut)
    args = ru.qemu_command(qemu, run_dir, state_dir)
    if enforcing:
        args = rsb.secure_boot_args(args, qemu_machine())
    if store is not None:
        matches = [i for i in range(1, len(args)) if args[i - 1] == "-drive" and "id=store" in args[i].split(",")]
        ids = [part for part in store.split(",") if part.startswith("id=")]
        if len(matches) != 1 or ids != ["id=store"] or "if=none" not in store.split(","):
            raise ValueError("a store override requires exactly one id=store drive")
        args[matches[0]] = store
    if medium:
        # The firmware starts from the medium itself.
        at = next(i for i, arg in enumerate(args) if "file=fat:" in arg)
        del args[at - 1:at + 1]
        args = [f"{arg},bootindex=0" if "drive=store" in arg else arg for arg in args]
    if rng:
        # A fixed slot, so that the boot disk stays where the seed boot found it (OVMF 2024.02 tries its shell first).
        args += ["-object", "rng-random,id=rng0,filename=/dev/urandom",
                 "-device", "virtio-rng-pci,rng=rng0,addr=0x6"]
    if tpm_control is not None:
        args += tpm_args(tpm_control, ROOT)
    start = time.monotonic()
    rc, out, err, timed_out, _, _ = ru.execute(args, env, timeout=TIMEOUT)
    (run_dir / "serial.txt").write_text(out, encoding="utf-8")
    return dict(command=qemu_report_command(args), raw_qemu_exit=rc, timed_out=timed_out,
                duration_s=time.monotonic() - start,
                run_directory=run_dir.relative_to(ROOT).as_posix(), stdout=out, stderr=err)


def seed(env, qemu, template, enforcing: bool = False) -> bytes:
    """Floor 1 from a real TEST-loader boot of slot A v1 (it raises the floor)."""
    state_dir = OUT / "state" / "seed"
    state_dir.mkdir(parents=True)
    pack(env, state_dir / "store.img", ("a",), "A")
    shutil.copy2(template, state_dir / "OVMF_VARS.fd")
    result = boot("seed", "test", state_dir, qemu, env, enforcing=enforcing)
    evaluate(SEED, True, result["stdout"], result["raw_qemu_exit"], result["timed_out"])
    variables = (state_dir / "OVMF_VARS.fd").read_bytes()
    if live_floor(variables) != 1:
        raise ValueError(f"seed left floor {live_floor(variables)}, expected 1")
    return variables


def run_case(name, env, qemu, template, seeded, frozen) -> dict:
    case = CASES[name]
    state_dir = OUT / "state" / name
    state_dir.mkdir(parents=True)
    pack(env, state_dir / "store.img", case["slots"], case["active"])
    store = bytearray((state_dir / "store.img").read_bytes())
    for index, image in enumerate(case.get("recovery", ())):
        place(store, f"recovery-{index}", image)
    for step in case["mutate"]:
        if step[0] == "place":
            place(store, *step[1:])
        else:
            ru.mutate(store, [step])
    if case.get("medium"):
        install_disk.write(state_dir / "medium.img", bytes(store), esp_image.installation_image(OUT / f"esp-{case['loader']}"),
                           install_disk.SIZE, medium=True)
        store = (state_dir / "medium.img").read_bytes()
    write_sparse(state_dir / "store.img", store)
    vars_path = state_dir / "OVMF_VARS.fd"
    if case["floor"] is None:
        shutil.copy2(template, vars_path)
    else:
        vars_path.write_bytes(seeded)
    vars_before = vars_path.read_bytes()
    report = dict(schema_version=1, case=name, loader=LOADERS[case["loader"]], started_utc=datetime.now(
        timezone.utc).isoformat(), source_sha256=frozen, expected=expected_lines(case["lines"], case["boots"]),
        floor_records_before=[[s, a, d.hex()] for s, a, d in floor_records(vars_before)], passed=False)
    try:
        directory = run_tpm.fresh_state() if case["tpm"] else None
        if isinstance(case["tpm"], str):
            tpm_seed.seed(*run_tpm.swtpm(), directory, case["tpm"])
        options = dict(rng=case.get("rng", False), medium=case.get("medium", False), enforcing=name == ENFORCING)
        if "enroll" in case:
            options["enrollment"] = enroll(env, state_dir, case["enroll"], directory)
        if case["tpm"]:
            report["tpm_before"] = tpm_seed.snapshot(*run_tpm.swtpm(), directory)
            with run_tpm.backend(report, directory) as control:
                report.update(boot(name, case["loader"], state_dir, qemu, env, control, **options))
            report["tpm_after"] = tpm_seed.snapshot(*run_tpm.swtpm(), directory)
        else:
            report.update(boot(name, case["loader"], state_dir, qemu, env, **options))
        after, vars_after = (state_dir / "store.img").read_bytes(), vars_path.read_bytes()
        report.update(store_sha256=disk.sha256(after), store_unchanged=after == with_copies(store, case["lines"]),
                      floor_records_after=[[s, a, d.hex()] for s, a, d in floor_records(vars_after)])
        report["markers"] = evaluate(case["lines"], case["boots"], report["stdout"], report["raw_qemu_exit"],
                                     report["timed_out"])
        screen(case["lines"], case["boots"], report["stdout"])
        if not report["store_unchanged"]:
            raise ValueError("the slot store changed")
        if floor_records(vars_after) != floor_records(vars_before):
            raise ValueError("the floor variable changed")
        if "BOOT:FAIL:SECURE_BOOT" in case["lines"]:
            for written in REQUEST_NAMES:
                if floor_records(vars_after, written) != floor_records(vars_before, written):
                    raise ValueError("a refused start changed a variable of the loader")
        if live_floor(vars_after) != case["floor"]:
            raise ValueError(f"live floor {live_floor(vars_after)}, expected {case['floor']}")
        if case["tpm"] and report["tpm_after"] != report["tpm_before"]:
            raise ValueError("TPM NV facts changed")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    path = OUT / f"{name}.json"
    save_json(path, report)
    print(f"B03-P1 {name}: passed={report['passed']} raw={report.get('raw_qemu_exit')} {build_reference(path, ROOT)}")
    if "error" in report:
        print(report["error"])
    return report


def with_copies(store: bytes, lines) -> bytes:
    """The store after the second copies that these loader lines report, and nothing else."""
    if COPIED_A not in lines and COPIED_B not in lines:
        return store  # A copy of a whole store costs a third of a second.
    after = bytearray(store)
    for line, target, source in ((COPIED_A, "A", "B"), (COPIED_B, "B", "A")):
        if line in lines:
            (manifest, image), (to_manifest, to_image) = disk.REGIONS[source], disk.REGIONS[target]
            data = disk.region(store, manifest, disk.MANIFEST_SECTORS * disk.SECTOR)
            length = disk.parse_manifest(data[:disk.MANIFEST_LEN])["image_length"]
            for at, part in ((to_manifest, data), (to_image, disk.region(store, image, -(-length // disk.SECTOR) * disk.SECTOR))):
                after[at * disk.SECTOR:at * disk.SECTOR + len(part)] = part
    return after


PARTS = {"0": "recovery-0", "1": "recovery-1", "A": "A", "B": "B", "inbox": "recovery-inbox"}


def bundle(store: bytes, name: str) -> bytes:
    manifest, image = disk.REGIONS[name]
    return (disk.region(store, manifest, disk.MANIFEST_SECTORS * disk.SECTOR)
            + disk.region(store, image, disk.MAX_IMAGE_LEN))


def run_chain(name, env, qemu, template, seeded, frozen) -> dict:
    state_dir = OUT / "state" / name
    state_dir.mkdir(parents=True)
    pack(env, state_dir / "store.img", ("a",), "A")
    start = bytearray((state_dir / "store.img").read_bytes())
    for region, image in (("B", "m3"), ("recovery-0", "r2"), ("recovery-inbox", "r3")):
        place(start, region, image)
    write_sparse(state_dir / "store.img", start)
    (state_dir / "OVMF_VARS.fd").write_bytes(seeded)
    digest = hashlib.sha256((OUT / "m3.bin").read_bytes()[:84]).digest()
    report = dict(schema_version=1, chain=name, source_sha256=frozen, boots=[], passed=False)
    # A socket of its own, in a short path.
    folder = tempfile.TemporaryDirectory() if name.startswith("disk-") else None
    drive = VolatileDisk(state_dir / "store.img", Path(folder.name) / "disk") if folder else None
    try:
        swtpm, directory = run_tpm.swtpm(), run_tpm.fresh_state()
        tpm_seed.seed(*swtpm, directory, "update-provisioned")
        enrollment, floors, present = enroll(env, state_dir, "own", directory), (1, 1), True
        for step in CHAINS[name]:
            if step == "confirm":
                tpm_seed.confirm_trial(*swtpm, directory, digest)
            elif step == "nvram-reset":
                shutil.copy2(template, state_dir / "OVMF_VARS.fd")
                floors = (0, floors[1])
            elif step == "uefi-rollback":
                (state_dir / "OVMF_VARS.fd").write_bytes(seeded)
                floors = (1, floors[1])
            elif step in ("tpm-out", "tpm-in"):
                present = step == "tpm-in"
            elif step in ("request", "request-stale"):
                generation = disk.parse_header(start[:disk.SECTOR])["generation"] + (step == "request-stale")
                at = disk.RECOVERY_REQUEST * disk.SECTOR
                store = bytearray((state_dir / "store.img").read_bytes())
                for data in (store, *([drive.medium] if drive else [])):
                    data[at:at + disk.SECTOR] = disk.recovery_request(generation)
                write_sparse(state_dir / "store.img", store)
            elif isinstance(step, str) and step.startswith(("lose-", "put:")):
                region, image = step.split(":")[1:] if ":" in step else (PARTS[step[5:]], None)
                store = bytearray((state_dir / "store.img").read_bytes())
                for data in (store, start, *([drive.medium] if drive else [])):
                    if image:
                        place(data, region, image)
                    else:
                        at = disk.REGIONS[region][0] * disk.SECTOR
                        data[at:at + disk.MANIFEST_SECTORS * disk.SECTOR] = bytes(disk.MANIFEST_SECTORS * disk.SECTOR)
                write_sparse(state_dir / "store.img", store)
            elif isinstance(step, str) and step.startswith("flip:"):
                region, byte = step.split(":")[1:]
                store = bytearray((state_dir / "store.img").read_bytes())
                for data in (store, start):
                    ru.mutate(data, [("flip_manifest", region, int(byte))])
                write_sparse(state_dir / "store.img", store)
            elif step in ("damage-0", "damage-1", "damage-A", "damage-B", "damage-inbox", "damage-header"):
                region = PARTS.get(step[7:])
                store = bytearray((state_dir / "store.img").read_bytes())
                # The comparison below is about what the loader changes.
                for data in (store, start, *([drive.medium] if drive else [])):
                    ru.mutate(data, [("flip_image", region, 1000) if region else ("flip_header",)])
                write_sparse(state_dir / "store.img", store)
            elif step == "refuse-copy":
                drive.refuse_after = disk.REGIONS["recovery-1"][0] * disk.SECTOR
            elif step == "refuse-image":
                drive.refuse_after = disk.REGIONS["recovery-0"][1] * disk.SECTOR
            elif step == "refuse-manifest":
                # The first write there erases the old one.
                drive.refuse_after, drive.refuse_skip = disk.REGIONS["recovery-0"][0] * disk.SECTOR, 1
            elif step in ("refuse", "allow"):
                drive.refuse, drive.refuse_after = step == "refuse", None
                drive.unreadable = drive.read_only = drive.lost = range(0)
            elif step == "lies":
                drive.lies = True
            elif step in ("unreadable-0", "unreadable-01", "unreadable-inbox", "unreadable-B", "read_only-0", "read_only-01",
                          "lost-0"):
                fault, part = step.split("-")
                first, last = (PARTS[part if part == "inbox" else part[at]] for at in (0, -1))
                # A whole slot, or only the image, so that the old manifest can go.
                drive_part = range(disk.REGIONS[first][fault != "unreadable"] * disk.SECTOR,
                                   disk.REGIONS[last][1] * disk.SECTOR + disk.MAX_IMAGE_LEN)
                setattr(drive, fault, drive_part)
            elif step in ("power-cut", "power-cut-half"):
                drive.power_cut(keep=disk.SECTOR if step == "power-cut-half" else 0)
            elif step == "unenroll":
                enrollment = None
            else:
                cut, lines, code, *partial = step
                store = (state_dir / "store.img").read_bytes()
                held = [bundle(store, f"recovery-{slot}") for slot in (0, 1)]
                result = dict(expected=list(lines), cut=cut)
                report["boots"].append(result)
                with run_tpm.backend(result, directory) if present else nullcontext() as control, \
                        drive or nullcontext():
                    result.update(boot(name, "cut" if cut else "product", state_dir, qemu, env, control,
                                       enrollment, True, cut, drive.drive() if drive else None))
                markers = evaluate(lines, code == RUNS, result["stdout"], result["raw_qemu_exit"],
                                   result["timed_out"], code)
                screen(lines, code == RUNS, result["stdout"])
                # QEMU 11 also asks when it closes the disk. The marker shows that the loader asked and was refused.
                if UNCONFIRMED in lines and (drive.writes or not drive.flushes):
                    raise ValueError("the disk was written, or never asked to confirm")
                facts = result["tpm"] = tpm_seed.snapshot(*swtpm, directory)
                store = (state_dir / "store.img").read_bytes()
                now = (live_floor((state_dir / "OVMF_VARS.fd").read_bytes()) or 0,
                       struct.unpack_from("<Q", bytes.fromhex(facts["floor"]["value"]), 16)[0])
                result.update(markers=markers, floors=now, store_sha256=disk.sha256(store))
                # Floors never fall, and the commit point comes first.
                if now[0] < floors[0] or now[1] < floors[1] or (now[0] < now[1] and floors[0] != 0):
                    raise ValueError(f"floors went from {floors} to {now}")
                floors = now
                # Only a slot that is reported as copied, or cut on the way, may change.
                start = with_copies(start, lines)
                for slot in partial:
                    first, image = (sector * disk.SECTOR for sector in disk.REGIONS[slot])
                    start[first:image + disk.MAX_IMAGE_LEN] = store[first:image + disk.MAX_IMAGE_LEN]
                same = [r for r in ("A", "B", "inbox", "recovery-inbox") if bundle(store, r) != bundle(start, r)]
                if same or store[:disk.SECTOR] != start[:disk.SECTOR]:
                    raise ValueError(f"the loader changed {same or 'the header'}")
                # A start leaves no request behind, unless the disk refused to lose it.
                block = disk.RECOVERY_REQUEST, disk.REQUEST_SECTORS * disk.SECTOR
                kept = any(disk.region(drive.medium if drive else store, *block))
                if kept != ("BOOT:RECOVERY:REQUEST:ERASE_FAILED" in lines):
                    raise ValueError(f"the request for a recovery start is {'still there' if kept else 'gone'}")
                slots = [bundle(store, f"recovery-{slot}") for slot in (0, 1)]
                refused = any("NOT_RESTORED" in line for line in lines)
                if refused and not (drive and (drive.refuse_after or drive.read_only or drive.lost)) and slots != held:
                    raise ValueError("a recovery slot changed although nothing could be restored")
                if any(line in (RESTORED, RESTORED_1) for line in lines) and (
                        slots[RESTORED_1 in lines] != bundle(start, "recovery-inbox")):
                    raise ValueError("the restored image is not that of the inbox")
                if floors[0] == 1 and "restore" not in name and slots[0] != bundle(start, "recovery-0"):
                    raise ValueError("the selected recovery image changed before the commit point")
        record = bytes.fromhex(facts["floor"]["value"])
        if CHAINS[name][-1] in (PLAIN, TWICE) and (
                floors != (3, 3) or record[32:] != digest or bytes.fromhex(facts["trial"]["value"])[8] != 0
                # One slot holds the image of the inbox and the other one nothing.
                or not any(one == bundle(start, "recovery-inbox") and not any(other[:disk.MANIFEST_SECTORS * disk.SECTOR])
                           for one, other in (slots, slots[::-1]))):
            raise ValueError("the update did not end in its final state")
        report["passed"] = source_hash() == frozen
    except Exception as error:
        report["error"] = report_error(error)
    finally:
        if folder:
            folder.cleanup()
    path = OUT / f"{name}.json"
    save_json(path, report)
    print(f"B03-P2 {name}: passed={report['passed']} boots={len(report['boots'])} {build_reference(path, ROOT)}",
          flush=True)
    if "error" in report:
        print(report["error"], flush=True)
    return report


def chosen(cases: list[str] | None, half: int | None) -> list[str]:
    """Half 1 and half 2 together are every case and chain once. They take turns, so both take about as long."""
    every = [name for name in (*CASES, *CHAINS) if name != ENFORCING]
    return cases or (every[half - 1::2] if half else every)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--case", action="append", choices=sorted((CASES | CHAINS).keys() - {ENFORCING}),
                        help="default: every case and chain")
    parser.add_argument("--half", type=int, choices=(1, 2), help="one half of every case and chain")
    parser.add_argument("--enforcing", action="store_true", help=f"only {ENFORCING}, on firmware that enforces Secure Boot")
    parser.add_argument("--jobs", type=int, default=4, help="virtual machines at the same time")
    args = parser.parse_args()
    if args.half and (args.case or args.enforcing):
        parser.error("--half goes without --case and --enforcing")
    if not OUT.is_relative_to(ROOT):
        # shortcut: run_update.qemu_command passes repository-relative paths; extend it if external builds are needed
        raise SystemExit("error: NOS_BUILD_DIR must lie inside the repository for this runner")
    frozen, env = source_hash(), environment()
    qemu = shutil.which("qemu-system-x86_64", path=env["PATH"])
    if not qemu:
        raise RuntimeError("qemu-system-x86_64 not found")
    template = rsb.SNAKEOIL_VARS if args.enforcing else firmware()[1]
    if floor_records(template.read_bytes()):
        raise ValueError("the OVMF variable template already holds a floor")
    results, restore_error = [], None
    try:
        prepare(env)
        seeded = seed(env, qemu, template, args.enforcing)
        with ThreadPoolExecutor(args.jobs) as pool:
            results = list(pool.map(lambda name: (run_case if name in CASES else run_chain)(
                name, env, qemu, template, seeded, frozen), [ENFORCING] if args.enforcing else
                chosen(args.case, args.half)))
    finally:
        from build import build
        try:
            build()  # restore the normal artifacts, as tools/test.py does
        except Exception as exc:
            restore_error = exc
            print(f"error: restoring normal artifacts failed: {report_error(exc)}", file=sys.stderr)
    if restore_error is not None:
        return 2
    return 0 if results and all(report["passed"] for report in results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
