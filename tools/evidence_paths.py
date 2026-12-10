#!/usr/bin/env python3
"""Remove host-identifying paths from evidence at the publication boundary (#713).

Raw run reports and logs under the build directory stay unchanged and local; they
remain the diagnostic source. Every tool that copies evidence into a publishable
location (``docs/verification`` and similar) passes the bytes through this module
once, after its own validation and before it writes or sums the archive.

The substitution is deterministic and uses fixed placeholders:

``<repo>``    the checkout (``ROOT``)
``<build>``   ``NOS_BUILD_DIR`` when it lies outside the checkout
``<target>``  ``NOS_TARGET_DIR`` when it lies outside the checkout
``<home>``    the current account's home directory
``<user>``    any other personal account segment matched by ``privacy_diff_scan.RULES``
``<redacted>`` a literal from the optional local ``PRIVACY_SCAN_DENYLIST``

A changed file changes its SHA-256. Every reference to its raw hash inside the
published set is rebound to the published hash, so ``SHA256SUMS``, capture
manifests and recorded log hashes stay internally consistent. The raw hash of a
changed file is never published: together with the placeholder text it would let
a reader confirm a guessed account name.

Every file that is not a known binary format is treated as text: it is decoded
as UTF-8 with ``surrogateescape``, so a stray NUL or an invalid byte in a serial
or firmware log does not exempt the file, and every byte outside a replaced path
is written back exactly as it was. Known binary formats (recognised by their
magic bytes), symlinks and special files are left alone. Network evidence such as QEMU's slirp addresses or virtual MAC addresses
is not touched; this module removes host identity, not test data.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import stat
import sys
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, ROOT, TARGET  # noqa: E402
import privacy_diff_scan as privacy  # noqa: E402

PATH_RULES = ("home-path", "windows-user-path", "macos-user-path")
HASH = re.compile(r"(?<![0-9a-f])[0-9a-f]{64}(?![0-9a-f])")
# A replaced root must end at a path boundary: /x/repo must not match /x/repo2.
TAIL = r"(?![\w.-])"


def _variants(path: str) -> set[str]:
    """Spellings of one path as it appears in text, JSON and both slash styles."""
    spellings = {path, path.replace("\\", "/"), path.replace("/", "\\")}
    escaped = set()
    for value in spellings:
        escaped.add(json.dumps(value)[1:-1])           # backslashes doubled
        escaped.add(value.replace("/", "\\/"))          # JSON-escaped forward slashes
    return {value for value in spellings | escaped if len(value) > 1}


def _windows(path: str) -> bool:
    return re.match(r"^[A-Za-z]:[\\/]", path) is not None


@dataclass
class Scrubber:
    """Deterministic host-path scrubber for one host environment."""

    root: str
    build: str | None = None
    target: str | None = None
    home: str | None = None
    denylist: list[str] = field(default_factory=list)

    def __post_init__(self) -> None:
        roots: list[tuple[str, str]] = []
        for value, token in ((self.build, "<build>"), (self.target, "<target>")):
            if value and not _inside(value, self.root):
                roots.append((value, token))
        roots.append((self.root, "<repo>"))
        if self.home and self.home.rstrip("/\\") not in ("", "/") and not _inside(self.home, self.root):
            roots.append((self.home, "<home>"))
        pairs = []
        for value, token in roots:
            flags = re.IGNORECASE if _windows(value) else 0
            for spelling in _variants(value.rstrip("/\\")):
                pairs.append((len(spelling), re.compile(re.escape(spelling) + TAIL, flags), token))
        # Longest spelling first, so a nested root wins over its parent.
        self._roots = [(pattern, token) for _, pattern, token in sorted(pairs, key=lambda item: -item[0])]
        self._literals = [re.compile(re.escape(value), re.IGNORECASE) for value in self.denylist if value]

    @classmethod
    def for_host(cls) -> "Scrubber":
        home = os.environ.get("USERPROFILE") or os.environ.get("HOME") or str(Path.home())
        return cls(root=str(ROOT), build=str(BUILD), target=str(TARGET), home=home,
                   denylist=privacy.load_denylist())

    def text(self, value: str) -> str:
        for pattern, token in self._roots:
            value = pattern.sub(token, value)
        for rule in PATH_RULES:
            for pattern in privacy.RULES[rule]:
                value = pattern.sub(lambda match, rule=rule: _user(match, rule), value)
        for pattern in self._literals:
            value = pattern.sub("<redacted>", value)
        return value

    def data(self, data: bytes) -> bytes:
        """Scrub any non-binary file; a known binary format is returned unchanged."""
        if is_binary(data):
            return data
        return _encode(self.text(_decode(data)))


# Magic bytes of binary formats that are never rewritten. Everything else is text,
# including logs that contain NUL or invalid UTF-8 bytes.
BINARY_MAGIC = (
    b"\x7fELF",            # ELF
    b"\x1f\x8b",           # gzip
    b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08",  # zip
    b"\x89PNG\r\n\x1a\n",  # PNG
    b"\xfd7zXZ\x00",       # xz
    b"\x28\xb5\x2f\xfd",   # zstd
    b"QFI\xfb",            # qcow2
)


def is_binary(data: bytes) -> bool:
    """Recognise a known binary format; a short text prefix alone never qualifies."""
    if data.startswith(BINARY_MAGIC):
        return True
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return True
    if data[:3] == b"BZh" and data[3:4].isdigit() and data[4:10] == b"1AY&SY":
        return True  # bzip2 block header
    if data[:2] == b"MZ" and len(data) >= 0x40:  # PE/COFF: MZ stub plus PE signature
        offset = int.from_bytes(data[0x3C:0x40], "little")
        return data[offset:offset + 4] == b"PE\x00\x00"
    return False


def _decode(data: bytes) -> str:
    return data.decode("utf-8", errors="surrogateescape")


def _encode(text: str) -> bytes:
    return text.encode("utf-8", errors="surrogateescape")


def _inside(path: str, root: str) -> bool:
    a, b = path.replace("\\", "/").rstrip("/"), root.replace("\\", "/").rstrip("/")
    if _windows(a) or _windows(b):
        a, b = a.lower(), b.lower()
    return a == b or a.startswith(b + "/")


def _user(match: re.Match, rule: str) -> str:
    value = match.group(1)
    if privacy._ignored(rule, value) or value.startswith("<"):
        return match.group(0)
    start, end = match.span(1)
    offset = match.start(0)
    whole = match.group(0)
    return whole[:start - offset] + "<user>" + whole[end - offset:]


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


@dataclass
class Result:
    files: dict[str, bytes]
    changed: list[str]
    rebound: int


def scrub_archive(files: dict[str, bytes], scrubber: Scrubber | None = None) -> Result:
    """Scrub a name -> bytes archive and rebind raw hashes to published hashes."""
    scrubber = scrubber or Scrubber.for_host()
    out = {name: scrubber.data(data) for name, data in files.items()}
    # superseded hash -> current hash of the same file
    current = {_sha(files[name]): _sha(out[name]) for name in out if out[name] != files[name]}
    rebound = 0
    for _ in range(len(files) + 1):
        progress = False
        for name, data in out.items():
            if is_binary(data):
                continue
            text = _decode(data)
            hits = [match for match in HASH.findall(text) if match in current]
            if not hits:
                continue
            new = HASH.sub(lambda match: current.get(match.group(0), match.group(0)), text)
            new = _encode(new)
            old_hash, new_hash = _sha(data), _sha(new)
            out[name] = new
            for key, value in current.items():
                if value == old_hash:
                    current[key] = new_hash
            current[old_hash] = new_hash
            rebound += len(hits)
            progress = True
        if not progress:
            break
    else:
        raise ValueError("hash references did not converge")
    return Result(out, sorted(name for name in out if out[name] != files[name]), rebound)


def _regular_files(directory: Path) -> dict[str, Path]:
    found = {}
    for path in sorted(directory.rglob("*")):
        info = path.lstat()
        if stat.S_ISREG(info.st_mode):
            found[path.relative_to(directory).as_posix()] = path
        elif not stat.S_ISDIR(info.st_mode):
            continue  # symlinks and special files are never read or rewritten
    return found


def scrub_tree(directory: Path, scrubber: Scrubber | None = None) -> Result:
    """Scrub every regular file below a staged evidence directory in place."""
    directory = Path(directory)
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("expected a real evidence directory")
    paths = _regular_files(directory)
    result = scrub_archive({name: path.read_bytes() for name, path in paths.items()}, scrubber)
    for name in result.changed:
        path = paths[name]
        mode = path.stat().st_mode
        path.write_bytes(result.files[name])
        os.chmod(path, stat.S_IMODE(mode))
    return result


def report(result: Result) -> str:
    return (f"evidence_paths: {len(result.changed)} file(s) scrubbed, "
            f"{result.rebound} hash reference(s) rebound")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)
    scrub = sub.add_parser("scrub", help="scrub a staged evidence directory in place")
    scrub.add_argument("directory", type=Path)
    check = sub.add_parser("check", help="exit 1 when a path would change; values are not printed")
    check.add_argument("paths", type=Path, nargs="+")
    sub.add_parser("filter", help="scrub standard input to standard output")
    args = parser.parse_args(argv)
    scrubber = Scrubber.for_host()
    if args.command == "filter":
        sys.stdout.buffer.write(scrubber.data(sys.stdin.buffer.read()))
        return 0
    if args.command == "scrub":
        print(report(scrub_tree(args.directory, scrubber)))
        return 0
    status = 0
    for target in args.paths:
        files = _regular_files(target) if target.is_dir() else {target.name: target}
        for name, path in files.items():
            data = path.read_bytes()
            if scrubber.data(data) != data:
                print(f"{target / name if target.is_dir() else target}: host path or identity found")
                status = 1
    return status


if __name__ == "__main__":
    raise SystemExit(main())
