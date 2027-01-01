#!/usr/bin/env python3
"""Build the actual UEFI loader and ELF kernel; inspect artifacts and prepare ESP."""
from __future__ import annotations
import argparse
import json
import importlib.util
import os
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path
from build_users import path_remaps
from common import ROOT, BUILD, TARGET, environment, run_logged, save_json, sha256, source_hash
from gate_contract import M3_CASES, M3_USER_PAGE_CASES, M4_CASES
from m6c_faults import FAULT_CASES as M6C_FAULT_CASES
from m6_observer import LIVE_CASES, OBSERVER_CASES
from public_secret_scan import refuse_public_files
M5_CASES = ("service-errors", "device-rights", "async", "bad-descriptor", "used-id",
            "used-index", "used-short", "used-long", "used-status", "io-error", "timeout",
            "reset-timeout", "restart", "cpu-mmio", "cpu-dma", "cpu-pci", "no-device")
M6A_CASES = ("service-errors", "device-rights", "full", "write-error", "flush-error",
             "write-timeout", "flush-timeout", "reset-timeout", "no-flush", "readonly",
             "bad-descriptor", "used-write", "used-flush", "torn-tail", "corrupt-all",
             "stale-generation", "no-device", *(f"service-cut-{i}" for i in range(1, 7)),
             *(f"vm-cut-{i}" for i in range(1, 7)), "recover")
M6B_TIMEOUT_CASES = ("write-timeout", "flush-timeout", "reset-timeout", "write-poll-limit", "flush-poll-limit")
M6B_FAULT_CASES = ("write-error", "flush-error") + M6B_TIMEOUT_CASES + LIVE_CASES
M6B_CASES = ("recover", "errors", "full", "corrupt", "vm-cut-before-ack", "vm-cut-after-flush") + M6B_FAULT_CASES + tuple(OBSERVER_CASES)
M6C_CASES = ("recover", "errors", "full", "corrupt", "legacy", "vm-cut-before-rename", "vm-cut-after-rename") + M6C_FAULT_CASES + tuple(OBSERVER_CASES)
VOLUME_ARCHIVE_CASES = ("archive-export", "archive-restore", "archive-corrupt", "archive-conflict",
                        "archive-full", "archive-ustar",
                        # S09 test-only second disk (kernel feature test-volume-archive-device).
                        "archive-disk-export", "archive-disk-restore", "archive-disk-absent",
                        "archive-disk-small", "archive-disk-wrong", "archive-disk-cut", "archive-disk-verify",
                        # S09 O13 N38 slices 1 and 2: kernel write latch on the second disk.
                        "o13-latch", "o13-latch-0x44", "o13-offline", "o13-kill",
                        # S09 K5 per-disk admission fixtures on the second disk.
                        "k5",
                        # S09 R5 precondition: archive-disk-export under monotonic-clock.
                        "archive-disk-clock")
# S09 phase 3 L2 portal on the device-1 disk (docs/implementation/S09-L2-NATIVE-EXPORT.md).
VOLUME_L2_CASES = ("l2-export", "l2-restore", "l2-corrupt", "l2-used", "l2-restore-cut", "recover-l2-cut")
# U05-N1 settings app replaces volume-app in these cases (tools/run_settings.py).
VOLUME_SETTINGS_CASES = ("settings", "settings-recover")
# A2 content search app replaces volume-app in this case (kernel case 37, tools/run_search.py).
VOLUME_SEARCH_CASES = ("search",)
# S09 R5 destination stages on the device-1 disk (docs/implementation/S09-R5-DEST-FORMAT.md).
# RED_* stages are red controls: they must fail (raw exit 35) and never count as green.
VOLUME_DEST_RED_CASES = ("dest-format-red", "dest-grant-once-red", "dest-export-red", "dest-export-badseal")
VOLUME_DEST_NEGATIVE_CASES = ("dest-format-revoke", "dest-format-closed")
# dest-export (S09-DESTINATION-SERVICE.md 4.3, 7) boots a third dest process, the portal.
VOLUME_DEST_EXPORT_CASES = ("dest-export", "dest-export-red", "dest-export-tail", "dest-export-badseal",
                            "dest-export-2", "dest-restore", "dest-verify", "dest-full", "dest-full-verify")
VOLUME_DEST_PORTAL_FEATURES = frozenset(f"test-volume-{case}" for case in VOLUME_DEST_EXPORT_CASES)
VOLUME_DEST_CASES = ("dest-format", "dest-grant-once", "dest-export", "dest-export-tail", "dest-export-2", "dest-restore",
                     "dest-verify", "dest-full", "dest-full-verify", *VOLUME_DEST_RED_CASES, *VOLUME_DEST_NEGATIVE_CASES)
VOLUME_CASES = ("recover", "cut-data", "reset-data", "cut-table", "recover-cut", "corrupt", "foreign", "cut-txn",
                # S09 L2 install stages (plain volume-docs app, not the portal).
                "install", "install-recover", "install-cut",
                *VOLUME_ARCHIVE_CASES, *VOLUME_L2_CASES, *VOLUME_SETTINGS_CASES, *VOLUME_SEARCH_CASES, *VOLUME_DEST_CASES)
VOLUME_FEATURES = ("native-volume", *(f"test-volume-{case}" for case in VOLUME_CASES))
SUPERVISOR_CASES = ("crash", "denied", "parent-exit", "quota", "wait")
SUPERVISOR_FEATURES = ("native-supervisor", *(f"test-supervisor-{case}" for case in SUPERVISOR_CASES),
                       # K06 5d-2 §4: the same six cases on SMP through an explicit profile.
                       "native-smp-supervisor", *(f"test-smp-supervisor-{case}" for case in SUPERVISOR_CASES),
                       # FR-R02 #749 slice 1: single CPU only.
                       "test-supervisor-cycle-memory")
KEYRING_CASES = ("no-device", "stuck", "timeout", "restart", "requester-crash", "no-reset-ack")
KEYRING_FEATURES = ("native-keyring", *(f"test-keyring-{case}" for case in KEYRING_CASES))
UPDATE_FEATURES = ("native-update", "test-update-cut", "native-update-policy-probe")
# B03 P1 product trial loaders (ADR-B03-PRODUCT-TPM-20261217): TEST-signed slots, no floor writes.
PRODUCT_LOADERS = ("product-boot-test", "enroll-file-test", "product-tpm-fault-test", "product-cut-test",
                   "secure-boot-rule-test")
# The same decision in front of a product desktop image, which comes from a signed slot.
SIGNED_DESKTOP_LOADER = "signed-desktop-test"
# B04 TEST policy ingress loader: signers from a signed ESP policy envelope.
POLICY_LOADERS = ("policy-ingress-test",)
NETWORK_SYSTEM_FEATURES = ("native-system-net", "test-system-net-recover")
# H04-T3 link loss/reconnect test profiles (normal/nostatus share the first build).
NETWORK_LINK_FEATURES = ("test-system-net-link", "test-system-net-link-storm", "test-system-net-link-txdown",
                         "test-system-net-link-txdown2", "test-system-net-link-txctl")
TCP_SYSTEM_FEATURES = ("native-system-tcp", "test-system-tcp-recover")
MEMORY_FEATURES = ("native-memory", "native-memory-nx", "native-memory-guard", "native-memory-peer", "native-memory-oom")
# FR-N01 Friday candidate: the window session plus the resident DHCP network service.
# C4 TEST profiles add two IPC-only network clients (slots 9 and 10).
WINDOW_NET_CLIENT_FEATURES = ("test-window-session-net-resolve", "test-window-session-net-link")
# TEST: the product with a fixture in the place of Files and of two document apps.
WINDOW_DOCUMENTS_FEATURE = "test-window-session-documents"
# #1198 part D TEST: the product net profile with the fault-injection compositor (F12 = ud2).
WINDOW_RELINK_FEATURE = "test-window-session-net-relink"
# #1198 TEST: the product net profile whose settings service fails its first COMMIT
# (settings-volume feature test-write-fault); the only feature that builds that fault.
WINDOW_SETTINGS_FAULT_FEATURE = "test-window-session-net-settings-fault"
# ADR-AUTOMATIC-RESET-20261222 TEST: the product net profile whose session fails on its own.
WINDOW_FAILURE_FEATURE = "test-window-session-net-failure"
# #2287 TEST: the product net profile whose second clock also runs without KVM and gets false interrupts.
WINDOW_CLOCK_FEATURE = "test-window-session-net-second-clock"
# ADR-SERVICE-RECOVERY-20261222 TEST: the product net profile with host-chosen process faults.
# It takes the product loader, because the comparison with the product image needs an equal one.
WINDOW_RECOVERY_FEATURE = "test-window-session-net-recovery"
WINDOW_RECOVERY_MARKER = b"RECOVERY:T0:"
# BYUF TEST: the product net profile with the project service, its key state and a probe client.
WINDOW_PROJECTS_FEATURES = ("test-window-session-projects", "test-window-session-projects-end",
                            "test-window-session-projects-files", "test-window-session-projects-files-end",
                            "test-window-session-projects-files-shell", "test-window-session-projects-files-closed")
# TEST leaf: the two gates of an unlock; its init leaves the keys to the kernel fixture.
WINDOW_KEY_GATES_FEATURE = "test-window-session-key-gates"
WINDOW_PROJECTS_FEATURES += (WINDOW_KEY_GATES_FEATURE,)
# The release that the installation medium puts on the disk: the net profile behind a sign-in.
WINDOW_PRODUCT_FEATURE = "native-window-session-product"
# The recovery image (issue #1832): the product without network, apps and sessions.
WINDOW_RECOVERY_IMAGE_FEATURE = "native-window-session-recovery"
# The desktop to try from a USB drive (#667): the net profile with its volume in memory. Only the
# ordinary loader starts it, which knows no update store and no TPM.
WINDOW_TRY_FEATURES = ("native-window-session-try", "native-window-session-try-keyboard")
# TEST leaf: that release with the orders of the runner, over a disposable virtual TPM.
WINDOW_SIGN_IN_FEATURE = "test-window-session-sign-in"
WINDOW_SIGN_IN_MARKER = b"TEST:SIGN_IN:ORDER:HERE:"
# TEST leaf: the recovery image with the same orders.
WINDOW_RECOVERY_TEST_FEATURE = "test-window-session-recovery"
# Issue 1623, TEST: an installer start with a probe in the place of the installer.
WINDOW_INSTALLER_FEATURE = "test-window-session-installer"
WINDOW_NET_FEATURES = ("native-window-session-net", WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE, *WINDOW_TRY_FEATURES, "native-window-session-qsim", WINDOW_DOCUMENTS_FEATURE, WINDOW_SIGN_IN_FEATURE, WINDOW_RECOVERY_TEST_FEATURE, *WINDOW_NET_CLIENT_FEATURES,
                       WINDOW_RELINK_FEATURE, WINDOW_SETTINGS_FAULT_FEATURE, WINDOW_FAILURE_FEATURE, WINDOW_CLOCK_FEATURE,
                       WINDOW_RECOVERY_FEATURE, WINDOW_INSTALLER_FEATURE, *WINDOW_PROJECTS_FEATURES)
# The range that `KERNEL_LEN` of boot-protocol reserves; a test compares the three places.
KERNEL_START, KERNEL_END = 0x2000000, 0x3FFF000
PRODUCT_DISPLAY_FEATURES = ("native-window-session-net", WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE)
WINDOW_FEATURES = (*WINDOW_NET_FEATURES, "native-window-session", "native-window-session-probe", "native-window-session-hidpi", "native-window-session-hidpi-probe", "native-session-route", "session-xhci-hid", "test-window-session-ps2-late", "test-window-session-readonly", "test-window-session-readonly-mode")
# B02 K1: the window session with the volume principal as the only KEY1 client.
WINDOW_FEATURES += ("native-window-session-keystate", "native-window-session-auth", "native-window-session-keylock")
# U04 S3 (#1309): TEST leaf with the ASSIST_READ broker and the 0xD5 check.
WINDOW_FEATURES += ("test-window-session-assist",)
# TEST leaf (#1717): the kernel decides whether `window-entry` or the desktop has the console.
WINDOW_CONSOLE_FEATURE = "test-window-session-console"
WINDOW_FEATURES += (WINDOW_CONSOLE_FEATURE,)
# TEST leaf: the AUTH process enrols and unlocks over a disposable virtual TPM.
WINDOW_AUTH_FEATURES = ("native-window-session-auth", "test-window-session-auth-tpm")
WINDOW_FEATURES += WINDOW_AUTH_FEATURES[1:]
WINDOW_AUTH_FEATURES += (WINDOW_KEY_GATES_FEATURE, WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE, WINDOW_SIGN_IN_FEATURE,
                         WINDOW_RECOVERY_TEST_FEATURE)
MATERIAAL_FEATURES = (*WINDOW_FEATURES, "native-system-materiaal", "native-system-materiaal-probe", "test-system-materiaal-recover", "test-system-materiaal-scale200")
# P04 box 5: the only stages whose nas-volume carries the TEST-only Io fault.
NAS_VOLUME_FAULT_FEATURES = ("test-system-nas-fault-purge", "test-system-nas-fault-commit")
NAS_FEATURES = ("native-system-nas-probe", "test-system-nas-recover", "test-system-nas-interrupt", "test-system-nas-repair", "test-system-nas-offline", "test-system-nas-resume", "test-system-nas-revoke-interrupt", "test-system-nas-revoke-repair", *NAS_VOLUME_FAULT_FEATURES, "test-system-nas-admin-unbound", "test-system-nas-admin-locked", "test-system-nas-recover-other-user", "test-system-nas-overview", "test-system-nas-overview-unbound", "test-system-nas-invite-refusal", "test-system-nas-key1-spoof")
# A03 KS (#536, B I4b): TEST issuer cases, one case per build, in no product list.
TASK_GRANT_KS_FEATURES = ("test-task-grant-volume-ks1", "test-task-grant-volume-ks1-n5b", "test-task-grant-volume-ks1-n15", "test-task-grant-volume-ks3", "test-task-grant-volume-ks4", "test-task-grant-volume-ks5", "test-task-grant-volume-ks-i5", "test-task-grant-volume-ks-i5-fault", "test-task-grant-volume-ks-i1a-forged")
TASK_GRANT_VOLUME_FEATURES = ("native-task-grant-volume", "test-task-grant-volume-denied", "test-task-grant-volume-session-observe", "test-task-grant-volume-ask", "test-task-grant-volume-ask-denied", "test-task-grant-volume-ask-timeout", "test-task-grant-volume-ask-unowned", "test-task-grant-volume-helper-same-session", "test-task-grant-volume-ask-helper-same-session", *TASK_GRANT_KS_FEATURES)
RANDOM_FEATURES = ("native-system-random", "test-system-random-sdk", "test-system-random-unknown", "test-system-random-wrong-caller")
IMAGE_FEATURES = ("native-system-images",)
# S09 R5 (S09-R5-DEST-FORMAT.md section 4): the reserved destination-stage prefix.
DEST_PROFILE_PREFIX = "test-volume-dest-"
DEST_NEGATIVE_FEATURES = frozenset(("test-volume-dest-format-red",
                                    "test-volume-dest-format-revoke",
                                    "test-volume-dest-format-closed",
                                    "test-volume-dest-grant-once-red",
                                    "test-volume-dest-export-red",
                                    "test-volume-dest-export-badseal"))


def validate_dest_negative_profile(kernel_feature):
    """Keep the red and check-1a negative boots separate at the build entry."""
    parts = tuple(part.strip() for part in (kernel_feature or "").split(","))
    if DEST_NEGATIVE_FEATURES.intersection(parts) and len(parts) != 1:
        raise ValueError("dest-format red, revoke and closed require a single-feature build")


def dest_service_features(kernel_feature):
    """Cargo features of services/destination-native for one kernel profile.

    The fixed test destination ID (`test-dest-id`) exists only for a
    `test-volume-dest-*` profile build; every other profile is refused, since
    the ring-3 crate cannot see kernel features itself.
    """
    if not dest_profile(kernel_feature):
        raise SystemExit(f"destination-native test-dest-id refused for profile {kernel_feature!r}")
    return ("test-dest-id",)


def dest_example_features(kernel_feature):
    """The negative ring-3 code is absent from green and red profile builds."""
    base = "destination-native/" + dest_service_features(kernel_feature)[0]
    if kernel_feature in ("test-volume-dest-format-revoke", "test-volume-dest-format-closed"):
        return base + ",facility-loss-test"
    if kernel_feature in ("test-volume-dest-export", "test-volume-dest-export-red"):
        return base + ",export-test"
    # Each further export stage builds only its own ring-3 variant.
    stage = {"test-volume-dest-export-tail": "tail", "test-volume-dest-export-badseal": "badseal",
             "test-volume-dest-export-2": "second", "test-volume-dest-restore": "restore",
             "test-volume-dest-verify": "verify", "test-volume-dest-full": "full",
             "test-volume-dest-full-verify": "full-verify"}.get(kernel_feature)
    if stage:
        return base + ",export-test,export-" + stage
    return base


def dest_profile(kernel_feature):
    name = kernel_feature or ""
    return name.startswith(DEST_PROFILE_PREFIX) and name != DEST_PROFILE_PREFIX


def refuse_dest_dialog(kernel_feature, extra_env, environ):
    """B's D3: the test-only dest-dialog and dest-portal ELFs reach only a
    `test-volume-dest-*` kernel.

    Checked in both the builder's own env and the inherited environment, since
    the kernel build sees their union.
    """
    for name in ("NOS_DEST_DIALOG_ELF", "NOS_DEST_PORTAL_ELF"):
        if not dest_profile(kernel_feature) and any(name in env for env in (extra_env or {}, environ)):
            raise SystemExit(f"{name} refused for profile {kernel_feature!r}")
SYSTEM_CLOCK_FEATURES = ("native-system-clock",)
POWER_SYSTEM_FEATURES = ("native-system-power", "test-system-power-flush-error", "test-system-power-flush-timeout", "test-system-s3", "test-system-s3-reinit", "test-system-s3-held-completion")
# H05-T5c: virtio-blk re-init after the wake and its labelled quarantine injections.
POWER_SYSTEM_FEATURES += ("test-system-s3-blk-reinit", "test-system-s3-blk-reinit-busy", "test-system-s3-blk-reinit-identity",
                          "test-system-s3-blk-reinit-capacity", "test-system-s3-blk-reinit-no-reset-ack")
# H05-T5d A7: LOCK kept busy (-8), SUSPEND -25, then S5.
POWER_SYSTEM_FEATURES += ("test-system-s3-lock-busy",)
# B01-LOCK (ADR-KEYRING-LOCK-20261126): syscall 0x92 and its labelled fixture.
LOCK_SYSTEM_FEATURES = ("native-system-lock", "test-system-lock", "test-system-lock-noscrub", "test-system-lock-exit",
                        "test-system-s3-lock-noscrub")
POWER_SYSTEM_FEATURES += LOCK_SYSTEM_FEATURES
# Every S3 profile builds the S3 TEST init (its LOCK caller); no other profile does.
# Computed after the LOCK features so the S3 noscrub red control is included.
S3_SYSTEM_FEATURES = tuple(feature for feature in POWER_SYSTEM_FEATURES if feature.startswith("test-system-s3"))
NETWORK_SERVICE_FEATURES = ("native-net-service", "test-net-service-client-exit", "test-net-service-revoke", "test-net-service-helper", "test-net-service-ai-deny", "test-net-service-ai-deny-leak", "test-net-service-baseline", "test-net-service-baseline-leak", "test-net-service-device-reset", "test-net-service-exhaustion", "test-net-service-port-sweep", "test-net-service-subgrant", "test-net-service-dhcp", "test-net-service-link", "test-net-service-slirp", "test-net-service-slirp-timeout", "test-net-service-slirp-truncated", "test-net-service-slirp-stale", "test-net-service-slirp-internet", "test-net-service-slirp-link")
# N03 TLS1 slice A TEST roster (K and B decisions on #1017).
TLS1_PROFILES = {
    "test-net-service-tls1": "tls1-fixture",
    "test-net-service-tls1-wrong-cert": "tls1-fixture",
    "test-net-service-tls1-wrong-name": "tls1-wrong-name",
    "test-net-service-tls1-wrong-pin": "tls1-wrong-pin",
    "test-net-service-tls1-no-time": "tls1-no-time",
    "test-net-service-tls1-bad-time-signature": "tls1-bad-time-signature",
}
TLS1_FEATURES = tuple(TLS1_PROFILES)
NETWORK_SERVICE_FEATURES += TLS1_FEATURES
SYSTEM_FEATURES = (*NETWORK_SERVICE_FEATURES, "native-cap-digest-bench", "native-system", "test-system-recover", "native-system-display-input", *NETWORK_SYSTEM_FEATURES, *NETWORK_LINK_FEATURES, *TCP_SYSTEM_FEATURES, *RANDOM_FEATURES, *IMAGE_FEATURES, *SYSTEM_CLOCK_FEATURES)
SYSTEM_FEATURES += POWER_SYSTEM_FEATURES
# B02-T4 (ADR-B02-KEY1-RELAY-20261123): the key-state relay cases and the red manifest case.
RELAY_FEATURES = ("test-system-keystate-relay", "test-system-keystate-relay-not-committed",
                  "test-system-keystate-relay-timeout", "test-system-keystate-relay-leak")
SYSTEM_FEATURES += RELAY_FEATURES
# PR 154 legacy SMP path (kernel/src/m2_legacy); every name enables native-smp-legacy and
# needs the smp-handoff loader. K06 native-smp* profiles use the default loader.
LEGACY_SMP_FEATURES = ("native-smp-legacy", "native-smp-legacy-m3", "native-smp-m3-exit", "native-smp-m3-tlb-reuse",
                       "native-smp-m3-lock-contention", "native-smp-m4", "native-smp-m4-revoke")
# H06-T3/T5/T7: the HW-INV profile and its terminal fixtures; each pairs with the hw-inventory loader.
HWINV_FEATURES = ("native-hw-inventory", "test-hwinv-panic", "test-hwinv-m2-fault", "test-hwinv-fail",
                  "test-hwinv-serial-timeout")
KERNEL_FEATURES = ["test-panic", "test-hang", "milestone-m2", "native-rtc", "native-hw-inventory",
                   "test-hwinv-panic", "test-hwinv-m2-fault", "test-hwinv-fail", "test-hwinv-serial-timeout",
                   "native-xhci-probe", "test-xhci-dma-fault", "test-xhci-no-dmar", "test-xhci-readonly-fault",
                   "native-virtio-snd-probe", "test-snd-fence-reinit", "test-snd-quarantine",
                   "native-smp-m3-ipc", "native-smp-m3-migrate", "test-smp-m3-canary",
                   "native-smp-m3-load", "native-smp-m3-soak", "native-smp-m4-quotas", "native-smp-qsim", "native-smp-m3-kill",
                   "native-smp-m3-unmap", "test-smp-m3-no-shootdown",
                   "test-smp-m3-recovery",
                   "native-smp", "test-smp-ap-stall", "test-smp-ap-mismatch", "test-smp-ap-nmi",
                   "native-acpi-s5", "test-acpi-s5-corrupt-dsdt", "test-acpi-s5-legacy-mode", "test-acpi-s5-enable-deaf",
                   "native-acpi-s3", "test-acpi-s3-corrupt-facs",
                   "test-acpi-s3-stale-token", "test-acpi-s3-unarmed-wake", "test-acpi-s3-facs-end",
                   *LEGACY_SMP_FEATURES,
                   "test-smp-ap-double-fault", "test-smp-ap-ipi-deaf", "test-smp-ap-shootdown-deaf",
                   "test-smp-shootdown-skipped", "test-smp-ap-timer-dead", "test-smp-lockdep-order", "test-smp-spin-irq-off", "test-smp-held-across-switch", "test-smp-double-run", "test-smp-resched-deaf", "test-smp-gs-user", "test-smp-gs-iret-fault", "test-smp-gs-nmi-user", "test-smp-shared-scratch", "test-smp-lock-in-handler", "test-smp-lockpair-order", "test-smp-icr-race", "test-smp-quarantine-lock-held", "test-smp-quarantine-lock-pending", "test-smp-quarantine-sched-busy", "test-smp-bsp-spin-irq-off", "test-smp-proc-shootdown-deaf", "test-smp-proc-no-shootdown", "test-smp-lock-stuck", "test-smp-serial-unlocked",
                   "test-smp-sync-stall", "test-smp-sync-slow", "test-smp-sync-lost-update",
                   "test-smp-clock-masked", "test-smp-clock-divisor", "test-smp-clock-other-cpu",
                   "test-smp-scratch-stall", "test-smp-scratch-slow", "native-smp-m3", "test-smp-m3-fault", "test-smp-m3-fpu-skip", "test-m2-ro", "test-m2-nx",
                   "test-m2-absent", "test-m2-kernel-fault", "test-m2-double-fault",
                   "milestone-m3", "test-m3-idle", "test-m3-syscall-spin", "test-m3-stray-interrupt", "test-m3-large-image", *(f"test-m3-{case}" for case in M3_CASES + M3_USER_PAGE_CASES),
                   "milestone-m4", *(f"test-m4-{case}" for case, _ in M4_CASES),
                   "milestone-m5", *(f"test-m5-{case}" for case in M5_CASES),
                   "milestone-m6a", *(f"test-m6a-{case}" for case in M6A_CASES),
                   "milestone-m6b", *(f"test-m6b-{case}" for case in M6B_CASES),
                   "milestone-m6c", *(f"test-m6c-{case}" for case in M6C_CASES), "graphics-g0", "native-qsim", "native-qsim-job",
                   "native-sdk-app", "test-sdk-app-denied", "native-ipc-wait", "test-ipc-wait-authority-change",
                   "native-task-grant", "test-task-grant-denied", "test-task-grant-fault",
                   *TASK_GRANT_VOLUME_FEATURES,
                   "native-tpm-crb", "test-tpm-crb-absent", *VOLUME_FEATURES, *SUPERVISOR_FEATURES,
                   *KEYRING_FEATURES, *MATERIAAL_FEATURES, *NAS_FEATURES, *UPDATE_FEATURES, *SYSTEM_FEATURES, *MEMORY_FEATURES, "native-fpu", "test-fpu-wait", "framebuffer", "native-display-probe", "native-system-display-input", "native-dispi-probe"]
KERNEL_FEATURES += ["test-security-key"]
SECURITY_KEY_MARKER = b"USB:KEY"
# L01 native SSE2 AI job (kept out of the shared list line to avoid merge collisions).
KERNEL_FEATURES += ["native-ai-job"]
# A03 K1c session principal TEST fixture (same reason).
KERNEL_FEATURES += ["test-session-principal"]
# U04 S3b: the same fixture with one ASSIST_READ grant and 0xD5.
KERNEL_FEATURES += ["test-session-assist", "test-session-assist-census"]
# H03 row 2 is a separate TEST manifest on the native-sdk-app base.
KERNEL_FEATURES += ["test-h03-audio-bootstrap"]
# H03 row 3: the same manifest plus scripted ring-3 IPC (own line, same reason).
KERNEL_FEATURES += ["test-h03-audio-ipc"]
# H03 row 4: saturated data ingress on the same manifest (own line, same reason).
KERNEL_FEATURES += ["test-h03-audio-full"]
# H03 row 5: the AUDIO right on the row-3 IPC case (own line, same reason).
KERNEL_FEATURES += ["test-h03-audio-right"]
# H03 row 6: broker-only PCM submission on the TEST profile.
KERNEL_FEATURES += ["test-h03-audio-pcm", "test-h03-audio-hda"]
# Kernel-only playback over Intel HD Audio (own line, same reason).
KERNEL_FEATURES += ["native-hda", "native-hda-beside"]
# Issue 1755: kernel-only NVMe disk fixture (own line, same reason).
KERNEL_FEATURES += ["native-nvme-probe", "native-nvme-probe-usb-off"]
# A first look at the disk of one computer, which BARYON_LOOK_TARGET names (kernel/src/m2/look.rs). It pairs with the
# loader of the inventory, which only starts the kernel and halts.
LOOK_FEATURE = "native-nvme-look"
LOOK_FEATURES = (LOOK_FEATURE, "test-look-no-answer", "test-look-no-stop")
KERNEL_FEATURES += LOOK_FEATURES
# Measures the TPM of one computer, whose key BARYON_TRIAL_EK_NAME names (kernel/src/m2/tpm_measure.rs). The same loader.
MEASURE_FEATURE = "native-tpm-measure"
KERNEL_FEATURES += [MEASURE_FEATURE]
# L01 S1 sealed artifact window (own line, same reason).
# R3c: the ring-3 fill sub-feature shares the artifact users, runner and manifest key.
# R4c: the weight-pool profile builds the same users plus its own reference digest.
ARTIFACT_FEATURES = ("native-ai-artifact", "native-ai-artifact-load", "native-ai-artifact-weights")
KERNEL_FEATURES += list(ARTIFACT_FEATURES)
# B02 box 2 slice 1: REL-05 S7 anchor_read over the CRB fixture (own line, same reason).
KERNEL_FEATURES += ["native-tpm-s7-anchor"]
# B02 box 2 slice 2: opt-in domain-0 compare-and-extend, still TEST-only.
KERNEL_FEATURES += ["test-tpm-s7-anchor-extend"]
# B02 box 2 slice 3: TEST fault injection for an ambiguous NV_Extend outcome.
KERNEL_FEATURES += ["test-tpm-s7-anchor-ambiguous"]
# B02 box 2 slice 4: TEST revocation of the caller's handle before NV_Extend.
KERNEL_FEATURES += ["test-tpm-s7-anchor-revoke"]
S7_EXTEND_FEATURES = ("test-tpm-s7-anchor-extend", "test-tpm-s7-anchor-ambiguous",
                      "test-tpm-s7-anchor-revoke")


def check_injection(kernel_feature, kernel: bytes) -> None:
    """The faults of window_faults.rs, the orders of window_sign_in.rs and the call for a security key are each in the
    kernel of their own TEST profile and in no other."""
    for features, marker in (((WINDOW_RECOVERY_FEATURE,), WINDOW_RECOVERY_MARKER),
                             ((WINDOW_SIGN_IN_FEATURE, WINDOW_RECOVERY_TEST_FEATURE), WINDOW_SIGN_IN_MARKER),
                             (("test-security-key",), SECURITY_KEY_MARKER)):
        expected = kernel_feature in features
        if (marker in kernel) != expected:
            raise ValueError(f"{marker.decode()} {'missing from' if expected else 'found in'} the kernel of {kernel_feature!r}")


def check_product_inputs(loader: Path, kernel: Path, users: list[str]) -> None:
    # A reused target directory can also contain unrelated TEST binaries.
    if not users:
        raise ValueError("No files to scan for product services")
    refuse_public_files((path.name, path) for path in (loader, kernel, *map(Path, users)))


def kernel_room(kernel_feature: str | None, segments: list[dict]) -> int:
    """Print what is left of the range. A product stops while there is still time to widen it (#1717)."""
    room = KERNEL_END - max(segment["page_end"] for segment in segments)
    print(f"Kernel range: {room >> 10} KiB left of {(KERNEL_END - KERNEL_START) >> 10} KiB")
    if kernel_feature in (*PRODUCT_DISPLAY_FEATURES, *WINDOW_TRY_FEATURES) and room < 1 << 20:
        raise ValueError("less than 1 MiB is left of the memory range of the kernel")
    return room


def inspect_elf(path):
    data = path.read_bytes()
    if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("not ELF64 little endian")
    kind, machine, version, entry, phoff, shoff, flags, ehsize, phsize, phnum, shsize, shnum, shstr = struct.unpack_from("<HHIQQQIHHHHHH", data, 16)
    if (kind, machine, version, ehsize, phsize) != (2, 62, 1, 64, 56) or not 1 <= phnum <= 64:
        raise ValueError("invalid ELF header")
    segments = []
    if phoff + phsize * phnum > len(data):
        raise ValueError("truncated program header table")
    for n in range(phnum):
        typ, fl, off, virt, phys, filesz, memsz, align = struct.unpack_from("<IIQQQQQQ", data, phoff + n * phsize)
        if typ not in (0, 1, 4, 6, 0x6474e551) or (typ == 0x6474e551 and fl & 1):
            raise ValueError("unsupported or executable metadata segment")
        if typ != 1 or memsz == 0:
            continue
        if not (filesz <= memsz and off + filesz <= len(data) and phys == virt and KERNEL_START <= virt < virt + memsz <= KERNEL_END and fl in (4, 5, 6) and align >= 4096 and align & (align-1) == 0 and off % align == virt % align):
            raise ValueError("invalid load segment")
        low, high = virt // 4096 * 4096, (virt + memsz + 4095) // 4096 * 4096
        if any(low < old["page_end"] and old["page_start"] < high for old in segments):
            raise ValueError("overlapping segment pages")
        segments.append(dict(flags=fl, offset=off, address=virt, filesz=filesz, memsz=memsz, page_start=low, page_end=high))
    if sum(s["flags"] == 5 and s["address"] <= entry < s["address"] + s["filesz"] for s in segments) != 1:
        raise ValueError("entry not in exactly one loaded RX segment")
    if shnum == 0 or shsize != 64 or shoff + shnum * shsize > len(data):
        raise ValueError("missing/invalid build-time section table")
    section_headers = [struct.unpack_from("<IIQQQQIIQQ", data, shoff + n * shsize) for n in range(shnum)]
    if shstr >= shnum:
        raise ValueError("invalid section name table")
    names_head = section_headers[shstr]
    names = data[names_head[4]:names_head[4]+names_head[5]]
    sections = []
    for section in section_headers:
        name = names[section[0]:].split(b"\0", 1)[0].decode("ascii", "strict")
        if section[2] & 2:
            if name not in (".text", ".rodata", ".data", ".bss"):
                raise ValueError(f"unexpected allocatable section {name}")
            if not any(s["address"] <= section[3] and section[3] + section[5] <= s["address"] + s["memsz"] for s in segments):
                raise ValueError(f"section outside load plan: {name}")
        if section[1] in (4, 6, 9, 11) and section[5]:
            raise ValueError(f"dynamic/relocation metadata: {name}")
        sections.append(dict(name=name, type=section[1], flags=section[2], size=section[5]))
    return dict(entry=entry, segments=segments, sections=sections)


def inspect_pe(path):
    data = path.read_bytes()
    if data[:2] != b"MZ" or len(data) < 64:
        raise ValueError("loader is not PE")
    pe = struct.unpack_from("<I", data, 60)[0]
    if data[pe:pe+4] != b"PE\0\0" or struct.unpack_from("<H", data, pe+4)[0] != 0x8664:
        raise ValueError("loader is not AMD64 PE")
    opt = pe+24
    if struct.unpack_from("<H", data, opt)[0] != 0x20b or struct.unpack_from("<H", data, opt+68)[0] != 10:
        raise ValueError("loader is not PE32+ EFI application")
    if struct.unpack_from("<II", data, opt+120) != (0, 0):
        raise ValueError("loader unexpectedly imports host DLLs")
    return {"format": "AMD64 PE32+", "subsystem": "EFI_APPLICATION", "imports": 0}


def native_smp_handoff_required(kernel_feature):
    """Only opt-in native SMP test profiles need the ACPI/MADT SMP handoff."""
    return bool(kernel_feature and any(
        part in LEGACY_SMP_FEATURES
        for part in kernel_feature.split(",")
    ))


def ensure_lockfile():
    """Cargo.lock is a fingerprinted input: create it before any fingerprint is taken."""
    if not (ROOT / "Cargo.lock").exists():
        run_logged(["cargo", "+1.101.0", "generate-lockfile"], "lockfile")


def build_network_service():
    """Build the ring-3 network service and client ELFs into private copies."""
    net_target = TARGET / "network-service"
    run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/network-service/build.py")],
               "build-network-service", extra_env={"CARGO_TARGET_DIR": str(net_target)})
    private = BUILD / "users/network-service"
    private.mkdir(parents=True, exist_ok=True)
    binaries = {}
    for name in ("service", "client"):
        source = net_target / f"x86_64-unknown-none/release/network-{name}"
        binary = private / f"network-{name}.elf"
        if binary.exists() or binary.is_symlink():
            if binary.is_symlink() or not binary.is_file() or binary.stat().st_nlink != 1:
                raise ValueError("linked or special network ELF output")
            binary.unlink()
        shutil.copy2(source, binary)
        binaries[f"network_{name}"] = binary
    return binaries


def build_settings_service(write_fault=False):
    """Build the resident settings service ELF (#1198 part D) into a private copy.
    `write_fault` only for WINDOW_SETTINGS_FAULT_FEATURE (TEST-only first-COMMIT Io)."""
    target = TARGET / ("settings-volume-fault" if write_fault else "settings-volume")
    run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/settings-volume/build.py"), "--bin", "settings-service",
                *(["--test-write-fault"] if write_fault else [])],
               "build-settings-service", extra_env={"CARGO_TARGET_DIR": str(target)})
    return private_elf(target, "settings-service")

def build_project_users():
    """Build the BYUF project service and its TEST client (WINDOW_PROJECTS_FEATURES only)."""
    target = TARGET / "project-service"
    for name in ("project-service", "project-probe"):
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/project-service/build.py"), "--bin", name],
                   f"build-{name}", extra_env={"CARGO_TARGET_DIR": str(target)})
    return {name: private_elf(target, name) for name in ("project-service", "project-probe")}

def private_elf(target, name):
    """Copy one release ELF to its own file under build/users, never through a link."""
    private = BUILD / "users" / name
    private.mkdir(parents=True, exist_ok=True)
    binary = private / f"{name}.elf"
    if binary.exists() or binary.is_symlink():
        if binary.is_symlink() or not binary.is_file() or binary.stat().st_nlink != 1:
            raise ValueError(f"linked or special {name} ELF output")
        binary.unlink()
    shutil.copy2(target / "x86_64-unknown-none/release" / name, binary)
    return binary


def build_qsim_job_user():
    """Build and gate the L02 qsim job ELF; return its kernel env and report."""
    output = BUILD / "users/qsim-job"
    run_logged([sys.executable, "-B", str(ROOT / "experiments/quantum/native/job/build.py"),
                "--output-dir", str(output), "--target-dir", str(TARGET / "qsim-job-user")],
               "build-qsim-job-user")
    report = json.loads((output / "build-report.json").read_text())
    if not report.get("passed") or sha256(output / "qsim-job-native.elf") != report["binary_sha256"]:
        raise ValueError("Native qsim job executable failed its artifact gate")
    return {"NOS_QSIM_JOB_ELF": str((output / "qsim-job-native.elf").resolve())}, report


def trial_name(loader_feature, kernel_feature=None):
    """The file with the name of the one computer of a trial installation (issue #2398), or None.

    No receipt, log or message contains the name or this path.
    """
    # A trial that was asked for with another or an empty setting must not become an ordinary loader.
    if any((key.startswith("BARYON_TRIAL") or key.endswith("TRIAL_EK_NAME"))
           and key not in ("BARYON_TRIAL_EK_NAME", "BARYON_TRIAL_COMPUTER") for key in os.environ):
        raise ValueError("The setting of a trial installation is BARYON_TRIAL_EK_NAME")
    if (value := os.environ.get("BARYON_TRIAL_EK_NAME")) is None:
        return None
    if not value:
        raise ValueError("BARYON_TRIAL_EK_NAME is empty")
    if loader_feature != SIGNED_DESKTOP_LOADER and kernel_feature != MEASURE_FEATURE:
        raise ValueError("BARYON_TRIAL_EK_NAME belongs only to the signed desktop loader")
    path = Path(value).resolve()
    if path.is_relative_to(ROOT.resolve()):
        raise ValueError("The name of the trial computer must lie outside the repository")
    try:
        name = path.read_bytes()
    except OSError:
        raise ValueError("The name of the trial computer cannot be read") from None
    # P-384 with SHA-384, or a SHA-256 name of RSA-2048 (0) or P-384 (1), as crates/update-core reads them.
    if len(name) != 50 or name[:2] != b"\0\x0c" and (
            name[:2] != b"\0\x0b" or name[34] > 1 or any(name[35:])):
        raise ValueError("The name of the trial computer has another form")
    return path


def trial_computer(trial):
    """The file with the devices of that computer (kernel/src/m2/computer.rs), or None: then both stops for
    physical computers stay. As private as the name: no receipt, log or message has a value of it or its path."""
    if (value := os.environ.get("BARYON_TRIAL_COMPUTER")) is None:
        return None
    if trial is None:
        raise ValueError("BARYON_TRIAL_COMPUTER belongs only to a trial installation")
    path = Path(value).resolve()
    if not value or path.is_relative_to(ROOT.resolve()):
        raise ValueError("The devices of the trial computer must be in a file outside the repository")
    try:
        text = path.read_bytes()
    except OSError:
        raise ValueError("The devices of the trial computer cannot be read") from None
    device = rb"[0-9a-f]{2}:[0-9a-f]{8}/"
    if not re.fullmatch(rb"(?:--:-{8}/|" + device + rb")" + device * 2 + rb"[0-9a-f]{16}", text):
        raise ValueError("The devices of the trial computer have another form")
    return path


def check_trial_drivers(features):
    """A second disk of the trial computer stays out of reach: the kernel has no SATA driver."""
    tree = subprocess.run(["cargo", "+1.101.0", "tree", "--locked", "-p", "os-kernel", "--target", "x86_64-unknown-none",
                           "--edges", "normal", "--prefix", "none", "--features", features],
                          cwd=ROOT, check=True, capture_output=True, text=True).stdout
    names = {line.split()[0] for line in tree.splitlines() if line.strip()}
    if "os-kernel" not in names or (found := {name for name in names if "ahci" in name or "sata" in name}):
        raise ValueError(f"The kernel of a trial installation has a SATA driver, or its parts are unknown: {sorted(found) if 'os-kernel' in names else 'unknown'}")


def build(loader_feature=None, kernel_feature=None, label="normal", image_version=None):
    # B04: either variable makes Cargo ignore the --config rustflags below, which drops the host-path remaps.
    ambient = [name for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS") if name in os.environ]
    if ambient:
        raise SystemExit(f"Unset {' and '.join(ambient)}: it replaces the kernel and loader rustflags, including the B04 path remaps")
    validate_dest_negative_profile(kernel_feature)
    ensure_lockfile()
    # Refuse a build whose source differs between the first compile and the manifest.
    # shortcut: equal start and end fingerprints miss an edit reverted mid-build;
    # build from a private source snapshot if this must bind the compiled bytes.
    source_at_start = source_hash()
    trial = trial_name(loader_feature, kernel_feature)
    # Beside another feature `trial_name` refuses the setting.
    if trial is None and MEASURE_FEATURE in (kernel_feature or "").split(","):
        raise ValueError(f"{MEASURE_FEATURE} works on one computer only: BARYON_TRIAL_EK_NAME must name its key")
    measured, trial = (trial, None) if kernel_feature == MEASURE_FEATURE else (None, trial)
    computer = trial_computer(trial)
    if native_smp_handoff_required(kernel_feature):
        if loader_feature not in (None, "smp-handoff"):
            raise ValueError("native SMP needs the matching SMP handoff loader")
        loader_feature = "smp-handoff"
    elif loader_feature == "smp-handoff":
        raise ValueError("SMP handoff loader requires a native SMP kernel")
    elif kernel_feature in WINDOW_FEATURES:
        # #1209 slice 1: the product image selects the best approved
        # mode; test profiles keep their fixed mode so their evidence is unchanged.
        wanted=("desktop-hidpi" if kernel_feature in ("native-window-session-hidpi", "native-window-session-hidpi-probe")
                else "desktop-product" if kernel_feature in (*PRODUCT_DISPLAY_FEATURES, *WINDOW_TRY_FEATURES, WINDOW_RECOVERY_FEATURE)
                else "desktop-phase-test" if kernel_feature == "test-window-session-auth-tpm"
                else "desktop-mode")
        signed = (loader_feature == SIGNED_DESKTOP_LOADER
                  and kernel_feature in (*PRODUCT_DISPLAY_FEATURES, WINDOW_FAILURE_FEATURE, WINDOW_RELINK_FEATURE,
                                         WINDOW_INSTALLER_FEATURE, WINDOW_KEY_GATES_FEATURE, WINDOW_SIGN_IN_FEATURE,
                                         WINDOW_RECOVERY_TEST_FEATURE))
        if loader_feature not in (None,wanted) and not signed:
            raise ValueError("Window session requires its matching desktop loader")
        loader_feature=SIGNED_DESKTOP_LOADER if signed else wanted
    elif kernel_feature == "native-dispi-probe":
        if loader_feature not in (None, "desktop-mode"):
            raise ValueError("DISPI mode-set fixture requires the 1280x720 desktop-mode loader")
        loader_feature = "desktop-mode"
    elif kernel_feature == "graphics-g0":
        if loader_feature not in (None, "graphics-g0"):
            raise ValueError("G0 requires its paired graphics loader")
        loader_feature = "graphics-g0"
    elif kernel_feature in ("framebuffer", "native-system-display-input", "native-display-probe", *MATERIAAL_FEATURES):
        if loader_feature not in (None, "framebuffer"):
            raise ValueError("Framebuffer transport requires its paired loader")
        loader_feature = "framebuffer"
    elif loader_feature in ("graphics-g0", "framebuffer", "desktop-mode", "desktop-hidpi", "desktop-product", SIGNED_DESKTOP_LOADER):
        raise ValueError("Graphics loader requires a matching framebuffer kernel")
    if kernel_feature not in HWINV_FEATURES and set(HWINV_FEATURES) & set((kernel_feature or "").split(",")):
        raise ValueError("native-hw-inventory is a single-feature profile")
    if set(LOOK_FEATURES) & set((kernel_feature or "").split(",")):
        if kernel_feature not in LOOK_FEATURES:
            raise ValueError(f"{LOOK_FEATURE} is a single-feature profile")
        if "BARYON_LOOK_TARGET" not in os.environ:
            raise ValueError(f"{LOOK_FEATURE} works on one computer only: BARYON_LOOK_TARGET must name it")
    if kernel_feature in (*HWINV_FEATURES, *LOOK_FEATURES, MEASURE_FEATURE):
        if loader_feature not in (None, "hw-inventory"):
            raise ValueError("native-hw-inventory requires the hw-inventory loader (SecureBoot handoff)")
        loader_feature = "hw-inventory"
    elif loader_feature == "hw-inventory":
        raise ValueError("hw-inventory loader requires the native-hw-inventory kernel")
    if kernel_feature in UPDATE_FEATURES:
        # B03: these update kernels are test profiles with explicit TEST anchors.
        wanted = "signed-policy-probe-test" if kernel_feature == "native-update-policy-probe" else "signed-boot-test"
        if loader_feature not in (None, wanted):
            raise ValueError(f"update test kernels require the {wanted} loader")
        loader_feature = wanted
        if image_version is None or not 1 <= image_version <= 2**32:
            raise ValueError("update kernels need an explicit --image-version")
    elif loader_feature == "signed-boot":
        raise ValueError("signed-boot has no configured policy; TEST fixtures require signed-boot-test")
    elif loader_feature == "signed-policy-probe-test":
        raise ValueError("signed-policy-probe-test requires native-update-policy-probe")
    elif image_version is not None:
        raise ValueError("--image-version applies to update kernels only")
    if loader_feature in ("tpm-loader-probe-test", "tpm-hauth-verify-test", "tpm-hauth-provision-test") and kernel_feature != "native-tpm-crb":
        raise ValueError(f"{loader_feature} requires the native-tpm-crb kernel")
    extra_env = None
    sdk_selection = os.environ.get("NOS_SDK_RUNTIME", "0")
    if sdk_selection not in ("0", "1"):
        raise ValueError("NOS_SDK_RUNTIME must be exactly 0 or 1")
    use_sdk = sdk_selection == "1" and kernel_feature is not None and "m6c" in kernel_feature
    document_selection = os.environ.get("NOS_DOCUMENT_SESSION", "0")
    if document_selection not in ("0", "1"):
        raise ValueError("NOS_DOCUMENT_SESSION must be exactly 0 or 1")
    use_document_session = document_selection == "1"
    if use_document_session and (not use_sdk or kernel_feature not in
                                ("milestone-m6c", "test-m6c-recover")):
        raise ValueError("Document session requires NOS_SDK_RUNTIME=1 and the M6c normal/recover fixture")
    # TEST only: Sheets gives the tree of its window to the compositor (run_table_editor.py --trees), and in the
    # sign-in profile the reader of the screen reads it (run_window_sign_in.py --case reader-window).
    trees_selection = os.environ.get("BARYON_OS_APP_TREES", "0")
    if trees_selection not in ("0", "1"):
        raise ValueError("BARYON_OS_APP_TREES must be exactly 0 or 1")
    app_trees = trees_selection == "1"
    if app_trees and os.environ.get("NOS_FORMAT_APP") != "table-editor" and kernel_feature != WINDOW_SIGN_IN_FEATURE:
        raise ValueError(f"BARYON_OS_APP_TREES requires NOS_FORMAT_APP=table-editor or {WINDOW_SIGN_IN_FEATURE}")
    # TEST only: Sheets asks for a document and forges every answer (run_window_sheets.py --ask).
    asking = os.environ.get("BARYON_OS_TEST_ASKING", "0") == "1"
    if asking and kernel_feature != WINDOW_RECOVERY_FEATURE:
        raise ValueError(f"BARYON_OS_TEST_ASKING requires {WINDOW_RECOVERY_FEATURE}")
    qsim_report = None
    if kernel_feature in NAS_FEATURES:
        from build_nas import build_users as build_nas_users
        extra_env, qsim_report = build_nas_users(volume_fault=kernel_feature in NAS_VOLUME_FAULT_FEATURES)
    elif kernel_feature in TASK_GRANT_VOLUME_FEATURES:
        from build_task_grant_volume import build_users as build_task_grant_volume_users
        extra_env, qsim_report = build_task_grant_volume_users()
    elif kernel_feature in MATERIAAL_FEATURES:
        from build_materiaal import build_users as build_materiaal_users
        extra_env, qsim_report = build_materiaal_users(
            probe=kernel_feature not in ("native-system-materiaal", *WINDOW_FEATURES),
            window_session=kernel_feature in WINDOW_FEATURES,
            fault_injection=kernel_feature in ("native-window-session-probe", "session-xhci-hid", "test-window-session-ps2-late", "native-window-session-hidpi-probe",
                                               "test-window-session-readonly", "test-window-session-readonly-mode",
                                               WINDOW_RELINK_FEATURE, WINDOW_INSTALLER_FEATURE),
            session_preview=kernel_feature == "native-session-route",
            # The two network test clients take the slots of these apps.
            image_viewer=kernel_feature in WINDOW_NET_FEATURES and kernel_feature not in WINDOW_NET_CLIENT_FEATURES,
            auth=kernel_feature in WINDOW_AUTH_FEATURES,
            auth_tpm_test=kernel_feature == "test-window-session-auth-tpm",
            assist=kernel_feature == "test-window-session-assist",
            console=kernel_feature == WINDOW_CONSOLE_FEATURE,
            sign_in=kernel_feature in (WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE, WINDOW_SIGN_IN_FEATURE,
                                       WINDOW_RECOVERY_TEST_FEATURE),
            try_session=kernel_feature in WINDOW_TRY_FEATURES,
            trial=trial is not None,
            project_keys=kernel_feature in WINDOW_PROJECTS_FEATURES and kernel_feature != WINDOW_KEY_GATES_FEATURE,
            installer=kernel_feature in WINDOW_NET_FEATURES and kernel_feature != WINDOW_INSTALLER_FEATURE,
            installer_test=kernel_feature == WINDOW_INSTALLER_FEATURE,
            document_close=kernel_feature == WINDOW_DOCUMENTS_FEATURE,
            app_trees=app_trees,
            asking=asking,
        )
        if kernel_feature == "native-window-session-qsim":
            job_env, qsim_report["qsim_job"] = build_qsim_job_user()
            extra_env.update(job_env)
        if kernel_feature in WINDOW_NET_FEATURES:
            from build_users import inspect_user
            users = build_network_service()
            for name in ("network_service", "network_client")[:2 if kernel_feature in WINDOW_NET_CLIENT_FEATURES else 1]:
                extra_env[f"NOS_{name.upper()}_ELF"] = str(users[name].resolve())
                qsim_report[name] = {"sha256": sha256(users[name]), "elf": inspect_user(users[name])}
            write_fault = kernel_feature == WINDOW_SETTINGS_FAULT_FEATURE
            settings = build_settings_service(write_fault)
            extra_env["NOS_SETTINGS_SERVICE_ELF"] = str(settings.resolve())
            # The product record stays {sha256, elf} (package_windows_qemu.py checks it exactly);
            # only the TEST build names its fault feature.
            qsim_report["settings_service"] = {"sha256": sha256(settings), "elf": inspect_user(settings),
                                               **({"test_features": ["test-write-fault"]} if write_fault else {})}
        if kernel_feature == WINDOW_DOCUMENTS_FEATURE:
            target = TARGET / "document-probe"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/volume-docs/build.py"), "--document-probe"],
                       "build-document-probe", extra_env={"CARGO_TARGET_DIR": str(target)})
            probe = private_elf(target, "document-probe")
            extra_env["NOS_DOCUMENT_PROBE_ELF"] = str(probe.resolve())
            qsim_report["document_probe"] = {"sha256": sha256(probe), "elf": inspect_user(probe)}
        if kernel_feature in WINDOW_PROJECTS_FEATURES:
            for name, binary in build_project_users().items():
                extra_env[f"NOS_{name.upper().replace('-', '_')}_ELF"] = str(binary.resolve())
                qsim_report[name.replace("-", "_")] = {"sha256": sha256(binary), "elf": inspect_user(binary)}
    elif kernel_feature == "native-display-probe":
        from run_display_probe import build_users as build_display_users
        extra_env, qsim_report = build_display_users()
    elif kernel_feature in MEMORY_FEATURES:
        from run_memory import build_users as build_memory_users
        extra_env, qsim_report = build_memory_users()
    elif kernel_feature in ("native-fpu", "test-fpu-wait"):
        from run_fpu import build_users as build_fpu_users
        extra_env, qsim_report = build_fpu_users()
    elif kernel_feature == "native-ai-job":
        from run_fpu import build_users as build_fpu_users, private_path
        from build_users import inspect_user
        extra_env, canary = build_fpu_users()
        output = private_path(BUILD / "users/ai-job")
        output.mkdir(parents=True, exist_ok=True)
        for name in ("ai-job-native.elf", "build-report.json"):
            private_path(output / name)  # Refuse bad existing outputs before Cargo.
        for suffix in (".stdout.txt", ".stderr.txt", ".json"):
            # shortcut: checked before the child only; race-free writes need run_logged in protected common.py.
            private_path(BUILD / "logs" / f"build-ai-job-user{suffix}")
        run_logged([sys.executable, "-B", str(ROOT / "experiments/ai/native-job/build.py"),
                    "--output-dir", str(output), "--target-dir", str(TARGET / "ai-job-user")],
                   "build-ai-job-user")
        job = json.loads((output / "build-report.json").read_text())
        if job.get("passed") is not True or sha256(output / "ai-job-native.elf") != job.get("binary_sha256"):
            raise ValueError("Native AI job executable failed its artifact gate")
        extra_env = {"NOS_FPU_B_ELF": extra_env["NOS_FPU_B_ELF"],
                     "NOS_AI_JOB_ELF": str((output / "ai-job-native.elf").resolve())}
        qsim_report = {"job": job, "canary": canary, "job_elf": inspect_user(output / "ai-job-native.elf")}
    elif kernel_feature in ARTIFACT_FEATURES:
        from run_ai_artifact import build_users as build_artifact_users
        extra_env, qsim_report = build_artifact_users(weights=kernel_feature == "native-ai-artifact-weights")
    elif kernel_feature in ("native-qsim", "native-smp-qsim", "native-smp-m3-soak"):
        output = BUILD / "users/qsim"
        run_logged([sys.executable, "-B", str(ROOT / "experiments/quantum/native/build.py"),
                    "--output-dir", str(output), "--target-dir", str(TARGET / "qsim-user")],
                   "build-qsim-user")
        qsim_report = json.loads((output / "build-report.json").read_text())
        if not qsim_report.get("passed") or sha256(output / "qsim-native-probe.elf") != qsim_report["binary_sha256"]:
            raise ValueError("Native qsim executable failed its artifact gate")
        extra_env = {"NOS_QSIM_ELF": str((output / "qsim-native-probe.elf").resolve())}
    elif kernel_feature == "native-qsim-job":
        extra_env, qsim_report = build_qsim_job_user()
    elif kernel_feature in ("native-ipc-wait", "test-ipc-wait-authority-change", "native-tpm-crb", "test-tpm-crb-absent",
                           "native-tpm-s7-anchor", *S7_EXTEND_FEATURES):
        from build_users import inspect_user
        app_target = TARGET / "ipc-wait-app"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/ipc-wait-probe/build.py")],
                   "build-ipc-wait-app", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app = app_target / "x86_64-unknown-none/release/ipc-wait-probe"
        qsim_report = {"app_sha256": sha256(app), "app_elf": inspect_user(app)}
        extra_env = {"NOS_SDK_APP_ELF": str(app.resolve()),
                     "NOS_SDK_SERVICE_ELF": str(app.resolve())}
    elif kernel_feature in ("native-sdk-app", "test-sdk-app-denied", "test-h03-audio-bootstrap",
                            "test-h03-audio-ipc", "test-h03-audio-full", "test-h03-audio-right",
                            "test-h03-audio-pcm", "test-h03-audio-hda"):
        from build_users import inspect_user
        app_target = TARGET / "sdk-app"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/catalog-read/build.py")],
                   "build-sdk-example", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app = app_target / "x86_64-unknown-none/release/catalog-read"
        service = app_target / "x86_64-unknown-none/release/catalog-read-service"
        qsim_report = {
            "app_sha256": sha256(app), "app_elf": inspect_user(app),
            "service_sha256": sha256(service), "service_elf": inspect_user(service),
        }
        extra_env = {
            "NOS_SDK_APP_ELF": str(app.resolve()),
            "NOS_SDK_SERVICE_ELF": str(service.resolve()),
        }
        if kernel_feature in ("test-h03-audio-ipc", "test-h03-audio-full", "test-h03-audio-right",
                              "test-h03-audio-pcm", "test-h03-audio-hda"):
            # Broker and both clients run the scripted M4 IPC probe.
            from build_users import build_users
            ipc = build_users("ipc")
            qsim_report.update({"ipc_sha256": sha256(ipc), "ipc_elf": inspect_user(ipc)})
            extra_env["NOS_IPC_ELF"] = str(ipc.resolve())
    elif kernel_feature in ("native-task-grant", "test-task-grant-denied", "test-task-grant-fault"):
        from build_users import inspect_user
        app_target = TARGET / "sdk-task-grant"
        # Only this profile's broker gets the unscoped FIXTURE paths (A03 Q4).
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/task-grant-broker/build.py"),
                    "--fixture-profile"],
                   "build-task-grant-example", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app = app_target / "x86_64-unknown-none/release/task-grant-client"
        service = app_target / "x86_64-unknown-none/release/task-grant-broker"
        qsim_report = {
            "app_sha256": sha256(app), "app_elf": inspect_user(app),
            "service_sha256": sha256(service), "service_elf": inspect_user(service),
        }
        extra_env = {
            "NOS_SDK_APP_ELF": str(app.resolve()),
            "NOS_SDK_SERVICE_ELF": str(service.resolve()),
        }
    elif kernel_feature == "test-security-key":
        # One probe ELF is the key service and its client; DATA word 32 selects.
        from build_users import inspect_user
        app_target = TARGET / "security-key-probe"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/security-key-probe/build.py")],
                   "build-security-key-probe", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app = app_target / "x86_64-unknown-none/release/security-key-probe"
        qsim_report = {"app_sha256": sha256(app), "app_elf": inspect_user(app)}
        extra_env = {"NOS_SDK_APP_ELF": str(app.resolve()), "NOS_SDK_SERVICE_ELF": str(app.resolve())}
    elif kernel_feature in ("test-session-principal", "test-session-assist", "test-session-assist-census"):
        # One probe ELF serves all four roles (S, O, A, H); DATA word 0 selects.
        from build_users import inspect_user
        app_target = TARGET / "session-probe"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/session-probe/build.py")],
                   "build-session-probe", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app = app_target / "x86_64-unknown-none/release/session-probe"
        qsim_report = {"app_sha256": sha256(app), "app_elf": inspect_user(app)}
        extra_env = {
            "NOS_SDK_APP_ELF": str(app.resolve()),
            "NOS_SDK_SERVICE_ELF": str(app.resolve()),
        }
    elif kernel_feature in SYSTEM_FEATURES:
        from build_users import inspect_user
        binaries = {}
        # These are ordinary freestanding ring-3 programs. Their existing
        # builders keep each linker/portable-crypto contract and an isolated
        # target directory; the kernel receives only the inspected ELFs.
        for component, package, names in (
            ("system", "system", ("init", "app", "worker")),
            ("keyring", "keyring", ("service",)),
            ("volume", "volume-docs", ("service",)),
        ):
            component_target = TARGET / f"system-{component}"
            command = [sys.executable, "-B", str(ROOT / f"sdk/examples/{package}/build.py")]
            if package == "system" and kernel_feature in SYSTEM_CLOCK_FEATURES:
                command.append("--native-clock")
            if package == "system" and kernel_feature in S3_SYSTEM_FEATURES:
                command.append("--test-system-s3")
            if package == "keyring" and kernel_feature == "test-system-lock-exit":
                command.append("--exit-before-lock")
            run_logged(command,
                       f"build-system-{component}",
                       extra_env={"CARGO_TARGET_DIR": str(component_target)})
            for name in names:
                binary = component_target / f"x86_64-unknown-none/release/{component}-{name}"
                binaries[f"{component}_{name}"] = binary
        if kernel_feature in NETWORK_SYSTEM_FEATURES + NETWORK_LINK_FEATURES + TCP_SYSTEM_FEATURES:
            probe = "tcp-probe" if kernel_feature in TCP_SYSTEM_FEATURES else "net-probe"
            link = kernel_feature in NETWORK_LINK_FEATURES
            net_target = TARGET / f"system-{probe}{'-link' if link else ''}"
            run_logged([sys.executable, "-B", str(ROOT / f"sdk/examples/{probe}/build.py"), *(["--link"] if link else [])],
                       "build-system-net-probe", extra_env={"CARGO_TARGET_DIR": str(net_target)})
            binaries["net_probe"] = net_target / f"x86_64-unknown-none/release/{probe}"
        if kernel_feature in NETWORK_SERVICE_FEATURES:
            binaries.update(build_network_service())
        if kernel_feature in TLS1_FEATURES:
            profile = TLS1_PROFILES[kernel_feature]
            tls_target = TARGET / f"tls-principal-{profile}"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/tls-principal/build.py"), profile],
                       "build-tls-principal", extra_env={"CARGO_TARGET_DIR": str(TARGET)})
            for name, binary in (("tls_principal", "tls-principal"), ("tls1_consumer", "tls1-consumer")):
                binaries[name] = tls_target / f"x86_64-unknown-none/release/{binary}"
        if kernel_feature in RANDOM_FEATURES + IMAGE_FEATURES:
            package="random-probe" if kernel_feature in RANDOM_FEATURES else "image-probe"
            probe_target=TARGET / ("random-probe-app" if package=="random-probe" else "system-image-probe")
            run_logged([sys.executable,"-B",str(ROOT / f"sdk/examples/{package}/build.py")],"build-system-"+package,extra_env={"CARGO_TARGET_DIR":str(probe_target)})
            binaries[package.replace("-","_")]=probe_target / f"x86_64-unknown-none/release/{package}"
        qsim_report = {name: {"sha256": sha256(path), "elf": inspect_user(path)}
                       for name, path in binaries.items()}
        extra_env = {f"NOS_{name.upper()}_ELF": str(path.resolve())
                     for name, path in binaries.items()}
    elif kernel_feature in VOLUME_FEATURES:
        from build_users import inspect_user
        volume_target = TARGET / "volume-docs"
        volume_args = ["--r5-portal"] if kernel_feature in VOLUME_DEST_PORTAL_FEATURES else []
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/volume-docs/build.py"), *volume_args],
                   "build-volume-docs", extra_env={"CARGO_TARGET_DIR": str(volume_target)})
        app = volume_target / "x86_64-unknown-none/release/volume-app"
        service = volume_target / "x86_64-unknown-none/release/volume-service"
        if kernel_feature in (f"test-volume-{case}" for case in VOLUME_ARCHIVE_CASES):
            # S09 portal app (separate target dir); the service stays the normal build.
            # opt-level "s": with the ustar export linked in, opt-level 3 text
            # exceeds the 64 KiB app text bound of the volume-docs linker script.
            portal_target = TARGET / "volume-docs-portal"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/volume-docs/build.py"),
                        "--archive-portal"], "build-volume-docs-portal",
                       extra_env={"CARGO_TARGET_DIR": str(portal_target),
                                  "CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"})
            app = portal_target / "x86_64-unknown-none/release/volume-app"
        elif kernel_feature in (f"test-volume-{case}" for case in VOLUME_L2_CASES):
            # S09 phase 3 L2 portal (separate target dir, same opt-level reason).
            portal_target = TARGET / "volume-docs-l2portal"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/volume-docs/build.py"),
                        "--l2-portal"], "build-volume-docs-l2portal",
                       extra_env={"CARGO_TARGET_DIR": str(portal_target),
                                  "CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"})
            app = portal_target / "x86_64-unknown-none/release/volume-app"
        elif kernel_feature in (f"test-volume-{case}" for case in VOLUME_SETTINGS_CASES):
            # U05-N1 settings app (own workspace and target dir); same volume service.
            settings_target = TARGET / "settings-volume"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/settings-volume/build.py")],
                       "build-settings-volume", extra_env={"CARGO_TARGET_DIR": str(settings_target)})
            app = settings_target / "x86_64-unknown-none/release/settings-app"
        elif kernel_feature in (f"test-volume-{case}" for case in VOLUME_SEARCH_CASES):
            # A2 search app (own workspace and target dir); same volume service (SEARCH = 24).
            search_target = TARGET / "search-volume"
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/search-volume/build.py")],
                       "build-search-volume", extra_env={"CARGO_TARGET_DIR": str(search_target)})
            app = search_target / "x86_64-unknown-none/release/search-app"
        qsim_report = {
            "app_sha256": sha256(app), "app_elf": inspect_user(app),
            "service_sha256": sha256(service), "service_elf": inspect_user(service),
        }
        extra_env = {
            "NOS_VOLUME_APP_ELF": str(app.resolve()),
            "NOS_VOLUME_SERVICE_ELF": str(service.resolve()),
        }
        if dest_profile(kernel_feature):
            # S09 R5: the destination service and the test-only dialog (B's D3);
            # their Cargo features come only from dest_service_features (G1).
            dest_target = TARGET / "destination"
            features = dest_example_features(kernel_feature)
            run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/destination/build.py"),
                        "--features", features], "build-destination",
                       extra_env={"CARGO_TARGET_DIR": str(dest_target)})
            portal = ("portal",) if "export-test" in features else ()
            for name in ("service", "dialog", *portal):
                binary = dest_target / f"x86_64-unknown-none/release/dest-{name}"
                qsim_report.update({f"dest_{name}_sha256": sha256(binary), f"dest_{name}_elf": inspect_user(binary)})
                extra_env[f"NOS_DEST_{name.upper()}_ELF"] = str(binary.resolve())
    elif kernel_feature in SUPERVISOR_FEATURES:
        from build_users import inspect_user
        supervisor_target = TARGET / "supervisor"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/supervisor/build.py")],
                   "build-supervisor", extra_env={"CARGO_TARGET_DIR": str(supervisor_target)})
        binaries = {name: supervisor_target / f"x86_64-unknown-none/release/k05-{name}"
                    for name in ("supervisor", "worker", "client")}
        qsim_report = {f"{name}_sha256": sha256(path) for name, path in binaries.items()}
        qsim_report.update({f"{name}_elf": inspect_user(path) for name, path in binaries.items()})
        extra_env = {f"NOS_{name.upper()}_ELF": str(path.resolve()) for name, path in binaries.items()}
    elif kernel_feature in UPDATE_FEATURES:
        from build_users import inspect_user
        update_target = TARGET / "update"
        command = [sys.executable, "-B", str(ROOT / "sdk/examples/update/build.py")]
        if kernel_feature == "native-update-policy-probe":
            command.append("--policy-envelope-probe")
        run_logged(command,
                   "build-update-service", extra_env={"CARGO_TARGET_DIR": str(update_target)})
        service = update_target / "x86_64-unknown-none/release/update-service"
        qsim_report = {"service_sha256": sha256(service), "service_elf": inspect_user(service),
                       "image_version": image_version}
        extra_env = {"NOS_UPDATE_SERVICE_ELF": str(service.resolve()),
                     "NOS_IMAGE_VERSION": str(image_version)}
    elif kernel_feature in KEYRING_FEATURES:
        from build_users import inspect_user
        keyring_target = TARGET / "keyring"
        run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/keyring/build.py")],
                   "build-keyring", extra_env={"CARGO_TARGET_DIR": str(keyring_target)})
        binaries = {name: keyring_target / f"x86_64-unknown-none/release/keyring-{name}"
                    for name in ("service", "app")}
        qsim_report = {f"{name}_sha256": sha256(path) for name, path in binaries.items()}
        qsim_report.update({f"{name}_elf": inspect_user(path) for name, path in binaries.items()})
        extra_env = {f"NOS_KEYRING_{name.upper()}_ELF": str(path.resolve()) for name, path in binaries.items()}
    # --- A-FMT-1 format-app shell (begin) ---------------------------------
    # Opt-in NOS_FORMAT_APP=<app> swaps only the calculator slot image of the
    # window-session probe; the kernel manifest, its six app grants and the
    # other images are unchanged. Runners: tools/run_image_viewer.py,
    # tools/run_table_editor.py, tools/run_diagnostics_help.py and tools/run_download_portal.py.
    format_apps = {"image-viewer": "image-viewer-app", "table-editor": "table-editor-app",
                   "diagnostics-help": "diagnostics-help-app", "download-portal": "download-portal-app"}
    format_app = os.environ.get("NOS_FORMAT_APP", "")
    if format_app:
        if format_app not in format_apps or kernel_feature != "native-window-session-probe":
            raise ValueError(f"NOS_FORMAT_APP must be one of {sorted(format_apps)} and requires "
                             "--kernel-feature native-window-session-probe")
        from build_users import inspect_user
        binary = format_apps[format_app]
        app_target = TARGET / f"format-{format_app}"
        # The product apps start empty; this test slot has no document to open.
        content = {"image-viewer": ["--test-picture"], "table-editor": ["--sample"]}.get(format_app, [])
        if app_trees:
            content.append("--send-trees")
        run_logged([sys.executable, "-B", str(ROOT / f"sdk/examples/{format_app}/build.py"), *content],
                   f"build-format-{format_app}", extra_env={"CARGO_TARGET_DIR": str(app_target)})
        app_elf = BUILD / f"users/format-app/{binary}.elf"
        app_elf.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(app_target / f"x86_64-unknown-none/release/{binary}", app_elf)
        extra_env["NOS_CALCULATOR_ELF"] = str(app_elf.resolve())
        # The calculator no longer ships in this image, so calculator gates refuse it.
        qsim_report["apps"] = [app for app in qsim_report["apps"] if app["name"] != "calculator-app"]
        format_app = {"name": binary, "slot": "calculator",
                      "sha256": sha256(app_elf), "elf": inspect_user(app_elf),
                      **({"test_features": ["app-trees"]} if app_trees else {})}
    # --- A-FMT-1 format-app shell (end) -----------------------------------
    if kernel_feature and (any(m in kernel_feature for m in ("m3", "m4", "m5", "m6a", "m6b", "m6c"))
                           or kernel_feature in ARTIFACT_FEATURES):
        from build_users import build_users
        extra_env = {**(extra_env or {}), "NOS_USER_ELF": str(build_users("smp-unmap" if kernel_feature in ("native-smp-m3-unmap", "test-smp-m3-no-shootdown") else "large" if kernel_feature == "test-m3-large-image" else "probe").resolve())}
        if (any(m in kernel_feature for m in ("m4", "m5", "m6a", "m6b", "m6c"))
                or kernel_feature in ("native-smp-m3-soak", *ARTIFACT_FEATURES)):
            extra_env["NOS_IPC_ELF"] = str(build_users("ipc").resolve())
        if any(m in kernel_feature for m in ("m5", "m6a", "m6b", "m6c")):
            extra_env["NOS_M5_ELF"] = str(build_users("m5").resolve())
        if "m6a" in kernel_feature:
            extra_env["NOS_M6_ELF"] = str(build_users("m6").resolve())
        if "m6b" in kernel_feature:
            extra_env["NOS_M6B_ELF"] = str(build_users("m6b", short_poll=kernel_feature in
                ("test-m6b-write-poll-limit", "test-m6b-flush-poll-limit")).resolve())
        if "m6c" in kernel_feature:
            extra_env["NOS_M6C_ELF"] = str(build_users("m6c", sdk_runtime=use_sdk,
                document_session=use_document_session).resolve())
    refuse_dest_dialog(kernel_feature, extra_env, os.environ)
    if kernel_feature in WINDOW_FEATURES:
        # Whole pages, because the kernel maps them as they are (window_language.rs).
        language_file = TARGET / "languages.bin"
        run_logged([sys.executable, "-B", str(ROOT / "tools/language_resource.py"), str(language_file)],
                   "build-language-file")
        size = language_file.stat().st_size
        os.truncate(language_file, size + -size % 4096)
        extra_env["NOS_LANGUAGE_FILE"] = str(language_file.resolve())
        users = sorted({value for name, value in extra_env.items() if name.endswith("_ELF")})
        run_logged([sys.executable, "-B", str(ROOT / "tools/check_stack_depth.py"), *users], f"stack-depth-{label}")
    # B04: a --config rustflags array appends to .cargo/config.toml's target rustflags; RUSTFLAGS would replace them.
    remaps = path_remaps(environment())
    if computer:
        extra_env |= {"BARYON_TRIAL_EK_NAME": str(trial), "BARYON_TRIAL_COMPUTER": str(computer)}
    for package, target, feature in (("os-loader", "x86_64-unknown-uefi", loader_feature), ("os-kernel", "x86_64-unknown-none", kernel_feature)):
        flags = remaps
        if package == "os-kernel" and kernel_feature in (
                *S7_EXTEND_FEATURES, WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE,
                WINDOW_SIGN_IN_FEATURE, WINDOW_RECOVERY_TEST_FEATURE):
            # update-core brings the same pinned crypto dependencies as the UEFI
            # loader. These profiles need their portable backend on bare metal; the sign-in
            # profiles use only the layout of the update store and link no signature code.
            flags = remaps + ["--cfg", 'curve25519_dalek_backend="serial"',
                              "--cfg", 'sha2_backend="soft"']
        if package == "os-kernel" and measured:
            # The services of the sign-in run here in the kernel, which saves no vector registers.
            flags = remaps + ["--cfg", 'curve25519_dalek_backend="serial"', "--cfg", 'sha2_backend="soft"',
                              "--cfg", 'chacha20_backend="soft"', "--cfg", 'poly1305_backend="soft"']
            extra_env = {"BARYON_TRIAL_EK_NAME": str(measured)}
        args = ["cargo", "+1.101.0", "build", "--locked", "--release", "--config", f"target.{target}.rustflags={json.dumps(flags)}",
                "--target-dir", str(TARGET), "-p", package, "--target", target]
        if feature:
            args += ["--features", feature + (",trial-installation" if trial else "")
                     + (",trial-computer" if computer and package == "os-kernel" else "")]
        if package == "os-kernel" and kernel_feature == "native-update-policy-probe":
            # Omit non-loadable symbols so the TEST probe fits the unchanged signed slot.
            args[2] = "rustc"
            args += ["--", "-C", "link-arg=--strip-all"]
        run_logged(args, f"build-{label}-{package}", extra_env=extra_env if package == "os-kernel" else {"BARYON_TRIAL_EK_NAME": str(trial)} if trial else None)
    if source_hash() != source_at_start:
        raise ValueError("Source changed during the build; rebuild on an unchanged source")
    if kernel_feature == "native-ai-job":
        # source_hash() does not cover experiments/ai/**; recheck the job tree the report was built from.
        spec = importlib.util.spec_from_file_location("ai_job_build", ROOT / "experiments/ai/native-job/build.py")
        job_build = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(job_build)
        if job_build.source_tree_sha256() != qsim_report["job"]["source_tree_sha256"]:
            raise ValueError("AI job source changed during the build; rebuild on an unchanged source")
    if trial:
        check_trial_drivers(f"{kernel_feature},trial-installation" + (",trial-computer" if computer else ""))
    loader = TARGET / "x86_64-unknown-uefi/release/os-loader.efi"
    kernel = TARGET / "x86_64-unknown-none/release/os-kernel"
    check_injection(kernel_feature, kernel.read_bytes())
    if kernel_feature in (WINDOW_PRODUCT_FEATURE, WINDOW_RECOVERY_IMAGE_FEATURE):
        check_product_inputs(loader, kernel, users)
    manifest = {"schema_version": 1, "profile": label, "kernel_feature": kernel_feature,
                "trial": trial is not None, "trial_computer": computer is not None,
                "loader_feature": loader_feature, "source_fingerprint_version": 3,
                "source_sha256": source_at_start, "loader": {"sha256": sha256(loader), **inspect_pe(loader)},
                "kernel": {"sha256": sha256(kernel), **inspect_elf(kernel)}}
    kernel_room(kernel_feature, manifest["kernel"]["segments"])
    manifest["sdk_runtime"] = use_sdk
    manifest["document_session"] = use_document_session
    if format_app:  # A-FMT-1 format-app shell
        manifest["format_app"] = format_app
    if qsim_report is not None:
        if kernel_feature in NAS_FEATURES:
            manifest["nas_probe"] = qsim_report
        elif kernel_feature in TASK_GRANT_VOLUME_FEATURES:
            manifest["task_grant_volume"] = qsim_report
        elif kernel_feature in MATERIAAL_FEATURES:
            manifest["materiaal"] = qsim_report
        elif kernel_feature == "native-display-probe":
            manifest["display_probe"] = qsim_report
        elif kernel_feature in MEMORY_FEATURES:
            manifest["memory"] = qsim_report
        elif kernel_feature in ("native-fpu", "test-fpu-wait"):
            manifest["fpu"] = qsim_report
        elif kernel_feature == "native-ai-job":
            manifest["ai_job"] = qsim_report
        elif kernel_feature in ARTIFACT_FEATURES:
            manifest["ai_artifact"] = qsim_report
        elif kernel_feature in ("native-ipc-wait", "test-ipc-wait-authority-change", "native-tpm-crb", "test-tpm-crb-absent",
                               "native-tpm-s7-anchor", *S7_EXTEND_FEATURES):
            manifest["ipc_wait"] = qsim_report
        elif kernel_feature == "test-h03-audio-bootstrap":
            manifest["h03_audio_bootstrap"] = qsim_report
        elif kernel_feature == "test-h03-audio-ipc":
            manifest["h03_audio_ipc"] = qsim_report
        elif kernel_feature == "test-h03-audio-full":
            manifest["h03_audio_full"] = qsim_report
        elif kernel_feature == "test-h03-audio-right":
            manifest["h03_audio_right"] = qsim_report
        elif kernel_feature in ("test-h03-audio-pcm", "test-h03-audio-hda"):
            manifest["h03_audio_pcm"] = qsim_report
        elif kernel_feature in ("native-sdk-app", "test-sdk-app-denied"):
            manifest["sdk_app"] = qsim_report
        elif kernel_feature in ("native-task-grant", "test-task-grant-denied", "test-task-grant-fault"):
            manifest["task_grant"] = qsim_report
        elif kernel_feature == "test-security-key":
            manifest["security_key"] = qsim_report
        elif kernel_feature in ("test-session-principal", "test-session-assist", "test-session-assist-census"):
            manifest["session_principal"] = qsim_report
        elif kernel_feature in VOLUME_FEATURES:
            manifest["volume_docs"] = qsim_report
        elif kernel_feature in SUPERVISOR_FEATURES:
            manifest["supervisor"] = qsim_report
        elif kernel_feature in SYSTEM_FEATURES:
            manifest["system"] = qsim_report
            if kernel_feature in NETWORK_SERVICE_FEATURES:
                manifest["network_service"] = {name: qsim_report[f"network_{name}"]
                                               for name in ("service", "client")}
            if kernel_feature in TLS1_FEATURES:
                manifest["tls1"] = {name: qsim_report[name] for name in ("tls_principal", "tls1_consumer")}
            if kernel_feature in RANDOM_FEATURES:
                manifest["random_probe"] = qsim_report["random_probe"]
            if kernel_feature in IMAGE_FEATURES:
                manifest["image_probe"] = qsim_report["image_probe"]
        elif kernel_feature in KEYRING_FEATURES:
            manifest["keyring"] = qsim_report
        elif kernel_feature in UPDATE_FEATURES:
            manifest["update"] = qsim_report
        else:
            manifest["qsim_user"] = qsim_report
    esp = BUILD / "esp"
    (esp / "EFI/BOOT").mkdir(parents=True, exist_ok=True)
    shutil.copy2(loader, esp / "EFI/BOOT/BOOTX64.EFI")
    if loader_feature in ("signed-boot-test", "signed-policy-probe-test", SIGNED_DESKTOP_LOADER, *PRODUCT_LOADERS, *POLICY_LOADERS):
        # B03: the signed loader only boots from the slot store; leave no
        # unsigned fallback target on the ESP at all.
        (esp / "kernel.elf").unlink(missing_ok=True)
    else:
        shutil.copy2(kernel, esp / "kernel.elf")
    save_json(BUILD / "manifest.json", manifest)
    save_json(BUILD / f"logs/build-{label}-manifest.json", manifest)
    print(f"Built and inspected {label}: {len(manifest['kernel']['segments'])} ELF load segments")
    return manifest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--loader-feature", choices=["test-ebs-retry", "graphics-g0", "framebuffer", "signed-boot-test", "signed-policy-probe-test", "signed-boot", "smp-handoff", "hw-inventory", "tpm-loader-probe-test", "tpm-hauth-verify-test", "tpm-hauth-provision-test", SIGNED_DESKTOP_LOADER, *PRODUCT_LOADERS, *POLICY_LOADERS])
    parser.add_argument("--image-version", type=int, help="B03: NOS_IMAGE_VERSION of an update kernel")
    parser.add_argument("--kernel-feature", choices=KERNEL_FEATURES)
    args = parser.parse_args()
    build(args.loader_feature, args.kernel_feature, args.loader_feature or args.kernel_feature or "normal",
          args.image_version)
