"""Bind the existing frozen NAS leaf builder to an opt-in kernel manifest."""
from __future__ import annotations

import sys

from build_users import inspect_user
from common import ROOT, BUILD, TARGET, run_logged, sha256
from run_fpu import load_json, private_path, publish_json


def build_users(volume_fault=False):
    """`volume_fault` only for the NAS fault stages: it compiles the TEST-only
    volume-service fault into `nas-volume`; every other stage must lack it."""
    output = private_path(BUILD / "users/nas")
    target = private_path(TARGET / "nas-native")
    for name in ("nas-probe.elf", "nas-volume.elf", "build-report.json"):
        private_path(output / name)
    for name in ("nas-probe", "nas-volume"):
        private_path(target / name)
        for suffix in ("stdout.txt", "stderr.txt", "json"):
            private_path(BUILD / f"logs/build-{name}.{suffix}")
    for suffix in ("stdout.txt", "stderr.txt", "json"):
        private_path(BUILD / f"logs/build-nas-users.{suffix}")
    run_logged(
        [sys.executable, "-B", str(ROOT / "services/nas/native-probe/build.py"),
         *(["--volume-fault"] if volume_fault else []),
         "--target-dir", str(target), "--output-dir", str(output)],
        "build-nas-users",
    )
    report = load_json(output / "build-report.json")
    if (report.get("gate") != "crosscompile-and-elf-inspection-only"
            or report.get("native_execution") is not False):
        raise ValueError("NAS leaf report must not claim native execution")
    expected = {"nas-probe": ["native"],
                "nas-volume": ["native", *(["test-volume-fault"] if volume_fault else [])]}
    for name in ("nas-probe", "nas-volume"):
        binary = private_path(output / f"{name}.elf", regular=True)
        recorded = report["binaries"][name]
        if recorded.get("features") != expected[name]:
            raise ValueError(f"NAS {name} feature set differs from the stage: {recorded.get('features')}")
        if (recorded["sha256"] != sha256(binary)
                or recorded["bytes"] != binary.stat().st_size
                or recorded["elf"] != inspect_user(binary)):
            raise ValueError(f"NAS report differs from actual ELF: {name}")
    probe = str((output / "nas-probe.elf").resolve())
    volume = str((output / "nas-volume.elf").resolve())
    # ADR-P02-GUEST-VOLUME-20261209 item 4: the unmodified Key Service ELF
    # (default features) for the queue-only instance, in its own target dir.
    keyring_target = private_path(TARGET / "nas-keyring")
    for suffix in ("stdout.txt", "stderr.txt", "json"):
        private_path(BUILD / f"logs/build-nas-keyring.{suffix}")
    run_logged([sys.executable, "-B", str(ROOT / "sdk/examples/keyring/build.py")],
               "build-nas-keyring", extra_env={"CARGO_TARGET_DIR": str(keyring_target)})
    key_service = private_path(keyring_target / "x86_64-unknown-none/release/keyring-service",
                               regular=True, cargo_output=True)
    report["key_service"] = {"sha256": sha256(key_service), "elf": inspect_user(key_service)}
    publish_json(output / "build-report.json", report)
    # Existing slot bindings are reused; the opt-in module supplies only the
    # NAS role policy, not the default keyring or system-service policy.
    return {
        "NOS_SYSTEM_INIT_ELF": probe,
        "NOS_SYSTEM_APP_ELF": probe,
        "NOS_KEYRING_SERVICE_ELF": probe,
        "NOS_VOLUME_SERVICE_ELF": volume,
        "NOS_NAS_KEY_SERVICE_ELF": str(key_service.resolve()),
    }, report
