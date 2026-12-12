#!/usr/bin/env python3
"""Verify the vendored Hayro sources against their exact upstream packages.

Every vendored file must hash to the ledger, every ledger file must come from
the pinned crates.io archive, and vendor/upstream/fork.patch must be exactly the
unified diff from upstream to the vendored tree. An empty patch means the tree
is a pristine upstream copy. No build, parse or render evidence.
"""
from pathlib import Path
import difflib
import hashlib
import json
import tarfile

BASE = Path(__file__).resolve().parent
CRATES = ("hayro-0.10.0", "hayro-interpret-0.10.0", "hayro-font-0.6.0", "hayro-syntax-0.10.0")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def upstream(archive: Path) -> dict:
    files = {}
    with tarfile.open(archive, "r:gz") as tar:
        for member in tar.getmembers():
            parts = Path(member.name).parts
            if not parts or ".." in parts or Path(member.name).is_absolute():
                raise ValueError("unsafe upstream archive path")
            if member.isfile():
                files["/".join(parts[1:])] = tar.extractfile(member).read()
    return files


def unified(crate: str, name: str, old: bytes, new: bytes) -> list:
    return list(difflib.unified_diff(
        old.decode().splitlines(keepends=True), new.decode().splitlines(keepends=True),
        fromfile=f"a/{crate}/{name}", tofile=f"b/{crate}/{name}"))


def tree(vendor: Path, crate: str) -> dict:
    paths = list((vendor / crate).rglob("*"))
    if any(path.is_symlink() for path in paths):
        raise ValueError("vendored source symlink refused")
    return {path.relative_to(vendor / crate).as_posix(): path.read_bytes()
            for path in paths if path.is_file()}


def record(base: Path = BASE) -> dict:
    """Re-record local hashes and fork.patch after a deliberate fork commit.

    Archive and upstream hashes are never rewritten; the file set must stay
    upstream's, so verify() still refuses added or removed files afterwards.
    """
    vendor = base / "vendor"
    ledger = vendor / "upstream/source-verification.json"
    proof = json.loads(ledger.read_text())
    diff = []
    for crate in CRATES:
        original, actual = upstream(vendor / "upstream" / f"{crate}.crate"), tree(vendor, crate)
        if set(original) != set(actual):
            raise ValueError(f"vendored file set changed: {crate}")
        for name in sorted(actual):
            proof["crates"][crate]["files"][name]["local_sha256"] = sha256(actual[name])
            if original[name] != actual[name]:
                diff.extend(unified(crate, name, original[name], actual[name]))
    patch = "".join(diff).encode()
    (vendor / "upstream/fork.patch").write_bytes(patch)
    proof["fork_patch_sha256"] = sha256(patch)
    ledger.write_text(json.dumps(proof, indent=1) + "\n")
    return verify(base)


def verify(base: Path = BASE) -> dict:
    vendor = base / "vendor"
    proof = json.loads((vendor / "upstream/source-verification.json").read_text())
    if tuple(proof["crates"]) != CRATES:
        raise ValueError("vendored crate set changed")
    diff, changed = [], []
    for crate in CRATES:
        expected = proof["crates"][crate]
        archive = vendor / "upstream" / f"{crate}.crate"
        if sha256(archive.read_bytes()) != expected["archive_sha256"]:
            raise ValueError(f"upstream archive checksum mismatch: {crate}")
        original = upstream(archive)
        actual = tree(vendor, crate)
        # Added or removed files are refused; a fork changes existing files only.
        if set(original) != set(actual) or set(actual) != set(expected["files"]):
            raise ValueError(f"vendored file set changed: {crate}")
        for name in sorted(actual):
            entry = expected["files"][name]
            if sha256(original[name]) != entry["upstream_sha256"]:
                raise ValueError(f"upstream file hash mismatch: {crate}/{name}")
            if sha256(actual[name]) != entry["local_sha256"]:
                raise ValueError(f"vendored source changed: {crate}/{name}")
            if original[name] != actual[name]:
                changed.append(f"{crate}/{name}")
                diff.extend(unified(crate, name, original[name], actual[name]))
    patch = (vendor / "upstream/fork.patch").read_bytes()
    if sha256(patch) != proof["fork_patch_sha256"]:
        raise ValueError("fork patch checksum mismatch")
    if "".join(diff).encode() != patch:
        raise ValueError("fork patch does not describe the exact source delta")
    return {"verified": True, "upstream_commit": proof["upstream_commit"],
            "changed_files": changed, "fork_patch_sha256": proof["fork_patch_sha256"]}


if __name__ == "__main__":
    import sys
    print(json.dumps(record() if sys.argv[1:] == ["--record"] else verify()))
