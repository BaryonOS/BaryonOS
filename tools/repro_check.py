#!/usr/bin/env python3
"""Compare two isolated builds on this host, without booting QEMU.

With no options, compare the default profile in this checkout or source archive.
Archives without Git metadata report no commit or clean-status claim. Native profiles
require --canonical-source and --expected-source (a full Git commit). Canonical
comparisons also require the checker itself to run from a Git checkout. The caller
must prepare that clean private physical checkout; this tool neither moves source nor
activates a sandbox. Use the same real path as the build being reproduced, as in
docs/verification/j-cargo-candidates-2026-12-09/rebuild.sh. This is path-pinned
repeatability, not a path-independent or published-image reproduction claim.
Source is checked at build/inspection boundaries; an edit reverted within one
build is not detectable by those checks, so the checkout must have one writer.
Canonical runs default to that source's build/ directory. An explicit
NOS_BUILD_DIR must be a physical absolute directory inside that source; native
builders require both build output and Cargo targets to remain in their checkout.

image_payload hashes the canonical ESP path/content-hash manifest. The ordinary
network product also reconstructs the complete packaged GPT/FAT32 boot disk
from the inspected build outputs, independently of the ZIP writer.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import stat
from pathlib import Path
import subprocess
import sys
import tempfile

from common import BUILD, ROOT, save_json, sha256, source_hash
from hw_inventory_image import product_image
from package_windows_qemu import check_esp, load_json, MAX_FIRMWARE_BYTES


# Only ordinary native profiles with the standard two-file ESP are supported.
# The selected source's build.py still chooses and builds the paired loader.
NATIVE_PROFILES = {
    "native-system-materiaal": "framebuffer",
    "native-window-session": "desktop-mode",
    "native-window-session-net": "desktop-product",
    "native-window-session-apps": "desktop-product",
    "native-window-session-hidpi": "desktop-hidpi",
}


def git_environment() -> dict[str, str]:
    # The physical checkout is selected by the caller, never by inherited Git state.
    return {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}


def git(root: Path, *args: str) -> str:
    result = subprocess.run(["git", "--no-replace-objects", "-C", str(root), *args], text=True,
                            capture_output=True, check=False,
                            env=dict(git_environment(), GIT_OPTIONAL_LOCKS="0"))
    if result.returncode:
        raise ValueError(f"cannot inspect checkout: git {' '.join(args)} exited {result.returncode}")
    return result.stdout.strip()


def physical_directory(path: Path) -> Path:
    if not path.is_absolute() or path != path.resolve(strict=True) or not path.is_dir():
        raise ValueError("a physical absolute directory without symlink components is required")
    return path


def native_output(path: Path, source_root: Path) -> Path:
    """Check the native builder's checkout boundary before creating any output."""
    message = "native output must be a physical absolute directory inside the canonical source checkout"
    if not path.is_absolute() or path == source_root or not path.is_relative_to(source_root):
        raise ValueError(message)
    current = source_root
    for part in path.relative_to(source_root).parts:
        current /= part
        if part == ".." or current.is_symlink() or (current.exists() and not current.is_dir()):
            raise ValueError(message)
    if path != path.resolve():
        raise ValueError(message)
    return path


def selected_source(kernel_feature: str | None, canonical_source: Path | None,
                    expected_source: str | None) -> Path:
    if kernel_feature is not None and kernel_feature not in NATIVE_PROFILES:
        raise ValueError("unsupported native kernel profile")
    if canonical_source is None:
        if kernel_feature is not None or expected_source is not None:
            raise ValueError("native profiles/source pins require --canonical-source")
        return ROOT
    if expected_source is None or re.fullmatch(r"[0-9a-f]{40}", expected_source) is None:
        raise ValueError("--canonical-source requires a full --expected-source commit")
    if not git_metadata_present(ROOT):
        raise ValueError("--canonical-source requires a Git checkout root for the checker")
    return physical_directory(canonical_source)


def git_metadata_present(root: Path) -> bool:
    """An invalid marker, including a dangling symlink, is not a source archive."""
    try:
        (root / ".git").lstat()
    except FileNotFoundError:
        return False
    return True


def source_record(root: Path, fingerprint, expected_source: str | None = None,
                  *, allow_archive: bool = False) -> dict:
    """Record source identity; only the ordinary profile can use a Git-free archive."""
    root = physical_directory(root)
    if allow_archive and expected_source is None and not git_metadata_present(root):
        before = root.stat()
        digest = fingerprint()
        after = physical_directory(root).stat()
        if ((after.st_dev, after.st_ino) != (before.st_dev, before.st_ino)
                or git_metadata_present(root)):
            raise ValueError("source changed while recording its archive identity")
        return {"root": str(root), "commit": None, "status": None,
                "device": before.st_dev, "inode": before.st_ino,
                "source_sha256": digest, "source_fingerprint_version": 3}
    if Path(git(root, "rev-parse", "--show-toplevel")) != root:
        raise ValueError("source must name the physical Git checkout root")

    def identity():
        if expected_source is not None:
            # -v lowercases assume-unchanged entries. S marks skip-worktree.
            # Both can hide changed bytes from an otherwise clean status.
            entries = git(root, "ls-files", "--cached", "-v", "-z")
            if any(row and not row.startswith("H ") for row in entries.split("\0")):
                raise ValueError("canonical source has unverifiable Git index entries")
        details = root.stat()
        return (git(root, "rev-parse", "--verify", "HEAD"),
                git(root, "status", "--porcelain", "--untracked-files=normal"),
                details.st_dev, details.st_ino)

    before = identity()
    if expected_source is not None:
        if before[0] != expected_source:
            raise ValueError("source commit differs from --expected-source")
        if before[1]:
            raise ValueError("canonical source must be a clean checkout")
    digest = fingerprint()
    if physical_directory(root) != root or identity() != before:
        raise ValueError("source changed while recording its identity")
    return {"root": str(root), "commit": before[0], "status": before[1],
            "device": before[2], "inode": before[3], "source_sha256": digest,
            "source_fingerprint_version": 3}


def build_once(build: Path, target: Path, *, source_root: Path | None = None,
               kernel_feature: str | None = None) -> None:
    canonical = source_root is not None or kernel_feature is not None
    source_root = ROOT if source_root is None else source_root
    if canonical:
        native_output(build, source_root)
        native_output(target, source_root)
    env = dict(git_environment(), NOS_BUILD_DIR=str(build), NOS_TARGET_DIR=str(target),
               CARGO_TARGET_DIR=str(target))
    command = [sys.executable, "-B", str(source_root / "tools/build.py")]
    if kernel_feature is not None:
        command += ["--kernel-feature", kernel_feature]
    log = build / "repro-build.log"
    with log.open("wb") as output:
        result = subprocess.run(command, cwd=source_root, env=env,
                                stdout=output, stderr=subprocess.STDOUT,
                                check=False)
    if result.returncode:
        raise ValueError(f"build exit {result.returncode}; log: {log}")


def artifacts(build: Path, target: Path, source: str, *,
              kernel_feature: str | None = None) -> dict[str, str]:
    manifest = load_json(build / "manifest.json", "build manifest")
    if (manifest.get("source_sha256") != source
            or type(manifest.get("source_fingerprint_version")) is not int
            or manifest["source_fingerprint_version"] != 3
            or manifest.get("kernel_feature") != kernel_feature
            or manifest.get("loader_feature") != NATIVE_PROFILES.get(kernel_feature)
            or manifest.get("sdk_runtime") is not False
            or manifest.get("document_session") is not False or "format_app" in manifest):
        raise ValueError("build is not the frozen requested profile")
    paths = {"kernel": target / "x86_64-unknown-none/release/os-kernel",
             "loader": target / "x86_64-unknown-uefi/release/os-loader.efi"}
    hashes = {}
    product = {}
    for name, path in paths.items():
        details = path.lstat()
        # Cargo may hardlink its final output to deps/; these files are only read.
        if (not stat.S_ISREG(details.st_mode) or details.st_size > MAX_FIRMWARE_BYTES
                or path != path.resolve(strict=True)):
            raise ValueError(f"{name} is not a bounded regular artifact")
        if kernel_feature == "native-window-session-net":
            product[name] = path.read_bytes()
            hashes[name] = hashlib.sha256(product[name]).hexdigest()
        else:
            hashes[name] = sha256(path)
    for name, digest in hashes.items():
        if digest != manifest[name]["sha256"]:
            raise ValueError(f"{name} differs from build manifest")
    esp = check_esp(build, manifest)
    hashes["image_payload"] = hashlib.sha256(
        json.dumps(esp, sort_keys=True, separators=(",", ":")).encode("ascii")).hexdigest()
    if product:
        hashes["boot_disk"] = hashlib.sha256(product_image(**product)).hexdigest()
    return hashes


def compare(output: Path, *, kernel_feature: str | None = None,
            canonical_source: Path | None = None, expected_source: str | None = None,
            builder=build_once, fingerprint=source_hash) -> dict:
    build_root = selected_source(kernel_feature, canonical_source, expected_source)
    if canonical_source is None:
        read_fingerprint = fingerprint
    else:
        read_fingerprint = lambda: fingerprint(build_root)
    frozen = source_record(build_root, read_fingerprint, expected_source,
                           allow_archive=canonical_source is None)
    checker = (frozen if build_root == ROOT else
               source_record(ROOT, lambda: source_hash(ROOT)))
    source = frozen["source_sha256"]

    def unchanged():
        if source_record(build_root, read_fingerprint, expected_source,
                         allow_archive=canonical_source is None) != frozen:
            raise ValueError("build source changed during comparison")
        if build_root != ROOT and source_record(ROOT, lambda: source_hash(ROOT)) != checker:
            raise ValueError("checker source changed during comparison")

    if canonical_source is not None:
        native_output(output, build_root)
    physical_directory(output)
    locations = []
    # Reserve both runs before compiling; never reuse an old output or cache.
    for label in ("a", "b"):
        run = output / label
        run.mkdir()
        build, target = run / "build", run / "target"
        build.mkdir()
        target.mkdir()
        locations.append((build, target))
    runs = []
    for build, target in locations:
        unchanged()
        if canonical_source is None:
            builder(build, target)
        else:
            builder(build, target, source_root=build_root, kernel_feature=kernel_feature)
        unchanged()
        hashes = artifacts(build, target, source, kernel_feature=kernel_feature)
        runs.append({"build": str(build), "target": str(target),
                     "manifest_sha256": sha256(build / "manifest.json"), "sha256": hashes})
        unchanged()
    # The second build must not invalidate an already inspected first artifact.
    for run in runs:
        build, target = Path(run["build"]), Path(run["target"])
        if (artifacts(build, target, source, kernel_feature=kernel_feature) != run["sha256"]
                or sha256(build / "manifest.json") != run["manifest_sha256"]):
            raise ValueError("build artifact changed during comparison")
        unchanged()
    differences = [name for name in runs[0]["sha256"]
                   if runs[0]["sha256"][name] != runs[1]["sha256"][name]]
    return {"schema_version": 1, "source_sha256": source,
            "source_fingerprint_version": 3, "kernel_feature": kernel_feature,
            "loader_feature": NATIVE_PROFILES.get(kernel_feature),
            "build_source": frozen, "checker_source": checker,
            "canonical_source_requested": canonical_source is not None,
            "expected_source": expected_source,
            "native_runtime_performed": False,
            "image_kind": ("canonical ESP payload manifest and GPT/FAT32 boot disk"
                           if "boot_disk" in runs[0]["sha256"] else "canonical ESP payload manifest, not a FAT disk image"),
            "runs": runs, "differences": differences, "passed": not differences}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kernel-feature", choices=sorted(NATIVE_PROFILES))
    parser.add_argument("--canonical-source", type=Path,
                        help="existing clean physical checkout at the path being reproduced")
    parser.add_argument("--expected-source", help="full Git commit required at --canonical-source")
    args = parser.parse_args()
    output = None
    try:
        build_root = selected_source(args.kernel_feature, args.canonical_source, args.expected_source)
        if args.canonical_source is None:
            parent = BUILD / "repro-check"
        else:
            # Validate the caller's source before touching any output directory.
            source_record(build_root, lambda: source_hash(build_root), args.expected_source)
            selected = Path(os.environ["NOS_BUILD_DIR"]) if "NOS_BUILD_DIR" in os.environ else build_root / "build"
            parent = native_output(selected, build_root) / "repro-check"
            native_output(parent, build_root)
        parent.mkdir(parents=True, exist_ok=True)
        physical_directory(parent)
        output = Path(tempfile.mkdtemp(prefix="run-", dir=parent))
        report = compare(output, kernel_feature=args.kernel_feature,
                         canonical_source=args.canonical_source, expected_source=args.expected_source)
        code = 0 if report["passed"] else 1
    except (OSError, ValueError, KeyError, TypeError) as error:
        report = {"schema_version": 1, "passed": False, "error": str(error)}
        code = 2
    if output is not None and args.canonical_source is not None:
        try:
            native_output(output, build_root)
            physical_directory(output)
        except (OSError, ValueError) as error:
            report.update(passed=False, output_error=str(error))
            code, output = 2, None
    if output is not None:
        save_json(output / "result.json", report)
    # Preflight failures have no safe output location; preserve the error on stdout.
    report_path = str(output / "result.json") if output is not None else None
    print(json.dumps({"report": report_path, **report}, sort_keys=True))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
