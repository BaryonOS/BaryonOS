"""Inventory EFI file names from the exact selected OVMF code image."""

from __future__ import annotations

import hashlib
import io
import json
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile


LEGAL = Path(__file__).parents[2] / "legal"
FIRMWARE_SHA256 = "ad23261d43116abc3747d59a7837fbf578c9586a8993f4eeba064cd07eccb083"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def collect(artifact: Path) -> dict:
    identity = json.loads((LEGAL / "j00-build-identity.json").read_text())
    outer = artifact.read_bytes()
    if sha256(outer) != identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"):
        raise ValueError("outer archive digest differs")
    with ZipFile(io.BytesIO(outer)) as container:
        if container.namelist() != ["NieuwOS-Testversie-Windows-QEMU.zip"]:
            raise ValueError("outer archive entry differs")
        inner = container.read(container.namelist()[0])
    if sha256(inner) != identity["artefact"]["package_zip_sha256"]["value"]:
        raise ValueError("package digest differs")
    with ZipFile(io.BytesIO(inner)) as package:
        firmware = package.read("OVMF_CODE.fd")
    if sha256(firmware) != FIRMWARE_SHA256:
        raise ValueError("OVMF firmware digest differs")

    with tempfile.TemporaryDirectory(prefix="j-ovmf-") as temporary:
        path = Path(temporary) / "OVMF_CODE.fd"
        path.write_bytes(firmware)
        result = subprocess.run(["7z", "l", "-slt", str(path)], text=True,
                                capture_output=True, check=True)
    header, separator, body = result.stdout.partition("----------\n")
    if not separator:
        raise ValueError("7z UEFI listing has no file separator")
    if "Type = UEFIf\n" not in header:
        raise ValueError("7z did not identify a UEFI firmware volume")
    if "Physical Size = 3440640\n" not in header:
        raise ValueError("7z parsed physical size changed")
    expected_tail = "Tail Size = 212992\n"
    if expected_tail not in header:
        raise ValueError("7z tail size changed; reconsider parser coverage")
    paths = [line.removeprefix("Path = ") for line in body.splitlines()
             if line.startswith("Path = ")]
    file_count = sum(line == "Folder = -" for line in body.splitlines())
    folder_count = sum(line == "Folder = +" for line in body.splitlines())
    modules = [path for path in paths if path.endswith(".efi")]
    if not modules or (len(paths), file_count, folder_count) != (189, 160, 29):
        raise ValueError("7z UEFI listing count differs")
    names = [Path(path).name for path in modules]
    return {
        "schema": "baryonos.j20-ovmf-modules.v1",
        "source_commit": identity["source"]["source_commit"]["value"],
        "firmware_sha256": FIRMWARE_SHA256,
        "firmware_source_package": "Ubuntu edk2/ovmf 2024.02-2ubuntu0.10",
        "source_evidence": "j10-f2-ovmf-source.md",
        "parser": "7-Zip UEFIf listing (-slt)",
        "parser_physical_size_bytes": 3440640,
        "parser_tail_size_bytes": 212992,
        "parser_tail_disposition": "unparsed by this listing; coverage remains open",
        "listed_entries": len(paths),
        "listed_files": file_count,
        "listed_folders": folder_count,
        "module_entries": len(modules),
        "unique_module_names": len(set(names)),
        "modules": modules,
        "evidence_limit": "EFI file names do not identify all statically linked libraries or establish module-to-source and licence correspondence. The parser reports an unparsed tail.",
    }


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: audit_ovmf_modules.py ARTIFACT_ZIP", file=sys.stderr)
        return 2
    try:
        record = collect(Path(sys.argv[1]))
        committed = json.loads((LEGAL / "j20-ovmf-modules.json").read_text())
        if record != committed:
            raise ValueError("committed OVMF module record differs from audit")
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"OVMF audit failed: {error}", file=sys.stderr)
        return 1
    print(f"firmware={record['firmware_sha256']} listed={record['listed_files']} efi={record['module_entries']} unique={record['unique_module_names']} tail={record['parser_tail_size_bytes']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
