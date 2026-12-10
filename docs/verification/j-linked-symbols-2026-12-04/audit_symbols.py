"""Screen named crate symbols in the exact published image ELFs."""

from __future__ import annotations

import hashlib
import io
import json
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from zipfile import ZipFile

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import EMBEDDED, check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-linked-symbols.json"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def named_symbols(data: bytes, temporary: Path) -> list[str]:
    temporary.write_bytes(data)
    result = subprocess.run(
        ["nm", "-C", "--defined-only", str(temporary)],
        text=True,
        capture_output=True,
        check=True,
    )
    names = []
    for line in result.stdout.splitlines():
        fields = line.split(maxsplit=2)
        if len(fields) == 3:
            names.append(fields[2])
    return names


def namespaces(candidate: dict, source_root: Path) -> list[str]:
    result = {candidate["name"].replace("-", "_")}
    if candidate["kind"] == "project-source":
        manifest = tomllib.loads((source_root / candidate["manifest"]).read_text())
        lib = manifest.get("lib")
        if lib and lib.get("name"):
            result.add(lib["name"].replace("-", "_"))
        for binary in manifest.get("bin", []):
            if binary.get("name"):
                result.add(binary["name"].replace("-", "_"))
    return sorted(result)


def collect(source_root: Path, artifact: Path) -> dict:
    check(artifact)
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    candidates = json.loads((LEGAL / "j10-cargo-candidates.json").read_text())
    assert len(candidates["packages"]) == 55
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source_root,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    if head != identity["source"]["source_commit"]["value"]:
        raise ValueError("source checkout does not match selected image")
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            kernel = inner.read("esp/kernel.elf")
            loader = inner.read("esp/EFI/BOOT/BOOTX64.EFI")

    executable_data = {"kernel": kernel, "loader-uefi": loader}
    for role, offset, length, expected_hash in EMBEDDED:
        data = kernel[offset : offset + length]
        assert sha256(data) == expected_hash, role
        executable_data[role] = data

    with tempfile.TemporaryDirectory(prefix="j-linked-symbols-") as temporary:
        temporary_path = Path(temporary) / "image.elf"
        symbols = {
            role: named_symbols(data, temporary_path)
            for role, data in executable_data.items()
        }

    packages = []
    for candidate in candidates["packages"]:
        crate_names = namespaces(candidate, source_root)
        mention_patterns = [
            re.compile(r"(?<![A-Za-z0-9_])" + re.escape(namespace) + r"::")
            for namespace in crate_names
        ]
        direct_patterns = [
            re.compile(r"^<?" + re.escape(namespace) + r"::")
            for namespace in crate_names
        ]
        direct = {
            role: sum(any(pattern.search(symbol) for pattern in direct_patterns) for symbol in names)
            for role, names in symbols.items()
        }
        mentions_only = {
            role: sum(
                any(pattern.search(symbol) for pattern in mention_patterns)
                and not any(pattern.search(symbol) for pattern in direct_patterns)
                for symbol in names
            )
            for role, names in symbols.items()
        }
        direct = {role: count for role, count in direct.items() if count}
        mentions_only = {role: count for role, count in mentions_only.items() if count}
        packages.append({
            "name": candidate["name"],
            "version_candidate": candidate["version"],
            "kind": candidate["kind"],
            "namespaces": crate_names,
            "direct_defined_symbol_counts_by_executable": direct,
            "other_symbol_mentions_by_executable": mentions_only,
            "symbol_evidence": (
                "direct-named-symbols" if direct else
                "other-symbol-mentions-only" if mentions_only else
                "none-observed"
            ),
            "image_classification": "unresolved",
        })

    return {
        "schema": "baryonos.j20-linked-symbols.v1",
        "source_commit": identity["source"]["source_commit"]["value"],
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "package_sha256": identity["artefact"]["package_zip_sha256"]["value"],
        "method": "nm -C --defined-only on exact SHA-256-checked kernel, seven embedded ELFs and stripped UEFI PE; distinguish leading package/target namespace:: from other generic symbol mentions",
        "executables": [
            {"role": role, "format": "PE32+" if role == "loader-uefi" else "ELF64", "sha256": sha256(data), "defined_symbol_count": len(symbols[role])}
            for role, data in executable_data.items()
        ],
        "candidate_count": len(packages),
        "candidates_with_direct_symbols": sum(p["symbol_evidence"] == "direct-named-symbols" for p in packages),
        "candidates_with_only_other_mentions": sum(p["symbol_evidence"] == "other-symbol-mentions-only" for p in packages),
        "packages": packages,
        "evidence_limit": "Direct named symbols are positive namespace evidence but do not alone prove package version or licence. Generic mentions are weaker. Absence of names is not absence of linked or inlined code; all final image classifications remain unresolved.",
    }


def main() -> int:
    if len(sys.argv) != 4 or sys.argv[3] not in {"--write", "--check"}:
        print("usage: audit_symbols.py SOURCE_CHECKOUT ARTIFACT_ZIP --write|--check", file=sys.stderr)
        return 2
    try:
        record = collect(Path(sys.argv[1]), Path(sys.argv[2]))
        content = json.dumps(record, indent=2, ensure_ascii=False) + "\n"
        if sys.argv[3] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("linked-symbol record differs from exact image")
        print(
            f"executables={len(record['executables'])} candidates={record['candidate_count']} "
            f"direct={record['candidates_with_direct_symbols']} "
            f"mentions_only={record['candidates_with_only_other_mentions']}"
        )
        return 0
    except (AssertionError, KeyError, OSError, subprocess.CalledProcessError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"linked-symbol audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
