"""Verify the exact smoltcp archive and the complete local fork delta."""

from __future__ import annotations

import difflib
import hashlib
import json
import tarfile
from pathlib import Path

BASE = Path(__file__).resolve().parent
CRATE = "smoltcp-0.14.0"
ARCHIVE_SHA256 = "b6f8b28ad56c6e35524a37dd492af5d1a47e31e1a4d175cd12f89c075f01980f"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def tree_hash(files: dict[str, bytes]) -> str:
    digest = hashlib.sha256()
    for name in sorted(files):
        path = name.encode()
        data = files[name]
        digest.update(len(path).to_bytes(4, "big"))
        digest.update(path)
        digest.update(len(data).to_bytes(8, "big"))
        digest.update(data)
    return digest.hexdigest()


def upstream(archive: Path) -> dict[str, bytes]:
    files = {}
    with tarfile.open(archive, "r:gz") as source:
        for member in source.getmembers():
            path = Path(member.name)
            if path.is_absolute() or ".." in path.parts or path.parts[:1] != (CRATE,):
                raise ValueError("unsafe upstream archive path")
            if member.issym() or member.islnk():
                raise ValueError("upstream source link refused")
            if member.isfile():
                files[Path(*path.parts[1:]).as_posix()] = source.extractfile(member).read()
    return files


def local(vendor: Path) -> dict[str, bytes]:
    paths = list(vendor.rglob("*"))
    if any(path.is_symlink() for path in paths):
        raise ValueError("vendored source symlink refused")
    return {
        path.relative_to(vendor).as_posix(): path.read_bytes()
        for path in paths
        if path.is_file()
    }


def verify(base: Path = BASE) -> dict[str, object]:
    vendor = base.parent / "net-stack-vendor"
    proof = json.loads((vendor / "upstream/source-verification.json").read_text())
    archive = vendor / f"upstream/{CRATE}.crate"
    if (proof.get("archive_sha256") != ARCHIVE_SHA256
            or sha256(archive.read_bytes()) != ARCHIVE_SHA256):
        raise ValueError("upstream archive checksum mismatch")

    original = upstream(archive)
    actual = local(vendor / CRATE)
    if set(original) != set(actual) or len(actual) != proof["file_count"]:
        raise ValueError("vendored file set changed")
    if tree_hash(original) != proof["upstream_tree_sha256"]:
        raise ValueError("upstream source tree mismatch")
    if tree_hash(actual) != proof["local_tree_sha256"]:
        raise ValueError("vendored source tree changed")

    changed = sorted(name for name in original if original[name] != actual[name])
    if changed != proof["changed_files"]:
        raise ValueError("vendored change set changed")
    try:
        decoded = {
            name: (original[name].decode(), actual[name].decode())
            for name in changed
        }
    except UnicodeDecodeError as error:
        raise ValueError("vendored source is not UTF-8") from error
    for name, (upstream_source, local_source) in decoded.items():
        # shortcut: changed text must end in newline; add Git no-newline markers if a future fork needs otherwise.
        if not upstream_source.endswith("\n") or not local_source.endswith("\n"):
            raise ValueError(f"{name}: changed source lacks final newline")
    diff = "".join(
        "".join(
            difflib.unified_diff(
                decoded[name][0].splitlines(keepends=True),
                decoded[name][1].splitlines(keepends=True),
                fromfile=f"a/{CRATE}/{name}",
                tofile=f"b/{CRATE}/{name}",
            )
        )
        for name in changed
    ).encode()
    patch = (vendor / "upstream/fork.patch").read_bytes()
    if sha256(patch) != proof["fork_patch_sha256"] or patch != diff:
        raise ValueError("fork patch does not describe the exact source delta")
    return {
        "verified": True,
        "file_count": len(actual),
        "changed_files": changed,
        "fork_patch_sha256": proof["fork_patch_sha256"],
    }


if __name__ == "__main__":
    print(json.dumps(verify(), sort_keys=True))
