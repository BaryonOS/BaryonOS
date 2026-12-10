"""Compare packaged SeaBIOS copyright references with pinned source archives."""

from __future__ import annotations

import hashlib
import io
import json
import re
import subprocess
import sys
import tarfile
from pathlib import Path
from zipfile import ZipFile

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-seabios-copyright-paths.json"
TARGETS = {
    "src/acpi-dsdt.dsl": "LGPL-2 reference",
    "src/lzmadecode.c": "LGPL/CPL reference",
    "src/lzmadecode.h": "LGPL/CPL reference",
}
EXPECTED = {
    "1.16.3-2": ("seabios-1.16.3", "src/fw/acpi-dsdt.dsl"),
    "1.17.0-1ubuntu1": ("seabios-1.17.0", None),
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def archive_members(data: bytes, mode: str) -> tuple[tarfile.TarFile, io.BytesIO]:
    stream = io.BytesIO(data)
    return tarfile.open(fileobj=stream, mode=mode), stream


def regular_bytes(archive: tarfile.TarFile, name: str) -> bytes:
    member = archive.getmember(name)
    if not member.isfile() or member.issym() or member.islnk():
        raise ValueError(f"unsafe archive member: {name}")
    extracted = archive.extractfile(member)
    if extracted is None:
        raise ValueError(f"missing archive member: {name}")
    return extracted.read()


def collect(source: Path, artifact: Path, inputs: dict[str, dict[str, Path]]) -> dict:
    source_commit = json.loads((LEGAL / "j00-build-identity.json").read_text())["source"]["source_commit"]["value"]
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source,
                          capture_output=True, text=True, check=True).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image")
    check(artifact)
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            packaged = inner.read("licenses/SeaBIOS-COPYRIGHT")
            licence_paths = sorted(p for p in inner.namelist() if p.startswith("licenses/"))
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())["entries"]
    entry = next(x for x in package_files if x["package_path"] == "licenses/SeaBIOS-COPYRIGHT")
    if sha256(packaged) != entry["sha256"]:
        raise ValueError("packaged SeaBIOS copyright hash differs")
    source_record = json.loads((LEGAL / "j20-seabios-original-texts.json").read_text())
    versions = {}
    for version, (root, acpi_path) in EXPECTED.items():
        spec = source_record["versions"][version]["source_files"]
        source_bytes = {}
        for role in ("debian", "orig"):
            data = inputs[version][role].read_bytes()
            if sha256(data) != spec[role]["sha256"] or len(data) != spec[role]["bytes"]:
                raise ValueError(f"wrong {version} {role} source bytes")
            source_bytes[role] = data
        debian, debian_stream = archive_members(source_bytes["debian"], "r:xz")
        with debian, debian_stream:
            copyright_bytes = regular_bytes(debian, "debian/copyright")
        if copyright_bytes != packaged:
            raise ValueError(f"{version} Debian copyright differs from selected package")
        text = copyright_bytes.decode("utf-8")
        references = sorted(set(re.findall(r"^    ((?:src|vgasrc|tools)/\S+|Makefile)$", text, re.M)))
        if not set(TARGETS) <= set(references):
            raise ValueError("targeted licence references missing from Debian copyright")
        upstream, upstream_stream = archive_members(source_bytes["orig"], "r:gz")
        with upstream, upstream_stream:
            paths = {m.name.removeprefix(root + "/") for m in upstream.getmembers()
                     if m.name.startswith(root + "/") and m.isfile()}
            missing = sorted(set(references) - paths)
            targeted = {}
            for old_path, category in TARGETS.items():
                moved = sorted(p for p in paths if p.endswith("/" + old_path.rsplit("/", 1)[-1]))
                actual = old_path if old_path in paths else (moved[0] if len(moved) == 1 else None)
                header = regular_bytes(upstream, root + "/" + actual)[:2048] if actual else b""
                targeted[old_path] = {
                    "copyright_reference": category,
                    "exact_path_exists": old_path in paths,
                    "single_basename_match": actual if actual != old_path else None,
                    "matched_source_sha256": sha256(regular_bytes(upstream, root + "/" + actual)) if actual else None,
                    "header_licence_markers": {
                        "LGPL-2": b"License version 2" in header and b"GNU Lesser" in header,
                        "LGPL/CPL": b"Common Public License (CPL)" in header and b"GNU Lesser" in header,
                        "special_linking_exception": b"SPECIAL EXCEPTION" in header,
                    },
                }
        if targeted["src/acpi-dsdt.dsl"]["single_basename_match"] != acpi_path:
            raise ValueError(f"unexpected {version} ACPI path")
        if any(targeted[p]["single_basename_match"] != "src/fw/" + p.rsplit("/", 1)[-1]
               for p in ("src/lzmadecode.c", "src/lzmadecode.h")):
            raise ValueError(f"unexpected {version} LZMA source path")
        versions[version] = {
            "debian_copyright_sha256": sha256(copyright_bytes),
            "upstream_referenced_paths": len(references),
            "exact_paths_present": len(references) - len(missing),
            "exact_paths_absent": missing,
            "targeted_references": targeted,
        }
    return {
        "schema": "baryonos.j20-seabios-copyright-paths.v1",
        "source_commit": source_commit,
        "selected_artifact_sha256": source_record["selected_artifact_sha256"],
        "packaged_debian_copyright_sha256": sha256(packaged),
        "selected_licence_paths": licence_paths,
        "selected_has_separate_lgpl2_or_cpl_text_file": any(
            p.endswith(("LGPL-2.txt", "CPL-1.0.txt")) for p in licence_paths),
        "versions": versions,
        "evidence_limit": "The selected copyright is byte-identical to both pinned Debian source copyright files, but some path references are stale against both exact upstream trees. Headers identify LGPL-2 and LGPL/CPL branches at moved source paths in 1.16.3; ACPI DSDT is absent from 1.17.0. The archive comparison does not prove which files entered the selected firmware binary, whether other source files have additional licences, or any legal violation. The selected package has no separately named LGPL-2/CPL text file; exact text-byte presence in arbitrary files was not checked.",
    }


def main() -> int:
    if len(sys.argv) != 8 or sys.argv[7] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DEBIAN_1163 ORIG_1163 DEBIAN_1170 ORIG_1170 --write|--check", file=sys.stderr)
        return 2
    try:
        inputs = {
            "1.16.3-2": {"debian": Path(sys.argv[3]), "orig": Path(sys.argv[4])},
            "1.17.0-1ubuntu1": {"debian": Path(sys.argv[5]), "orig": Path(sys.argv[6])},
        }
        result = collect(Path(sys.argv[1]), Path(sys.argv[2]), inputs)
        content = json.dumps(result, indent=2) + "\n"
        if sys.argv[7] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("SeaBIOS copyright path record differs")
        for version, data in result["versions"].items():
            print(f"{version}: referenced={data['upstream_referenced_paths']} absent={len(data['exact_paths_absent'])}")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"SeaBIOS copyright audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
