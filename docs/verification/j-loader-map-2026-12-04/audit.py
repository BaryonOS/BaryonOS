"""Produce a linker map while rebuilding the exact published UEFI loader."""

from __future__ import annotations

import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-loader-map.json"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def command(root: Path, args: list[str], env: dict | None = None) -> str:
    return subprocess.run(
        args, cwd=root, env=env, text=True, capture_output=True, check=True,
    ).stdout.strip()


def public_rows(map_text: str) -> list[dict]:
    section = map_text.split("Publics by Value", 1)[1].split("entry point at", 1)[0]
    pattern = re.compile(
        r"^\s*[0-9A-Fa-f]{4}:[0-9A-Fa-f]{8}\s+(\S+)\s+([0-9A-Fa-f]{16})\s+(.+)$"
    )
    rows = []
    for line in section.splitlines():
        match = pattern.match(line)
        if match:
            rows.append({
                "symbol": match.group(1),
                "virtual_address": match.group(2).lower(),
                "object": match.group(3),
            })
    if not rows:
        raise ValueError("linker map has no public rows")
    return rows


def collect(source: Path, artifact: Path, target: Path, cargo: Path, rustc: Path) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    source_commit = identity["source"]["source_commit"]["value"]
    if command(source, ["git", "rev-parse", "HEAD"]) != source_commit:
        raise ValueError("source checkout does not match selected image")
    command(source, ["git", "diff", "--quiet"])
    command(source, ["git", "diff", "--cached", "--quiet"])
    target.relative_to(source)
    check(artifact)
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            published = inner.read("esp/EFI/BOOT/BOOTX64.EFI")
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())["entries"]
    package_entry = next(item for item in package_files
                         if item["package_path"] == "esp/EFI/BOOT/BOOTX64.EFI")
    if sha256(published) != package_entry["sha256"]:
        raise ValueError("published loader differs from package map")
    for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
        if name in os.environ:
            raise ValueError(f"ambient {name} would replace the pinned rustflags")
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo").absolute()
    remaps = [
        f"--remap-path-prefix={source}=/nieuw-os",
        f"--remap-path-prefix={cargo_home}=/cargo-home",
    ]
    env = os.environ.copy()
    env["RUSTC"] = str(rustc)
    with tempfile.TemporaryDirectory(prefix="j-loader-map-") as temporary:
        map_path = Path(temporary) / "os-loader.map"
        args = [
            str(cargo), "rustc", "--locked", "--offline", "--release", "--config",
            f"target.x86_64-unknown-uefi.rustflags={json.dumps(remaps)}",
            "--target-dir", str(target), "-p", "os-loader", "--target",
            "x86_64-unknown-uefi", "--features", "framebuffer", "--",
            "-C", f"link-arg=/MAP:{map_path}",
        ]
        command(source, args, env)
        map_bytes = map_path.read_bytes()
    command(source, ["git", "diff", "--quiet"])
    command(source, ["git", "diff", "--cached", "--quiet"])
    rebuilt = (target / "x86_64-unknown-uefi/release/os-loader.efi").read_bytes()
    if rebuilt != published:
        raise ValueError("linker-map rebuild changed the exact published PE bytes")
    rows = public_rows(map_bytes.decode("utf-8"))
    elf_rows = [row for row in rows if row["object"].startswith("libelf_loader_core-")]
    r_efi_rows = [row for row in rows if "r_efi" in row["object"]]
    if len(elf_rows) != 2 or not any("elf_loader_core5parse" in row["symbol"] for row in elf_rows):
        raise ValueError("elf-loader-core object mapping changed")
    if r_efi_rows:
        raise ValueError("r-efi object mapping changed; reassess its disposition")
    return {
        "schema": "baryonos.j20-loader-map.v1",
        "source_commit": source_commit,
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "loader_sha256": sha256(rebuilt),
        "loader_bytes_equal_published": True,
        "profile": "native-system-materiaal",
        "loader_feature": "framebuffer",
        "cargo_version": command(source, [str(cargo), "--version"]),
        "rustc_version": command(source, [str(rustc), "--version"]),
        "map_sha256": sha256(map_bytes),
        "public_symbol_rows": len(rows),
        "elf_loader_core_object_rows": elf_rows,
        "r_efi_object_rows": 0,
        "evidence_limit": "A source-bound map-enabled rebuild yields the published loader PE bytes and attributes two retained public symbols to elf-loader-core. The map is not the original CI map. No r-efi object row does not exclude type, constant, macro or inlined contributions. The different kernel and userspace ELF outputs remain unresolved.",
    }


def main() -> int:
    if len(sys.argv) != 7 or sys.argv[6] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP TARGET_DIR CARGO RUSTC --write|--check", file=sys.stderr)
        return 2
    try:
        record = collect(*(Path(value).resolve() for value in sys.argv[1:6]))
        content = json.dumps(record, indent=2) + "\n"
        if sys.argv[6] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("loader map record differs")
        print(f"loader={record['loader_sha256']} map={record['map_sha256']} "
              f"elf_loader_core={len(record['elf_loader_core_object_rows'])} "
              f"r_efi_objects={record['r_efi_object_rows']}")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            subprocess.CalledProcessError) as error:
        print(f"loader map audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
