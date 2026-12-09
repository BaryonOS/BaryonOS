"""Check the selected Open Sans font licence and packaged notice against source."""

from __future__ import annotations

import hashlib
import io
import json
import struct
import subprocess
import sys
from pathlib import Path
from zipfile import ZipFile

VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import check  # noqa: E402

LEGAL = VERIFICATION.parent / "legal"
OUTPUT = LEGAL / "j20-open-sans-license.json"
SOURCE_LICENSE = LEGAL / "j20-open-sans-apache-source.txt"
FONT_HASHES = {
    "regular": "e64e508b2aa2880f907e470c4550980ec4c0694d103a43f36150ac3f93189bee",
    "semibold": "aa3b0ef53db12e3d45094030cac0e69d384e44cc5978643dd4390041cad546e2",
}
ORIGINAL_LICENSE_HASH = "283ea6cc2997a1a70da0049e09adf9317bb60ca1b51279b65196b83a69e1996b"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def tracked_bytes(root: Path, relative: str) -> bytes:
    disk = (root / relative).read_bytes()
    committed = subprocess.run(
        ["git", "show", f"HEAD:{relative}"], cwd=root,
        capture_output=True, check=True,
    ).stdout
    if disk != committed:
        raise ValueError(f"tracked source differs: {relative}")
    return disk


def font_names(data: bytes) -> dict[str, str]:
    if len(data) < 12:
        raise ValueError("short font header")
    table_count = struct.unpack_from(">H", data, 4)[0]
    tables = {}
    for index in range(table_count):
        tag, _, offset, length = struct.unpack_from(">4sIII", data, 12 + 16 * index)
        if offset + length > len(data):
            raise ValueError("font table exceeds input")
        tables[tag] = (offset, length)
    offset, length = tables[b"name"]
    if length < 6:
        raise ValueError("short font name table")
    _, count, string_offset = struct.unpack_from(">HHH", data, offset)
    result: dict[str, str] = {}
    for index in range(count):
        platform, _, _, name_id, size, relative = struct.unpack_from(
            ">HHHHHH", data, offset + 6 + 12 * index,
        )
        if name_id not in (0, 5, 13, 14):
            continue
        start = offset + string_offset + relative
        if start + size > offset + length:
            raise ValueError("font name exceeds table")
        value = data[start:start + size].decode("utf-16-be" if platform == 3 else "mac_roman")
        key = {0: "copyright", 5: "version", 13: "licence", 14: "licence_url"}[name_id]
        if key in result and result[key] != value:
            raise ValueError(f"conflicting font {key} records")
        result[key] = value
    if set(result) != {"copyright", "version", "licence", "licence_url"}:
        raise ValueError("font licence metadata incomplete")
    return result


def collect(source: Path, artifact: Path, fonts: dict[str, Path], original_path: Path) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    source_commit = identity["source"]["source_commit"]["value"]
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image")
    check(artifact)
    original = original_path.read_bytes()
    if sha256(original) != ORIGINAL_LICENSE_HASH or original != SOURCE_LICENSE.read_bytes():
        raise ValueError("original Debian licence differs from pinned source copy")
    names = {}
    for weight, path in fonts.items():
        data = path.read_bytes()
        if sha256(data) != FONT_HASHES[weight]:
            raise ValueError(f"wrong {weight} font bytes")
        names[weight] = font_names(data)
        if names[weight]["version"] != "Version 1.10":
            raise ValueError(f"wrong {weight} internal version")
        if names[weight]["licence"] != "Licensed under the Apache License, Version 2.0":
            raise ValueError(f"wrong {weight} licence declaration")
        if names[weight]["licence_url"] != "http://www.apache.org/licenses/LICENSE-2.0":
            raise ValueError(f"wrong {weight} licence URL")
    source_licence = tracked_bytes(source, "ui/graphics/licenses/Apache-2.0.txt")
    source_notice = tracked_bytes(source, "ui/graphics/THIRD-PARTY.md")
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            license_path = "licenses/OpenSans-Apache-2.0.txt"
            notice_path = "licenses/OpenSans-NOTICE.md"
            packaged_licence = inner.read(license_path)
            packaged_notice = inner.read(notice_path)
            package_paths = set(inner.namelist())
    if packaged_licence != source_licence or packaged_notice != source_notice:
        raise ValueError("packaged Open Sans files differ from selected repository files")
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())["entries"]
    mapped = {item["package_path"]: item["sha256"] for item in package_files}
    if mapped[license_path] != sha256(packaged_licence) or mapped[notice_path] != sha256(packaged_notice):
        raise ValueError("Open Sans package map differs")
    notice_reference = "licenses/Apache-2.0.txt"
    if notice_reference not in packaged_notice.decode("utf-8") or notice_reference in package_paths:
        raise ValueError("Open Sans notice path condition changed")
    if packaged_licence == original or packaged_licence.split() != original.split():
        raise ValueError("original/package licence comparison changed")
    return {
        "schema": "baryonos.j20-open-sans-license.v1",
        "source_commit": source_commit,
        "artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "upstream_source": {
            "package": "Debian fonts-open-sans 1.11-2",
            "licence_url": "https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/Apache%20License.txt",
            "copyright_url": "https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/debian/copyright",
            "licence_sha256": sha256(original), "licence_bytes": len(original),
            "preserved_original_path": "docs/legal/j20-open-sans-apache-source.txt",
        },
        "font_name_tables": {
            weight: {"sha256": FONT_HASHES[weight], **names[weight]}
            for weight in ("regular", "semibold")
        },
        "package_licence": {
            "path": license_path, "sha256": sha256(packaged_licence),
            "bytes": len(packaged_licence), "byte_identical_to_original": False,
            "word_sequence_identical_to_original": True,
        },
        "package_notice": {
            "path": notice_path, "sha256": sha256(packaged_notice),
            "referenced_licence_path": notice_reference,
            "referenced_path_present": False,
            "actual_licence_path": license_path,
        },
        "evidence_limit": "This checks the two exact Open Sans TTFs and selected ZIP. The copy differs from Debian's source licence only in formatting, so byte inequality alone does not establish an Apache-2.0 section 4 violation. The notice link is absent from the ZIP. A corrected package and all other component duties remain unverified.",
    }


def main() -> int:
    if len(sys.argv) != 7 or sys.argv[6] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP REGULAR_TTF SEMIBOLD_TTF ORIGINAL_LICENSE --write|--check", file=sys.stderr)
        return 2
    try:
        record = collect(
            Path(sys.argv[1]), Path(sys.argv[2]),
            {"regular": Path(sys.argv[3]), "semibold": Path(sys.argv[4])},
            Path(sys.argv[5]),
        )
        content = json.dumps(record, indent=2, ensure_ascii=False) + "\n"
        if sys.argv[6] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("Open Sans licence audit record differs")
        print(f"source={record['upstream_source']['licence_sha256']} "
              f"package={record['package_licence']['sha256']} "
              f"notice_path_present={record['package_notice']['referenced_path_present']}")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            struct.error, subprocess.CalledProcessError) as error:
        print(f"Open Sans licence audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
