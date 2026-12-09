"""Verify original SeaBIOS GPL/LGPL texts against two pinned Ubuntu sources."""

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
OUTPUT = LEGAL / "j20-seabios-original-texts.json"
BASE_URL = "https://archive.ubuntu.com/ubuntu/pool/main/s/seabios/"
VERSIONS = {
    "1.16.3-2": {
        "dsc": ("seabios_1.16.3-2.dsc", "1a95960c0f7e5c5a4c04bed1b5c3359b7518099b15a4ab8e8d37f50b8c3f6b36"),
        "orig": ("seabios_1.16.3.orig.tar.gz", "374dd8f6938e1673b084de4b2964514f7f9fd1b60eca1c12066c484d26286272"),
        "debian": ("seabios_1.16.3-2.debian.tar.xz", "237583c39828f9f5f7bb6f40ba2321f632911ea9891ddc79f54d5e4f0c7b726d"),
        "archive_root": "seabios-1.16.3",
        "scenario": "selected test image and qemu-apt-noble.tar",
    },
    "1.17.0-1ubuntu1": {
        "dsc": ("seabios_1.17.0-1ubuntu1.dsc", "42609fa79714c46dade5e556ac0f16305f09b8adf5495435ed8f5b1d80eea6a4"),
        "orig": ("seabios_1.17.0.orig.tar.gz", "5159a35fac5c1579dd5d702001033c826ce45d30d3bd657ec1b2695455997712"),
        "debian": ("seabios_1.17.0-1ubuntu1.debian.tar.xz", "7702c3de0b1509619fac7afed32237d03ffc4e78e7bebe968b5b84dcdf8e9729"),
        "archive_root": "seabios-1.17.0",
        "scenario": "qemu-apt-resolute.tar",
    },
}
TEXTS = {
    "COPYING": ("j20-seabios-COPYING.txt", "8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903", 35147),
    "COPYING.LESSER": ("j20-seabios-COPYING.LESSER.txt", "a853c2ffec17057872340eee242ae4d96cbf2b520ae27d903e1b2fef1a5f9d1c", 7639),
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dsc_hashes(data: bytes) -> dict[str, tuple[str, int]]:
    text = data.decode("utf-8")
    section = text.split("Checksums-Sha256:\n", 1)[1].split("\nFiles:", 1)[0]
    result = {}
    for line in section.splitlines():
        match = re.fullmatch(r" ([0-9a-f]{64}) ([0-9]+) (seabios_[^ ]+)", line)
        if not match:
            raise ValueError("unexpected DSC SHA-256 line")
        result[match.group(3)] = (match.group(1), int(match.group(2)))
    return result


def source_texts(archive: bytes, root: str) -> dict[str, bytes]:
    result = {}
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as tar:
        for name in TEXTS:
            member = tar.getmember(f"{root}/{name}")
            if not member.isfile() or member.issym() or member.islnk():
                raise ValueError(f"unsafe {name} source member")
            stream = tar.extractfile(member)
            if stream is None:
                raise ValueError(f"missing {name} source member")
            result[name] = stream.read()
    return result


def collect(source: Path, artifact: Path, inputs: dict[str, dict[str, Path]]) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    source_commit = identity["source"]["source_commit"]["value"]
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=source,
        text=True, capture_output=True, check=True,
    ).stdout.strip()
    if head != source_commit:
        raise ValueError("source checkout does not match selected image")
    check(artifact)
    with ZipFile(artifact) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            paths = set(inner.namelist())
            copyright_bytes = inner.read("licenses/SeaBIOS-COPYRIGHT")
            package_payloads = {path: inner.read(path) for path in paths}
            if any(path.endswith(("GPL-3.0.txt", "LGPL-3.0.txt", "COPYING", "COPYING.LESSER")) for path in paths):
                raise ValueError("selected package licence-file state changed")
    package_files = json.loads((LEGAL / "j20-package-files.json").read_text())["entries"]
    entry = next(item for item in package_files
                 if item["package_path"] == "licenses/SeaBIOS-COPYRIGHT")
    if sha256(copyright_bytes) != entry["sha256"]:
        raise ValueError("SeaBIOS copyright package entry differs")
    if not {"1.16.3-2", "1.17.0-1ubuntu1"} <= set(inputs):
        raise ValueError("both source versions required")

    versions = {}
    for version, specification in VERSIONS.items():
        files = {}
        for role in ("dsc", "orig", "debian"):
            filename, expected = specification[role]
            data = inputs[version][role].read_bytes()
            if sha256(data) != expected:
                raise ValueError(f"wrong {version} {role} source bytes")
            files[role] = {"filename": filename, "url": BASE_URL + filename,
                           "sha256": expected, "bytes": len(data)}
        checksums = dsc_hashes(inputs[version]["dsc"].read_bytes())
        for role in ("orig", "debian"):
            item = files[role]
            if checksums[item["filename"]] != (item["sha256"], item["bytes"]):
                raise ValueError(f"DSC source hash mismatch for {item['filename']}")
        texts = source_texts(inputs[version]["orig"].read_bytes(), specification["archive_root"])
        for name, (preserved, digest, size) in TEXTS.items():
            data = texts[name]
            if sha256(data) != digest or len(data) != size or data != (LEGAL / preserved).read_bytes():
                raise ValueError(f"original {name} differs for {version}")
        versions[version] = {
            "scenario": specification["scenario"],
            "source_files": files,
            "dsc_sha256_entries_match": True,
            "original_text_sha256": {name: sha256(texts[name]) for name in TEXTS},
        }
        if any(text in payload for text in texts.values() for payload in package_payloads.values()):
            raise ValueError("selected package now contains exact upstream licence text bytes")
    return {
        "schema": "baryonos.j20-seabios-original-texts.v1",
        "source_commit": source_commit,
        "selected_artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "selected_package_seabios_copyright_sha256": sha256(copyright_bytes),
        "selected_package_has_separate_gpl_lgpl_files": False,
        "selected_package_contains_exact_upstream_text_bytes": False,
        "versions": versions,
        "preserved_original_texts": {
            name: {"path": "docs/legal/" + filename, "sha256": digest, "bytes": size}
            for name, (filename, digest, size) in TEXTS.items()
        },
        "evidence_limit": "The two Ubuntu source trios match pinned hashes and their DSC SHA-256 entries; both upstream tarballs carry byte-identical GPL-3.0 and LGPL-3.0 texts preserved in J evidence. The DSC OpenPGP signatures were not validated. The selected ZIP lacks full licence files; preservation in J evidence does not distribute them with the image or prove section 6 Corresponding Source availability. Public tar absence remains supported by the separate F1 audit, not rechecked here.",
    }


def main() -> int:
    if len(sys.argv) != 10 or sys.argv[9] not in {"--write", "--check"}:
        print("usage: audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DSC_1163 ORIG_1163 DEBIAN_1163 DSC_1170 ORIG_1170 DEBIAN_1170 --write|--check", file=sys.stderr)
        return 2
    try:
        inputs = {
            "1.16.3-2": dict(zip(("dsc", "orig", "debian"), map(Path, sys.argv[3:6]))),
            "1.17.0-1ubuntu1": dict(zip(("dsc", "orig", "debian"), map(Path, sys.argv[6:9]))),
        }
        record = collect(Path(sys.argv[1]), Path(sys.argv[2]), inputs)
        content = json.dumps(record, indent=2) + "\n"
        if sys.argv[9] == "--write":
            OUTPUT.write_text(content)
        elif OUTPUT.read_text() != content:
            raise ValueError("SeaBIOS text record differs")
        print("versions=2 original_texts=2 identical_across_versions=true selected_package_texts=false")
        return 0
    except (AssertionError, KeyError, OSError, UnicodeError, ValueError,
            tarfile.TarError, subprocess.CalledProcessError) as error:
        print(f"SeaBIOS text audit failed: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
