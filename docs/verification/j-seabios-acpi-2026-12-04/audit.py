"""Bind the selected SeaBIOS ROM's ACPI DSDT AML to its pinned package and source."""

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
OUTPUT = LEGAL / "j20-seabios-acpi-dsdt.json"
ROOT = "seabios-1.16.3"
LGPL2_SHA256 = "cc535c21133c895b56b374c8a1dc1eb948d99003ed2b47372069456b62f42b24"
LGPL2_URL = "https://ftp.gnu.org/pub/gnu/Licenses/lgpl-2.0.txt"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def member_bytes(tar: tarfile.TarFile, name: str) -> bytes:
    member = tar.getmember(name)
    if not member.isfile() or member.issym() or member.islnk():
        raise ValueError(f"unsafe archive member: {name}")
    stream = tar.extractfile(member)
    if stream is None:
        raise ValueError(f"missing archive member: {name}")
    return stream.read()


def collect(source: Path, artifact: Path, deb: Path, orig: Path, debian: Path) -> dict:
    source_commit = json.loads((LEGAL / "j00-build-identity.json").read_text())["source"]["source_commit"]["value"]
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=source,
                          capture_output=True, text=True, check=True).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image")
    check(artifact)
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())
    package_hash = package_files["upstream_deb_sha256"]["seabios"]
    file_entry = next(x for x in package_files["entries"] if x["package_path"] == "bios-256k.bin")
    source_record = json.loads((LEGAL / "j20-seabios-original-texts.json").read_text())
    spec = source_record["versions"]["1.16.3-2"]["source_files"]
    paths = {"deb": deb, "orig": orig, "debian": debian}
    pinned = {"deb": package_hash, "orig": spec["orig"]["sha256"],
              "debian": spec["debian"]["sha256"]}
    data = {}
    for role, path in paths.items():
        blob = path.read_bytes()
        if sha256(blob) != pinned[role]:
            raise ValueError(f"wrong {role} source/package bytes")
        data[role] = blob
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            published_rom = inner.read("bios-256k.bin")
            package_payloads = {name: inner.read(name) for name in inner.namelist()}
    if sha256(published_rom) != file_entry["sha256"] or len(published_rom) != file_entry["size_bytes"]:
        raise ValueError("selected ROM package-map mismatch")
    deb_tar_bytes = subprocess.run(["dpkg-deb", "--fsys-tarfile", str(deb)],
                                   capture_output=True, check=True).stdout
    with tarfile.open(fileobj=io.BytesIO(deb_tar_bytes), mode="r:") as package_tar:
        package_rom = member_bytes(package_tar, "./usr/share/seabios/bios-256k.bin")
        aml = member_bytes(package_tar, "./usr/share/seabios/acpi-dsdt.aml")
    if package_rom != published_rom:
        raise ValueError("selected ROM differs from pinned Debian package")
    if len(aml) < 8 or aml[:4] != b"DSDT" or int.from_bytes(aml[4:8], "little") != len(aml):
        raise ValueError("package AML has invalid DSDT length")
    offset = published_rom.find(aml)
    if offset < 0 or published_rom.find(aml, offset + 1) != -1:
        raise ValueError("package AML is absent or not unique in selected ROM")
    with tarfile.open(fileobj=io.BytesIO(data["orig"]), mode="r:gz") as upstream:
        dsl = member_bytes(upstream, ROOT + "/src/fw/acpi-dsdt.dsl")
        acpi_source = member_bytes(upstream, ROOT + "/src/fw/acpi.c")
        makefile = member_bytes(upstream, ROOT + "/Makefile")
        shipped_hex = member_bytes(upstream, ROOT + "/src/fw/acpi-dsdt.hex")
    if b"GNU Lesser General Public" not in dsl[:1024] or b"License version 2" not in dsl[:1024]:
        raise ValueError("upstream DSL licence marker differs")
    if b'#include "fw/acpi-dsdt.hex"' not in acpi_source or b"memcpy(dsdt, AmlCode, sizeof(AmlCode))" not in acpi_source:
        raise ValueError("upstream ROM inclusion route differs")
    if b"%.hex: %.dsl" not in makefile or b"iasl: src/fw/acpi-dsdt.hex" not in makefile:
        raise ValueError("upstream DSL build route differs")
    with tarfile.open(fileobj=io.BytesIO(data["debian"]), mode="r:xz") as debian_tar:
        rules = member_bytes(debian_tar, "debian/rules")
    if b"rm -f src/fw/*.hex" not in rules or b"bios-256k-config = QEMU=y ROM_SIZE=256" not in rules:
        raise ValueError("Debian ROM build route differs")
    if b"dh_install build/*.bin build/src/fw/*dsdt.aml" not in rules:
        raise ValueError("Debian AML install route differs")
    old_aml = bytes(int(x, 16) for x in re.findall(rb"0x([0-9a-fA-F]{2})", shipped_hex))
    lgpl2_text = (LEGAL / "j20-seabios-LGPL-2.0.txt").read_bytes()
    if sha256(lgpl2_text) != LGPL2_SHA256 or b"GNU LIBRARY GENERAL PUBLIC LICENSE" not in lgpl2_text[:100]:
        raise ValueError("preserved LGPL version 2 text differs from GNU source")
    if any(lgpl2_text in payload for payload in package_payloads.values()):
        raise ValueError("selected package now contains exact LGPL version 2 text bytes")
    return {
        "schema": "baryonos.j20-seabios-acpi-dsdt.v1",
        "source_commit": source_commit,
        "artifact_sha256": source_record["selected_artifact_sha256"],
        "debian_package_sha256": package_hash,
        "source_archive_sha256": pinned["orig"],
        "debian_patch_archive_sha256": pinned["debian"],
        "published_rom_sha256": sha256(published_rom),
        "debian_package_rom_matches_published": True,
        "debian_package_aml_sha256": sha256(aml),
        "aml_size_bytes": len(aml),
        "aml_occurrences_in_published_rom": 1,
        "aml_offset_in_published_rom": offset,
        "upstream_dsl_path": "src/fw/acpi-dsdt.dsl",
        "upstream_dsl_sha256": sha256(dsl),
        "upstream_dsl_header_says_lgpl_version_2": True,
        "upstream_acpi_source_sha256": sha256(acpi_source),
        "upstream_makefile_sha256": sha256(makefile),
        "debian_rules_sha256": sha256(rules),
        "upstream_shipped_generated_hex_aml_size_bytes": len(old_aml),
        "upstream_shipped_generated_hex_matches_package_aml": old_aml == aml,
        "original_lgpl2_text_url": LGPL2_URL,
        "original_lgpl2_text_sha256": LGPL2_SHA256,
        "selected_package_contains_exact_lgpl2_text_bytes": False,
        "evidence_limit": "The exact Debian package AML appears once at an exact offset in the published SeaBIOS ROM. Pinned upstream DSL and ACPI source headers plus Makefile and Debian rules connect that AML to the LGPL version 2 source through an inspected build route. The upstream tarball's pre-generated hex differs from the Debian-built AML. The original GNU Library GPL v2 text is preserved in J evidence but absent as exact bytes from the selected package; alternative formatting was not excluded. iasl was unavailable, so the DSL-to-AML transform was not independently reproduced. This audit does not establish all firmware-linked sources, licence-text delivery through another route, or legal compliance.",
    }


def main() -> int:
    if len(sys.argv) != 7 or sys.argv[6] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP SEABIOS_DEB ORIG_TAR DEBIAN_TAR --write|--check", file=sys.stderr)
        return 2
    try:
        result = collect(*(Path(x) for x in sys.argv[1:6]))
        content = json.dumps(result, indent=2) + "\n"
        if sys.argv[6] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("SeaBIOS ACPI record differs")
        print(f"rom={result['published_rom_sha256']} aml={result['debian_package_aml_sha256']} offset={result['aml_offset_in_published_rom']}")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"SeaBIOS ACPI audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
