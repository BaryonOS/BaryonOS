"""Build and validate the selected image's incomplete SPDX file-level draft."""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

import jsonschema


LEGAL = Path(__file__).parents[2] / "legal"
CREATED_UTC = "2026-12-04T09:02:30Z"
SCHEMA_SHA256 = "4126dc29f15e92feec92e9622f4939131ad58b125d6f578aa93e980a6e6f3212"
PACKAGE_ID = "SPDXRef-SelectedImagePackage"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def file_id(name: str) -> str:
    return "SPDXRef-File-" + sha256(name.encode("utf-8"))[:16]


def component_id(kind: str, name: str, version: str) -> str:
    return "SPDXRef-Component-" + sha256(f"{kind}:{name}:{version}".encode("utf-8"))[:16]


def component_records(source_commit: str) -> tuple[list[dict], list[dict], list[dict]]:
    candidates = json.loads((LEGAL / "j10-cargo-candidates.json").read_text())
    registry = json.loads((LEGAL / "j10-registry-crates.json").read_text())
    vendored = json.loads((LEGAL / "j10-vendored-crates.json").read_text())
    if any(record["source_commit"] != source_commit for record in (candidates, registry, vendored)):
        raise ValueError("Cargo candidate provenance belongs to another source commit")
    entries = candidates["packages"]
    if len(entries) != 55:
        raise ValueError("Cargo candidate count changed")
    registry_by_key = {(entry["name"], entry["version"]): entry for entry in registry["packages"]}
    vendored_by_key = {(entry["name"], entry["version"]): entry for entry in vendored["packages"]}
    if len(registry_by_key) != 21 or len(vendored_by_key) != 2:
        raise ValueError("verified external package counts changed")
    packages = []
    relationships = []
    dispositions = []
    seen = set()
    for item in entries:
        kind, name, version = item["kind"], item["name"], item["version"]
        key = (kind, name, version)
        if key in seen or kind not in {"registry", "vendored", "project-source"}:
            raise ValueError("duplicate or unexpected Cargo candidate")
        seen.add(key)
        spdx_id = component_id(*key)
        evidence = "j10-cargo-candidates.json"
        source_info = f"Cargo-reachable from {', '.join(item['reachable_from'])}; source commit {source_commit}."
        package = {
            "SPDXID": spdx_id,
            "name": name,
            "versionInfo": version,
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False,
            "licenseDeclared": item["license_declared"] or "NOASSERTION",
            "licenseConcluded": "NOASSERTION",
            "copyrightText": "NOASSERTION",
            "sourceInfo": source_info,
            "comment": "Cargo dependency-closure candidate only; actual image inclusion and final licence choice are unresolved.",
        }
        if kind == "registry":
            detail = registry_by_key.pop((name, version))
            evidence = "j10-registry-crates.json"
            package["downloadLocation"] = detail["upstream_archive_url"]
            package["packageFileName"] = f"{name}-{version}.crate"
            package["checksums"] = [{"algorithm": "SHA256", "checksumValue": detail["archive_sha256"]}]
            next_step = "Prove linked inclusion or classify build-only/outside profile; apply D3 and verify original text and notice inclusion."
        elif kind == "vendored":
            detail = vendored_by_key.pop((name, version))
            evidence = "j10-vendored-crates.json"
            package["sourceInfo"] += f" Local vendor root {detail['vendor_root']}; upstream VCS commit {detail['upstream_vcs']['git']['sha1']}; upstream archive SHA-256 {detail['upstream_archive_sha256']}; {len(detail['modified_shared_files'])} modified shared files."
            next_step = "Prove linked inclusion or classify build-only/outside profile; review local patch obligations, D3 and original text/notice inclusion."
        else:
            package["sourceInfo"] += f" Project manifest {item['manifest']}."
            next_step = "Prove linked inclusion or classify build-only/outside profile; resolve explicit MPL file scope and contributor rights."
        packages.append(package)
        relationships.append({
            "spdxElementId": PACKAGE_ID,
            "relatedSpdxElement": spdx_id,
            "relationshipType": "OTHER",
            "comment": "Cargo normal-dependency reachability candidate for this build profile; whether this component is contained in the selected image is not yet determined.",
        })
        dispositions.append({
            "spdx_id": spdx_id,
            "name": name,
            "version": version,
            "kind": kind,
            "image_classification": "unresolved",
            "license_concluded": "NOASSERTION",
            "evidence": evidence,
            "next_step": next_step,
        })
    if registry_by_key or vendored_by_key or len({component["SPDXID"] for component in packages}) != 55:
        raise ValueError("external candidate records do not reconcile")
    return packages, relationships, dispositions


def non_cargo_records(package_map: dict) -> tuple[list[dict], list[dict], dict]:
    assets = json.loads((LEGAL / "j20-assets.json").read_text())
    model_profile = json.loads((LEGAL / "j20-model-profile.json").read_text())
    if assets["source_commit"] != package_map["source_commit"] or assets["artifact_sha256"] != package_map["outer_artifact_sha256"]:
        raise ValueError("asset and package evidence belongs to different artifacts")
    if model_profile["source_commit"] != package_map["source_commit"] or model_profile["package_sha256"] != package_map["package_sha256"]:
        raise ValueError("model profile evidence belongs to another selected package")
    by_path = {item["package_path"]: item for item in package_map["entries"]}
    specifications = [
        {
            "name": "Ubuntu OVMF firmware",
            "version": "2024.02-2ubuntu0.10",
            "kind": "firmware",
            "license_declared": "NOASSERTION",
            "evidence": "j20-package-files.json; j10-f2-ovmf-source.md; j20-ovmf-modules.json",
            "members": ["OVMF_CODE.fd", "OVMF_VARS.template.fd"],
            "archive": "ovmf_2024.02-2ubuntu0.10_all.deb",
            "archive_sha256": package_map["upstream_deb_sha256"]["ovmf"],
            "source_info": "Exact image files match members of the hash-pinned Ubuntu OVMF package. The binary's module-to-source and linked-library reconciliation is incomplete.",
            "next_step": "Map every exact firmware module to source, licence and original text; resolve the unparsed firmware tail and verify notice inclusion.",
        },
        {
            "name": "Ubuntu SeaBIOS firmware",
            "version": "1.16.3-2",
            "kind": "firmware",
            "license_declared": "NOASSERTION",
            "evidence": "j20-package-files.json; j00-bundle-redistribution.md; j10-f1-public-qemu-apt.md",
            "members": ["bios-256k.bin", "VGA.rom"],
            "archive": "seabios_1.16.3-2_all.deb",
            "archive_sha256": package_map["upstream_deb_sha256"]["seabios"],
            "source_info": "Exact image files match members of the hash-pinned Ubuntu SeaBIOS package. GPL/LGPL text and Corresponding Source conditions remain unmet for this image.",
            "next_step": "Owner decides D2; for option A supply the full GPL/LGPL texts, exact source and adjacent directions, then verify availability and rebuilt bytes.",
        },
        {
            "name": "Open Sans raster atlas",
            "version": assets["open_sans"]["version"],
            "kind": "font-data",
            "license_declared": "Apache-2.0",
            "evidence": "j20-assets.json; j00-bundle-redistribution.md",
            "members": ["esp/kernel.elf"],
            "source_info": f"Exact {assets['open_sans']['atlas_bytes']}-byte atlas SHA-256 {assets['open_sans']['atlas_sha256']} occurs inside the published kernel at offset {assets['open_sans']['exact_kernel_offsets'][0]}; source {assets['open_sans']['atlas_source']}.",
            "next_step": "Correct the package notice's file references through its owner and verify upstream original text and final notice mapping.",
        },
        {
            "name": "Noto Sans Mono raster glyph data",
            "version": assets["noto_sans_mono_bitmap"]["upstream_ttf_version_from_prior_source_record"].split(";")[0],
            "kind": "font-data",
            "license_declared": "OFL-1.1",
            "evidence": "j20-assets.json; j00-bundle-redistribution.md",
            "members": ["esp/kernel.elf"],
            "source_info": f"Three exact glyph resources from noto-sans-mono-bitmap {assets['noto_sans_mono_bitmap']['crate_version']} occur inside the published kernel; upstream TTF SHA-256 {assets['noto_sans_mono_bitmap']['upstream_ttf_sha256']}.",
            "next_step": "Replace the non-identical OFL copy with original upstream bytes through its file owner; correct 0.3.2 notices for the actual 0.4.0 crate and verify any transformed glyph data.",
        },
    ]
    glyphs = assets["noto_sans_mono_bitmap"]["glyph_resources"]
    if sum(bool(item["exact_kernel_offsets"]) for item in glyphs) != 3 or not assets["open_sans"]["exact_kernel_offsets"]:
        raise ValueError("exact font-byte evidence changed")
    packages = []
    relationships = []
    dispositions = []
    for spec in specifications:
        spdx_id = component_id(spec["kind"], spec["name"], spec["version"])
        package = {
            "SPDXID": spdx_id,
            "name": spec["name"],
            "versionInfo": spec["version"],
            "downloadLocation": "NOASSERTION",
            "filesAnalyzed": False,
            "licenseDeclared": spec["license_declared"],
            "licenseConcluded": "NOASSERTION",
            "copyrightText": "NOASSERTION",
            "sourceInfo": spec["source_info"],
            "comment": "Exact firmware-file or embedded font-byte evidence exists; component-level licence/notice closure is incomplete.",
        }
        if "archive" in spec:
            package["packageFileName"] = spec["archive"]
            package["checksums"] = [{"algorithm": "SHA256", "checksumValue": spec["archive_sha256"]}]
        packages.append(package)
        for path in spec["members"]:
            if path not in by_path:
                raise ValueError(f"non-Cargo evidence refers to missing image file {path}")
            if spec["kind"] == "firmware" and by_path[path].get("package_version") != spec["version"]:
                raise ValueError(f"firmware version changed for {path}")
            relationships.append({
                "spdxElementId": file_id(path),
                "relatedSpdxElement": spdx_id,
                "relationshipType": "OTHER",
                "comment": "Exact image-file bytes match this package's Ubuntu member" if spec["kind"] == "firmware" else "Exact component data bytes were observed embedded inside this image file; this does not assert completeness of transformed assets.",
            })
        dispositions.append({
            "spdx_id": spdx_id,
            "name": spec["name"],
            "version": spec["version"],
            "kind": spec["kind"],
            "image_classification": "bundled-exact-bytes-with-incomplete-component-review",
            "license_concluded": "NOASSERTION",
            "evidence": spec["evidence"],
            "next_step": spec["next_step"],
        })
    record = {
        "schema": "baryonos.j30-spdx-non-cargo-dispositions.v1",
        "source_commit": package_map["source_commit"],
        "package_sha256": package_map["package_sha256"],
        "entries": dispositions,
        "pinned_model_status": model_profile["pinned_model"]["image_classification"],
        "pinned_model_evidence": "j20-model-profile.json",
        "other_model_status": model_profile["other_model_disposition"],
    }
    return packages, relationships, record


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


def build() -> tuple[dict, dict, dict, dict]:
    package_map = json.loads((LEGAL / "j20-package-files.json").read_text())
    entries = package_map["entries"]
    if len(entries) != 20 or len({item["package_path"] for item in entries}) != 20:
        raise ValueError("selected package map does not contain 20 unique entries")
    if len({file_id(item["package_path"]) for item in entries}) != 20:
        raise ValueError("SPDX file identifiers collide")
    dispositions = [disposition(item) for item in entries]
    component_packages, component_relationships, component_dispositions = component_records(package_map["source_commit"])
    non_cargo_packages, non_cargo_relationships, non_cargo_dispositions = non_cargo_records(package_map)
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
        "name": "BaryonOS selected Windows QEMU image — incomplete file and component inventory",
        "documentNamespace": "https://github.com/BaryonOS/BaryonOS/spdxdocs/j30-noncargo-draft-" + package_map["package_sha256"],
        "creationInfo": {
            "created": CREATED_UTC,
            "creators": ["Tool: BaryonOS Specialist J file inventory 1.0"],
            "comment": "Internal draft; Cargo packages are reachability candidates, four firmware/font components have exact-byte evidence, and full inclusion, original licence texts and distribution verdict remain open.",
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
        }, *component_packages, *non_cargo_packages],
        "files": files,
        "relationships": relationships + component_relationships + non_cargo_relationships,
    }
    disposition_record = {
        "schema": "baryonos.j30-spdx-dispositions.v1",
        "source_commit": package_map["source_commit"],
        "package_sha256": package_map["package_sha256"],
        "scope": "All 20 package files; component licences and final distribution remain open",
        "entries": dispositions,
    }
    component_record = {
        "schema": "baryonos.j30-spdx-component-dispositions.v1",
        "source_commit": package_map["source_commit"],
        "package_sha256": package_map["package_sha256"],
        "scope": "55 Cargo-reachable candidate packages; none has final image-inclusion or licence-conclusion status",
        "entries": component_dispositions,
    }
    return spdx, disposition_record, component_record, non_cargo_dispositions


def main() -> int:
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in {"--write", "--check"}:
        print("usage: build_spdx.py --write | --check SCHEMA_FILE", file=sys.stderr)
        return 2
    try:
        spdx, dispositions, components, non_cargo = build()
        if sys.argv[1] == "--write":
            if len(sys.argv) != 2:
                return 2
            (LEGAL / "j30-spdx-file-draft.json").write_text(json.dumps(spdx, indent=2) + "\n")
            (LEGAL / "j30-spdx-dispositions.json").write_text(json.dumps(dispositions, indent=2) + "\n")
            (LEGAL / "j30-spdx-component-dispositions.json").write_text(json.dumps(components, indent=2) + "\n")
            (LEGAL / "j30-spdx-non-cargo-dispositions.json").write_text(json.dumps(non_cargo, indent=2) + "\n")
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
            committed_components = json.loads((LEGAL / "j30-spdx-component-dispositions.json").read_text())
            committed_non_cargo = json.loads((LEGAL / "j30-spdx-non-cargo-dispositions.json").read_text())
            if committed != spdx or committed_dispositions != dispositions or committed_components != components or committed_non_cargo != non_cargo:
                raise ValueError("SPDX draft or dispositions differ from selected package map")
            jsonschema.validate(committed, schema)
            identifiers = {element["SPDXID"] for element in committed["packages"] + committed["files"]}
            if len(identifiers) != 80 or len(committed["packages"]) != 60 or len(committed["files"]) != 20:
                raise ValueError("SPDX package or file identifiers are incomplete or duplicated")
            if any(package.get("filesAnalyzed") is not False or "hasFiles" in package
                   for package in committed["packages"][1:]):
                raise ValueError("candidate component package improperly contains files")
            for relation in committed["relationships"]:
                if relation["spdxElementId"] not in identifiers | {"SPDXRef-DOCUMENT"} or relation["relatedSpdxElement"] not in identifiers:
                    raise ValueError("SPDX relationship has an unknown endpoint")
            if len([relation for relation in committed["relationships"] if relation["relationshipType"] == "OTHER"]) != 61:
                raise ValueError("candidate or non-Cargo component relationships are incomplete")
    except (OSError, KeyError, ValueError, jsonschema.ValidationError, jsonschema.SchemaError) as error:
        print(f"SPDX draft check failed: {error}", file=sys.stderr)
        return 1
    print(f"SPDX-2.3 draft: {len(spdx['files'])}/20 files, {len(dispositions['entries'])}/20 file dispositions, {len(components['entries'])}/55 Cargo candidates, {len(non_cargo['entries'])}/4 non-Cargo components")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
