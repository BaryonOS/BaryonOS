#!/usr/bin/env python3
"""Fail when the Windows QEMU package links a crate the crate notices do not name.

Profile A is every build the packager accepts: the loader with the feature it
requires, each accepted kernel profile, every SDK user ELF that
tools/build_materiaal.py can embed, and the network and settings services that
tools/build.py embeds in a packaged window-net profile. Profile B adds the loader's signed-boot
feature. Both link sets come from `cargo tree -e normal` per target, so build and
dev dependencies stay out; proc-macro lines do not match and are skipped (their own
dependencies may still be counted, which over-reports, the safe direction). Each SDK
ELF is scanned with every feature its build.py can pass, so optional dependencies that
only the image build enables are counted.
Third-party means a registry crate or a path crate under a vendor/ directory.

A crate in a link set that docs/legal/j20-crate-notices.json does not list for
that profile (or for A, which B includes) fails the check. Specialist J owns that
file: a new crate needs a licence and election review, so this tool never edits it.
Entries no build links any more are reported as stale, separately, without failing.

The notice text the package ships (docs/legal/j20-crate-notices.txt) must name every
listed crate on a "name version" line and carry each of its copyright lines; a gap fails.
"""
from __future__ import annotations

import argparse
import inspect
import json
import re
import tomllib
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import build as builder  # noqa: E402
import package_windows_qemu as packager  # noqa: E402

NOTICES = "docs/legal/j20-crate-notices.json"
TEXT = "docs/legal/j20-crate-notices.txt"
LOADER_TARGET = "x86_64-unknown-uefi"
KERNEL_TARGET = "x86_64-unknown-none"
# The packager accepts exactly these loader features (package_windows_qemu.py, expected_loader).
LOADER_FEATURES = ("framebuffer", "desktop-mode", "desktop-product")
SIGNED_FEATURE = "signed-boot"
# `name vX.Y.Z (path)? | licence`; cargo marks repeated subtrees with "(*)".
LINE = re.compile(r"^(?P<name>\S+) v(?P<version>\S+)(?: \((?P<path>/[^)]*)\))?(?: \(\*\))? \|")


def service_packages() -> list[str]:
    """SDK examples tools/build.py builds for a WINDOW_NET_FEATURES profile, when the packager accepts one."""
    profiles = {packager.PROFILE, *packager.WINDOW_PROFILES}
    if not profiles & set(builder.WINDOW_NET_FEATURES):
        return []
    source = inspect.getsource(builder.build_network_service) + inspect.getsource(builder.build_settings_service)
    return sorted(set(re.findall(r"sdk/examples/([a-z0-9-]+)/build\.py", source)))


def sdk_packages(root: Path = ROOT) -> list[str]:
    """Every SDK example build_materiaal.py names in a ("package", "elf", "NOS_..._ELF") specification,
    plus the services tools/build.py embeds in a packaged window-net profile."""
    text = (root / "tools/build_materiaal.py").read_text(encoding="utf-8")
    materiaal = set(re.findall(r'\(\s*"([a-z0-9-]+)",\s*"[a-z0-9-]+",\s*"NOS_[A-Z0-9_]+_ELF"\s*\)', text))
    return sorted(materiaal | set(service_packages())) if materiaal else []


def build_features(package: str, root: Path = ROOT) -> str:
    """Every feature of the example's Cargo.toml that its build.py names as a string (over-approximate)."""
    example = root / "sdk/examples" / package
    declared = set(tomllib.loads((example / "Cargo.toml").read_text(encoding="utf-8")).get("features", {}))
    named = {feature for literal in re.findall(r'"([a-z0-9_,-]+)"', (example / "build.py").read_text(encoding="utf-8"))
             for feature in literal.split(",")}
    return ",".join(sorted(declared & named))


def vendored(path: Path, root: Path = ROOT) -> bool:
    """A path crate counts as third-party when it sits in a vendor directory inside the repository."""
    try:
        parts = path.resolve().relative_to(root.resolve()).parts
        return "vendor" in parts or parts[:2] == ("services", "net-stack-vendor")
    except ValueError:
        return True  # outside the repository: third-party, so a missing notice fails closed


def third_party(output: str, root: Path = ROOT) -> set[tuple[str, str]]:
    found = set()
    for line in output.splitlines():
        match = LINE.match(line.strip())
        if match and (match["path"] is None or vendored(Path(match["path"]), root)):
            found.add((match["name"], match["version"]))  # a registry crate or a vendored path crate
    return found


def tree(args: list[str], root: Path = ROOT) -> set[tuple[str, str]]:
    # A procedural macro and the crates it uses run in the compiler; the image holds none of them.
    command = ["cargo", "tree", "--locked", "--offline", "-e", "normal,no-proc-macro", "--prefix", "none",
               "--format", "{p} | {l}", *args]
    result = subprocess.run(command, cwd=root, capture_output=True, text=True, check=False)
    if result.returncode:
        raise SystemExit(f"cargo tree failed ({result.returncode}): {' '.join(args)}\n{result.stderr.strip()}")
    return third_party(result.stdout, root)


def link_sets(root: Path = ROOT) -> dict[str, set[tuple[str, str]]]:
    a: set[tuple[str, str]] = set()
    for feature in LOADER_FEATURES:
        a |= tree(["-p", "os-loader", "--target", LOADER_TARGET, "--features", feature], root)
    for profile in (packager.PROFILE, *packager.WINDOW_PROFILES):
        a |= tree(["-p", "os-kernel", "--target", KERNEL_TARGET, "--features", profile], root)
    packages = sdk_packages(root)
    if not packages:
        raise SystemExit("no SDK packages found in tools/build_materiaal.py; the scan would be incomplete")
    for package in packages:
        features = build_features(package, root)
        a |= tree(["--manifest-path", f"sdk/examples/{package}/Cargo.toml", "--target", KERNEL_TARGET,
                   *(["--features", features] if features else [])], root)
    b: set[tuple[str, str]] = set()
    for feature in LOADER_FEATURES:
        b |= tree(["-p", "os-loader", "--target", LOADER_TARGET, "--features", f"{feature},{SIGNED_FEATURE}"], root)
    return {"A": a, "B": b - a}


def compare(linked: dict[str, set], notices: dict) -> tuple[list[str], list[str]]:
    """Missing crates fail; stale entries are reported. B may use an A entry, never the reverse."""
    listed = {profile: {(c["name"], c["version"]) for c in notices["crates"] if c["profile"] == profile}
              for profile in ("A", "B")}
    allowed = {"A": listed["A"], "B": listed["A"] | listed["B"]}
    missing = [f"{name}@{version} (profile {profile}) is linked but not in {NOTICES}"
               for profile in ("A", "B") for name, version in sorted(linked[profile] - allowed[profile])]
    everything = linked["A"] | linked["B"]
    stale = [f"{name}@{version} (profile {profile}) is listed but no build links it"
             for profile in ("A", "B") for name, version in sorted(listed[profile] - everything)]
    stale += [f"{name}@{version} is listed as profile B but the package (A) links it"
              for name, version in sorted(listed["B"] & linked["A"])]
    return missing, stale


def text_gaps(notices: dict, text: str) -> list[str]:
    """Each listed crate needs its "name version" line and every copyright line in the shipped text."""
    labels = {f"{crate['name']} {crate['version']}" for crate in notices["crates"]}
    sections: dict[str, set[str]] = {}
    current = None
    for raw in text.splitlines():
        line = raw.strip()
        if line in labels:
            current = sections.setdefault(line, set())
        elif current is not None:
            current.add(line)
    gaps = []
    for crate in notices["crates"]:
        label = f"{crate['name']} {crate['version']}"
        if label not in sections:
            gaps.append(f"{crate['name']}@{crate['version']} has no '{label}' line in {TEXT}")
        # each copyright line must be a complete line in this crate's own section
        gaps += [f"{crate['name']}@{crate['version']} copyright line missing from {TEXT}: {line}"
                 for line in crate["copyright"] if line.strip() not in sections.get(label, set())]
    return gaps


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--notices", type=Path, default=ROOT / NOTICES)
    parser.add_argument("--text", type=Path, default=ROOT / TEXT)
    args = parser.parse_args(argv)
    notices = json.loads(args.notices.read_text(encoding="utf-8"))
    missing, stale = compare(link_sets(), notices)
    missing += text_gaps(notices, args.text.read_text(encoding="utf-8"))
    for line in stale:
        print(f"stale: {line}")
    for line in missing:
        print(f"::error::{line}; Specialist J reviews its licence and election before it ships")
    print(f"crate notices: {len(missing)} missing, {len(stale)} stale")
    return 1 if missing else 0


if __name__ == "__main__":
    raise SystemExit(main())
