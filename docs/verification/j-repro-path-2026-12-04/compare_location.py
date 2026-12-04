"""Compare exact ELF bytes and file-backed load segments across source locations."""

from __future__ import annotations

import hashlib
import json
import struct
import sys
from pathlib import Path


RECORD = Path(__file__).parents[2] / "legal/j20-rebuild-path-diagnosis.json"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def inspect(path: Path) -> dict:
    data = path.read_bytes()
    if data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError(f"not a little-endian ELF64: {path.name}")
    header = struct.unpack_from("<16sHHIQQQIHHHHHH", data)
    program_offset, program_size, program_count = header[5], header[9], header[10]
    if program_size != 56 or program_offset + program_size * program_count > len(data):
        raise ValueError(f"invalid program header table: {path.name}")
    segments = []
    for index in range(program_count):
        item = struct.unpack_from("<IIQQQQQQ", data, program_offset + index * program_size)
        if item[0] != 1:
            continue
        offset, size = item[2], item[5]
        if offset + size > len(data):
            raise ValueError(f"load segment outside ELF: {path.name}")
        segments.append({"offset": offset, "bytes": size, "sha256": sha256(data[offset:offset + size])})
    if not segments:
        raise ValueError(f"no PT_LOAD segments: {path.name}")
    return {"bytes": len(data), "sha256": sha256(data), "load_segments": segments}


def collect(published: Path, first: Path, second: Path) -> dict:
    images = {
        "published": inspect(published),
        "location_a": inspect(first),
        "location_b": inspect(second),
    }
    pairs = {}
    for left, right in (("published", "location_a"), ("location_a", "location_b")):
        a = images[left]
        b = images[right]
        pairs[f"{left}_vs_{right}"] = {
            "whole_elf_equal": a["sha256"] == b["sha256"],
            "load_segments_equal": a["load_segments"] == b["load_segments"],
        }
    return {"images": images, "pairs": pairs}


def main() -> int:
    if len(sys.argv) != 4:
        print("usage: compare_location.py PUBLISHED_ELF LOCAL_A_ELF LOCAL_B_ELF", file=sys.stderr)
        return 2
    try:
        actual = collect(*(Path(arg) for arg in sys.argv[1:]))
        expected = json.loads(RECORD.read_text())["elf_comparison"]
        if actual != expected:
            raise ValueError("ELF comparison differs from recorded evidence")
    except (OSError, KeyError, ValueError, struct.error) as error:
        print(f"source-location comparison failed: {error}", file=sys.stderr)
        return 1
    hashes = [item["sha256"] for item in actual["images"].values()]
    print(f"published_vs_a_load_equal={str(actual['pairs']['published_vs_location_a']['load_segments_equal']).lower()} "
          f"a_vs_b_load_equal={str(actual['pairs']['location_a_vs_location_b']['load_segments_equal']).lower()} "
          f"all_full_hashes_distinct={str(len(set(hashes)) == 3).lower()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
