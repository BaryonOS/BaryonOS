"""Build and validate the selected image's incomplete SPDX file-level draft."""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

import jsonschema


LEGAL = Path(__file__).parents[2] / "legal"
CREATED_UTC = "2026-12-04T08:43:53Z"
SCHEMA_SHA256 = "4126dc29f15e92feec92e9622f4939131ad58b125d6f578aa93e980a6e6f3212"
PACKAGE_ID = "SPDXRef-SelectedImagePackage"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def file_id(name: str) -> str:
    return "SPDXRef-File-" + sha256(name.encode("utf-8"))[:16]


def disposition(item: dict) -> dict:
    name = item["package_path"]
    if name in {"OVMF_CODE.fd", "OVMF_VARS.template.fd"}:
        status = "firmware-module-and-original-text-review-open"
        next_step = "J maps exact firmware modules to versioned edk2 source and original licence texts; R includes the approved set after GOLF."
    elif name in {"bios-256k.bin", "VGA.rom", "licenses/SeaBIOS-COPYRIGHT"}:
        status = "SeaBIOS-D2-and-full-GNU-texts-open"
        next_step = "Project owner decides D2; J verifies GPL-3.0 section 6 and full GNU text/source inclusion before distribution."
    elif name == "licenses/NotoSansMono-OFL.txt":
        status = "upstream-original-text-mismatch"
        next_step = "File owner replaces the copy with the exact upstream OFL text after GOLF; J verifies bytes and notices."
    elif name in {"esp/kernel.elf", "esp/EFI/BOOT/BOOTX64.EFI"}:
        status = "linked-component-classification-open"
        next_step = "J reconciles linked crates and embedded assets with source and licence records; R reproduces the package after GOLF."
    elif name in {"manifest.json", "volume.empty.img"}:
        status = "generated-file-licence-scope-open"
        next_step = "J classifies the generated data's licence and source references in the final package."
    elif name.startswith("licenses/"):
        status = "notice-and-original-text-review-open"
        next_step = "J checks this copied notice or text against upstream originals and the final component manifest; file owner fixes discrepancies."
    else:
        status = "project-file-licence-scope-open"
        next_step = "J checks the exact source file against the explicit MPL file register and contributor rights before the final declaration."
    return {
        "package_path": name,
        "sha256": item["sha256"],
        "license_concluded": "NOASSERTION",
        "status": status,
        "next_step": next_step,
    }


def build() -> tuple[dict, dict]:
    package_map = json.loads((LEGAL / "j20-package-files.json").read_text())
    entries = package_map["entries"]
    if len(entries) != 20 or len({item["package_path"] for item in entries}) != 20:
        raise ValueError("selected package map does not contain 20 unique entries")
    if len({file_id(item["package_path"]) for item in entries}) != 20:
        raise ValueError("SPDX file identifiers collide")
    dispositions = [disposition(item) for item in entries]
    disposition_by_name = {item["package_path"]: item for item in dispositions}
    files = []
    relationships = [{"spdxElementId": "SPDXRef-DOCUMENT", "relatedSpdxElement": PACKAGE_ID,
                      "relationshipType": "DESCRIBES"}]
    for item in entries:
        name = item["package_path"]
        spdx_id = file_id(name)
        decision = disposition_by_name[name]
        files.append({
            "SPDXID": spdx_id,
            "fileName": "./" + name,
            "checksums": [{"algorithm": "SHA256", "checksumValue": item["sha256"]}],
            "licenseConcluded": "NOASSERTION",
            "licenseInfoInFiles": ["NOASSERTION"],
            "copyrightText": "NOASSERTION",
            "licenseComments": decision["status"] + ": " + decision["next_step"],
        })
        relationships.append({"spdxElementId": PACKAGE_ID, "relatedSpdxElement": spdx_id,
                              "relationshipType": "CONTAINS"})
    spdx = {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": "BaryonOS selected Windows QEMU image — incomplete file-level inventory",
        "documentNamespace": "https://github.com/BaryonOS/BaryonOS/spdxdocs/j30-file-draft-" + package_map["package_sha256"],
        "creationInfo": {
            "created": CREATED_UTC,
            "creators": ["Tool: BaryonOS Specialist J file inventory 1.0"],
            "comment": "Internal draft; linked components, original licence texts and distribution verdict remain open.",
        },
        "documentDescribes": [PACKAGE_ID],
        "packages": [{
            "SPDXID": PACKAGE_ID,
            "name": "NieuwOS-Testversie-Windows-QEMU.zip",
            "packageFileName": "NieuwOS-Testversie-Windows-QEMU.zip",
            "versionInfo": package_map["source_commit"],
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": True,
            "hasFiles": [file_id(item["package_path"]) for item in entries],
            "checksums": [{"algorithm": "SHA256", "checksumValue": package_map["package_sha256"]}],
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": "NOASSERTION",
            "copyrightText": "NOASSERTION",
            "comment": "File-level draft only; the Rust, firmware and asset component inventory is incomplete and is not a release approval.",
        }],
        "files": files,
        "relationships": relationships,
    }
    disposition_record = {
        "schema": "baryonos.j30-spdx-dispositions.v1",
        "source_commit": package_map["source_commit"],
        "package_sha256": package_map["package_sha256"],
        "scope": "All 20 package files; component licences and final distribution remain open",
        "entries": dispositions,
    }
    return spdx, disposition_record


def main() -> int:
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in {"--write", "--check"}:
        print("usage: build_spdx.py --write | --check SCHEMA_FILE", file=sys.stderr)
        return 2
    try:
        spdx, dispositions = build()
        if sys.argv[1] == "--write":
            if len(sys.argv) != 2:
                return 2
            (LEGAL / "j30-spdx-file-draft.json").write_text(json.dumps(spdx, indent=2) + "\n")
            (LEGAL / "j30-spdx-dispositions.json").write_text(json.dumps(dispositions, indent=2) + "\n")
        else:
            if len(sys.argv) != 3:
                return 2
            schema_bytes = Path(sys.argv[2]).read_bytes()
            if sha256(schema_bytes) != SCHEMA_SHA256:
                raise ValueError("pinned SPDX schema digest differs")
            schema = json.loads(schema_bytes)
            jsonschema.Draft201909Validator.check_schema(schema)
            committed = json.loads((LEGAL / "j30-spdx-file-draft.json").read_text())
            committed_dispositions = json.loads((LEGAL / "j30-spdx-dispositions.json").read_text())
            if committed != spdx or committed_dispositions != dispositions:
                raise ValueError("SPDX draft or dispositions differ from selected package map")
            jsonschema.validate(committed, schema)
    except (OSError, KeyError, ValueError, jsonschema.ValidationError, jsonschema.SchemaError) as error:
        print(f"SPDX draft check failed: {error}", file=sys.stderr)
        return 1
    print(f"SPDX-2.3 file-level draft: {len(spdx['files'])}/20 files, {len(dispositions['entries'])}/20 dispositions")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
