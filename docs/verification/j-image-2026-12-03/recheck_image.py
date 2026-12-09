"""Recheck J-00 artifact hashes and seven embedded ELF byte spans."""

from __future__ import annotations

import hashlib
import io
import json
import struct
import sys
from pathlib import Path
from zipfile import ZipFile


EMBEDDED = [
    ("desktop-init", 183200, 41816, "55f8fe63027fc6d323ed28daf87ed5aef65b122010103a21e724b4832b01f548"),
    ("keyring-service", 225016, 109872, "4bccae8d4b8f195f96dc5c20ae78ce27a6a67e57449fce159d4bffef3d5a4288"),
    ("volume-service", 334888, 98640, "506c69b14e50ab9c01850d89ece3873e1fe99dd0a09d61f71b8bd852d3768aa6"),
    ("materiaal-app", 433528, 527768, "f60aadf79ae48d4ccdea237ab2abdab6462a65f74fe4f795c2d683997d029476"),
    ("native-compositor", 961296, 79816, "2c5d0bc54b5358c723e0a16fff0b068e9efbebf235c091923ce824f993a4739b"),
    ("input-source", 1041112, 37792, "8e5b6e013609b6da039d11057d30949852237821357b34f037b6f0f1c327ec65"),
    ("input-policy", 1078904, 58336, "56f57a7bbb1117ff2426613946b89e34e96b578ef5cfd4a890ec546fa58b4d89"),
]
MAGIC = b"\x7fELF\x02\x01\x01"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def check(archive_path: Path) -> None:
    legal = Path(__file__).parents[2] / "legal"
    record = json.loads((legal / "j00-build-identity.json").read_text())
    outer_bytes = archive_path.read_bytes()
    expected_outer = record["artefact"]["github_artifact"]["digest"].removeprefix("sha256:")
    assert sha256(outer_bytes) == expected_outer, "outer archive digest"
    with ZipFile(archive_path) as outer:
        assert outer.namelist() == ["NieuwOS-Testversie-Windows-QEMU.zip"], "outer entries"
        package_bytes = outer.read(outer.namelist()[0])
    expected_inner = record["artefact"]["package_zip_sha256"]["value"]
    assert sha256(package_bytes) == expected_inner, "inner package digest"

    expected_files = {
        name: (value[0], value[1])
        for name, value in record["artefact"]["files"].items()
        if name != "tag"
    }
    expected_files["manifest.json"] = (
        "f72bd4e78f77ae19da0b7980a3725bac620d89c96f837e76c1ebcbe98ec23d80",
        4393,
    )
    with ZipFile(io.BytesIO(package_bytes)) as package:
        entries = package.infolist()
        assert len(entries) == len(expected_files) == 20, "inner entry count"
        assert len({e.filename for e in entries}) == 20, "duplicate inner path"
        for entry in entries:
            path = Path(entry.filename)
            assert not path.is_absolute() and ".." not in path.parts, "unsafe inner path"
            assert not entry.is_dir() and (entry.external_attr >> 16) & 0o170000 != 0o120000, "non-file inner entry"
            assert entry.filename in expected_files, "unlisted inner entry"
            content = package.read(entry)
            digest, length = expected_files[entry.filename]
            assert (sha256(content), len(content)) == (digest, length), entry.filename
            if entry.filename == "esp/kernel.elf":
                kernel = content

    offsets = []
    position = 0
    while (position := kernel.find(MAGIC, position)) != -1:
        offsets.append(position)
        position += 1
    assert offsets == [0] + [e[1] for e in EMBEDDED], "ELF header locations"
    for name, offset, length, digest in EMBEDDED:
        header = struct.unpack_from("<16sHHIQQQIHHHHHH", kernel, offset)
        section_end = header[6] + header[11] * header[12]
        assert section_end == length, f"{name} ELF section span"
        assert sha256(kernel[offset : offset + length]) == digest, name
    print(f"artifact={expected_outer} package={expected_inner} files=20/20 embedded=7/7")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print("usage: recheck_image.py ARTIFACT_ZIP", file=sys.stderr)
        raise SystemExit(2)
    try:
        check(Path(sys.argv[1]))
    except (AssertionError, KeyError, OSError, struct.error) as error:
        print(f"image recheck failed: {error}", file=sys.stderr)
        raise SystemExit(1) from error
