"""Compare a source-bound rebuild with the exact selected image artifact."""

from __future__ import annotations

import hashlib
import io
import json
import struct
import sys
from pathlib import Path
from zipfile import ZipFile


VERIFICATION = Path(__file__).parents[1]
sys.path.insert(0, str(VERIFICATION / "j-image-2026-12-03"))
from recheck_image import EMBEDDED, MAGIC, check  # noqa: E402


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def spans(kernel: bytes) -> list[tuple[int, int]]:
    found = []
    offset = 0
    while (offset := kernel.find(MAGIC, offset)) != -1:
        header = struct.unpack_from("<16sHHIQQQIHHHHHH", kernel, offset)
        found.append((offset, header[6] + header[11] * header[12]))
        offset += 1
    return found


def load_segments(elf: bytes) -> list[tuple[int, int, int, int, bytes]]:
    header = struct.unpack_from("<16sHHIQQQIHHHHHH", elf)
    program_offset, entry_size, count = header[5], header[9], header[10]
    segments = []
    for index in range(count):
        entry = struct.unpack_from("<IIQQQQQQ", elf, program_offset + index * entry_size)
        if entry[0] == 1:  # PT_LOAD
            offset, virtual_address, file_size = entry[2], entry[3], entry[5]
            segments.append((entry[1], virtual_address, entry[6], entry[7], elf[offset:offset + file_size]))
    return segments


def compare(artifact_zip: Path, rebuilt: Path, second_rebuilt: Path | None = None) -> dict:
    check(artifact_zip)
    legal = VERIFICATION.parent / "legal"
    identity = json.loads((legal / "j00-build-identity.json").read_text())
    build_manifest = json.loads((rebuilt / "manifest.json").read_text())
    expected_source = identity["source"]["source_sha256_fingerprint"]["value"]
    if build_manifest["source_sha256"] != expected_source:
        raise ValueError("rebuild source fingerprint differs from selected image")
    with ZipFile(artifact_zip) as outer:
        with ZipFile(io.BytesIO(outer.read("NieuwOS-Testversie-Windows-QEMU.zip"))) as inner:
            published_kernel = inner.read("esp/kernel.elf")
            published_loader = inner.read("esp/EFI/BOOT/BOOTX64.EFI")
    rebuilt_kernel = (rebuilt / "esp/kernel.elf").read_bytes()
    rebuilt_loader = (rebuilt / "esp/EFI/BOOT/BOOTX64.EFI").read_bytes()
    published_spans, rebuilt_spans = spans(published_kernel), spans(rebuilt_kernel)
    if len(published_spans) != len(rebuilt_spans) or len(published_spans) != len(EMBEDDED) + 1:
        raise ValueError("unexpected embedded ELF count")
    embedded = []
    for (name, _, _, _), (published_offset, published_length), (rebuilt_offset, rebuilt_length) in zip(
        EMBEDDED, published_spans[1:], rebuilt_spans[1:], strict=True
    ):
        published_bytes = published_kernel[published_offset:published_offset + published_length]
        rebuilt_bytes = rebuilt_kernel[rebuilt_offset:rebuilt_offset + rebuilt_length]
        embedded.append({
            "role": name,
            "published_offset": published_offset,
            "published_bytes": published_length,
            "published_sha256": sha256(published_bytes),
            "rebuilt_offset": rebuilt_offset,
            "rebuilt_bytes": rebuilt_length,
            "rebuilt_sha256": sha256(rebuilt_bytes),
            "identical": published_bytes == rebuilt_bytes,
            "load_segments_identical": load_segments(published_bytes) == load_segments(rebuilt_bytes),
        })
    result = {
        "schema": "baryonos.j20-rebuild-comparison.v1",
        "source_commit": identity["source"]["source_commit"]["value"],
        "profile": build_manifest["kernel_feature"],
        "source_fingerprint": expected_source,
        "source_fingerprint_identical": True,
        "toolchain": identity["build"]["toolchain"]["rustc"],
        "published_artifact_sha256": identity["artefact"]["github_artifact"]["digest"].removeprefix("sha256:"),
        "top_level_binaries": {
            "kernel": {"published_sha256": sha256(published_kernel), "rebuilt_sha256": sha256(rebuilt_kernel),
                       "identical": published_kernel == rebuilt_kernel},
            "loader": {"published_sha256": sha256(published_loader), "rebuilt_sha256": sha256(rebuilt_loader),
                       "identical": published_loader == rebuilt_loader},
        },
        "embedded_elfs": embedded,
        "complete_package_reproduced": False,
        "evidence_limit": "This compares exact build outputs to the published package. Host firmware versions differ; complete package rebuilding was not attempted.",
    }
    if second_rebuilt is not None:
        second_manifest = json.loads((second_rebuilt / "manifest.json").read_text())
        if second_manifest["source_sha256"] != expected_source:
            raise ValueError("second rebuild source fingerprint differs from selected image")
        result["same_host_second_build"] = {
            "separate_build_and_target_directories": True,
            "kernel_identical": rebuilt_kernel == (second_rebuilt / "esp/kernel.elf").read_bytes(),
            "loader_identical": rebuilt_loader == (second_rebuilt / "esp/EFI/BOOT/BOOTX64.EFI").read_bytes(),
        }
    return result


if __name__ == "__main__":
    if len(sys.argv) not in (4, 5):
        print("usage: compare_rebuild.py ARTIFACT_ZIP REBUILD_DIR OUTPUT_JSON [SECOND_REBUILD_DIR]", file=sys.stderr)
        raise SystemExit(2)
    try:
        data = compare(Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[4]) if len(sys.argv) == 5 else None)
    except (OSError, ValueError, KeyError, AssertionError, struct.error) as error:
        print(f"rebuild comparison failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
    Path(sys.argv[3]).write_text(json.dumps(data, indent=2) + "\n")
    matching = sum(item["identical"] for item in data["embedded_elfs"])
    print(f"source=match loader={data['top_level_binaries']['loader']['identical']} "
          f"kernel={data['top_level_binaries']['kernel']['identical']} embedded={matching}/7")
