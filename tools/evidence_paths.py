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

UTF-16 text with a byte order mark keeps its byte order. Other logs use
UTF-8 with surrogateescape so stray NULs and invalid bytes survive. Opaque
evidence is never rewritten. Publication rejects matching binary content,
ambiguous NUL-separated paths, unreadable compressed logs and links.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import os
import re
import stat
import subprocess
import sys
import zlib
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import BUILD, ROOT, TARGET  # noqa: E402
import privacy_diff_scan as privacy  # noqa: E402

MAX_EXPANDED_LOG = 32 * 1024 * 1024
PATH_RULES = ("home-path", "windows-user-path", "macos-user-path")
HASH = re.compile(r"(?<![0-9a-f])[0-9a-f]{64}(?![0-9a-f])", re.IGNORECASE)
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
        return _encode(self.text(_decode(data)), data)


# Magic bytes of binary formats that are never rewritten. Everything else is text,
# including logs that contain NUL or invalid UTF-8 bytes.
UNSUPPORTED_ARCHIVES = (
    b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08",  # zip
    b"\xfd7zXZ\x00",       # xz
    b"\x28\xb5\x2f\xfd",   # zstd
)
BINARY_MAGIC = UNSUPPORTED_ARCHIVES + (
    b"\x7fELF",            # ELF
    b"\x1f\x8b",           # gzip
    b"\x89PNG\r\n\x1a\n",  # PNG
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


def _encoding(data: bytes) -> str:
    if data.startswith(b"\xff\xfe"):
        return "utf-16-le"
    if data.startswith(b"\xfe\xff"):
        return "utf-16-be"
    return "utf-8"


def _decode(data: bytes) -> str:
    codec = _encoding(data)
    try:
        return data.decode(codec, errors="surrogateescape" if codec == "utf-8" else "strict")
    except UnicodeDecodeError:
        raise ValueError("invalid UTF-16 evidence") from None


def _encode(text: str, original: bytes) -> bytes:
    return text.encode(_encoding(original), errors="surrogateescape")


class OpaqueIdentity(ValueError):
    """An identity match which cannot be removed by rewriting opaque bytes."""


def _check_opaque(data: bytes, scrubber: Scrubber, hashes: set[str] | None) -> None:
    # Search raw strings and NUL-interleaved strings without changing binary bytes.
    def check(text: str) -> None:
        # A binary prefix can end in a word character just before a drive letter.
        text = re.sub(r"(?<=\w)(?=[a-zA-Z]:[\\/])", " ", text)
        if hashes is not None:
            # A binary prefix or suffix can itself end or start with a hex digit.
            hashes.update(value.lower() for value in re.findall(r"[0-9a-fA-F]{64,}", text))
        if scrubber.text(text) != text:
            raise OpaqueIdentity("host identity in opaque evidence")

    check(data.decode("utf-8", errors="replace"))
    if b"\x00" in data:
        check(data.replace(b"\x00", b"").decode("utf-8", errors="replace"))
        # Dropping NULs alone loses Unicode names. Binary prefixes can shift alignment.
        for start in (0, 1):
            for codec in ("utf-16-le", "utf-16-be"):
                check(data[start:].decode(codec, errors="replace"))


def _publishable(data: bytes, scrubber: Scrubber, hashes: set[str] | None = None) -> bytes:
    if data.startswith(UNSUPPORTED_ARCHIVES) or (data.startswith(b"BZh") and data[3:4].isdigit()):
        raise ValueError("unsupported archive in evidence")
    out = scrubber.data(data)
    if is_binary(data):
        _check_opaque(out, scrubber, hashes)
    elif b"\x00" in out:
        _check_opaque(out, scrubber, None)
    if data.startswith(b"\x1f\x8b"):
        try:
            with gzip.GzipFile(fileobj=io.BytesIO(data), mode="rb") as stream:
                expanded = stream.read(MAX_EXPANDED_LOG + 1)
        except (OSError, EOFError, zlib.error):
            raise ValueError("invalid compressed evidence") from None
        if len(expanded) > MAX_EXPANDED_LOG or is_binary(expanded):
            raise ValueError("expected a bounded compressed text log")
        if _encoding(expanded) != "utf-8":
            decoded = _decode(expanded)
            if scrubber.text(decoded) != decoded:
                raise OpaqueIdentity("host identity in compressed evidence")
        _check_opaque(expanded, scrubber, hashes)
    return out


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
    if any(scrubber.text(name) != name for name in files):
        raise ValueError("host identity in evidence file name")
    opaque_hashes = set()
    out = {name: _publishable(data, scrubber, opaque_hashes) for name, data in files.items()}
    for name, data in out.items():
        if data != files[name] and HASH.findall(_decode(data)) != HASH.findall(_decode(files[name])):
            raise ValueError("identity removal would alter a digest")
    # superseded hash -> current hash of the same file
    current = {_sha(files[name]): _sha(out[name]) for name in out if out[name] != files[name]}
    rebound = 0
    for _ in range(len(files) + 1):
        progress = False
        for name, data in out.items():
            if is_binary(data):
                continue
            text = _decode(data)
            hits = [match for match in HASH.findall(text) if match.lower() in current]
            if not hits:
                continue
            new = HASH.sub(lambda match: current.get(match.group(0).lower(), match.group(0)), text)
            if scrubber.text(new) != new:
                raise ValueError("rebound digest conflicts with identity policy")
            new = _encode(new, data)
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
    # Inspect NUL-separated text after rebinding normal checksum records.
    if current:
        for name, data in out.items():
            if any(digest in name.lower() for digest in current):
                raise ValueError("evidence file name contains a superseded hash")
            if b"\x00" in data and not is_binary(data) and _encoding(data) == "utf-8":
                _check_opaque(data, scrubber, opaque_hashes)
    # Opaque bytes cannot be rebound, even when a nested manifest changed.
    if any(digest in token for token in opaque_hashes for digest in current):
        raise ValueError("opaque evidence refers to a superseded hash")
    return Result(out, sorted(name for name in out if out[name] != files[name]), rebound)


def publication_checksums(files: dict[str, bytes]) -> str:
    """Bind the final published bytes. Reject collisions without editing checksums."""
    if any(any(c in name for c in "\r\n\\") for name in files):
        raise ValueError("ambiguous checksum file name")
    sums = "".join(f"{_sha(data)}  {name}\n" for name, data in sorted(files.items()))
    if Scrubber.for_host().text(sums) != sums:
        raise ValueError("checksum list conflicts with identity policy")
    return sums


def build_reference(path: str | Path, build: Path) -> str:
    """Store a build-local reference without the checkout or the host prefix."""
    path = build / path
    if not path.is_relative_to(build):
        raise ValueError("unexpected evidence source path")
    relative = path.relative_to(build)
    if ".." in relative.parts:
        raise ValueError("unexpected evidence source path")
    return relative.as_posix()


def report_location(path: Path) -> str:
    """Identify a summary from the checkout or the external NOS_BUILD_DIR."""
    if path.is_relative_to(ROOT):
        return path.relative_to(ROOT).as_posix()
    return f"<build>/{build_reference(path, BUILD)}"


def inside_run(path: str | Path, build_root: Path) -> Path:
    """Resolve a run reference or a legacy absolute path, never relative to cwd."""
    path = build_root / path
    if not path.is_relative_to(build_root / "run"):
        raise ValueError("unexpected evidence source path")
    relative = path.relative_to(build_root / "run")
    if not relative.parts or ".." in relative.parts or path.resolve(strict=True) != path:
        raise ValueError("unexpected evidence source path")
    return path


def stage_directory(path: Path, build: Path) -> Path:
    """Accept report references and legacy CLI paths without choosing between two stages."""
    def directory(candidate: Path) -> Path:
        if not stat.S_ISDIR(candidate.stat().st_mode):
            raise NotADirectoryError("expected a stage directory")
        return candidate

    if path.parts[:1] != ("run",):
        return directory(inside_run(path.resolve(strict=True), build))
    if ".." in path.parts or len(path.parts) == 1:
        raise ValueError("unexpected evidence source path")
    try:
        legacy = directory(path.resolve(strict=True))
    except (FileNotFoundError, NotADirectoryError):
        return directory(inside_run(path, build))
    if not legacy.is_relative_to(build / "run") or legacy == build / path:
        return directory(inside_run(path, build))
    try:
        directory(inside_run(path, build))
    except (FileNotFoundError, NotADirectoryError):
        return inside_run(legacy, build)
    raise ValueError("ambiguous stage directory: pass the absolute path of the intended stage")


def report_error(error: Exception, *, root: Path = ROOT, build: Path = BUILD) -> str:
    """Keep diagnostic messages without embedding local checkout or account paths."""
    scrubber = Scrubber(root=str(root), build=str(build), home=str(Path.home()))
    return scrubber.text(f"{type(error).__name__}: {error}")


def qemu_report_command(args: list[str]) -> list[str]:
    """Record the tool name and its adjacent share directory without changing argv."""
    command = [Path(args[0]).name, *args[1:]]
    for index in range(1, len(args)):
        if args[index - 1] == "-L":
            command[index] = Path(args[index]).name
        elif args[index].startswith("-L") and len(args[index]) > 2:
            command[index] = "-L" + Path(args[index][2:]).name
    return command


def host_check_report(result: subprocess.CompletedProcess[str]) -> dict:
    """Keep the full host output and per-binary test totals with portable paths."""
    scrubber = Scrubber.for_host()
    stdout, stderr = scrubber.text(result.stdout), scrubber.text(result.stderr)
    totals = [line for line in (stdout + stderr).splitlines()
              if line.startswith(("test result:", "Ran ", "OK", "FAILED"))]
    return {"command": [Path(result.args[0]).name, *result.args[1:]], "exit": result.returncode,
            "totals": totals, "stdout": stdout, "stderr": stderr}


def capture_source(path: Path, root: Path) -> Path:
    """Require one ordinary, unaliased file beneath the single-writer run root before copying."""
    relative = path.absolute().relative_to(root.absolute())
    if root.is_symlink() or ".." in relative.parts or path.resolve(strict=True) != root.resolve(strict=True) / relative:
        raise ValueError("unexpected evidence source path")
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
        raise ValueError("expected an unaliased evidence file")
    return path


def _regular_files(directory: Path) -> dict[str, Path]:
    found = {}
    for path in sorted(directory.rglob("*")):
        info = path.lstat()
        if stat.S_ISREG(info.st_mode) and info.st_nlink == 1:
            found[path.relative_to(directory).as_posix()] = path
        elif not stat.S_ISDIR(info.st_mode):
            raise ValueError("link or special file in staged evidence")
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
    check = sub.add_parser("check", help="exit 1 for a match, 2 for an unreadable or unsafe input")
    check.add_argument("paths", type=Path, nargs="+")
    sub.add_parser("filter", help="scrub standard input to standard output")
    args = parser.parse_args(argv)
    scrubber = Scrubber.for_host()
    if args.command == "filter":
        sys.stdout.buffer.write(_publishable(sys.stdin.buffer.read(), scrubber))
        return 0
    if args.command == "scrub":
        print(report(scrub_tree(args.directory, scrubber)))
        return 0
    status = 0
    for target in args.paths:
        if target.is_symlink() or not (target.is_file() or target.is_dir()):
            raise ValueError("expected a regular file or directory")
        files = _regular_files(target) if target.is_dir() else {target.name: target}
        for path in files.values():
            data = path.read_bytes()
            try:
                matched = _publishable(data, scrubber) != data
            except OpaqueIdentity:
                matched = True
            if matched:
                print("host path or identity found")
                status = 1
    return status


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError):
        print("Evidence processing failed. Input is unreadable or unsafe.", file=sys.stderr)
        raise SystemExit(2) from None
