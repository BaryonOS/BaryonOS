"""Inspect license-like documentation in each .deb of selected release tars.

This detects common GNU full-text markers; it does not prove that every
possible license text format or legal obligation is absent.
"""

from __future__ import annotations

import io
import os
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path


def inspect(archive_path: Path) -> bool:
    checked = 0
    failures: list[str] = []
    matches: list[tuple[str, str, int]] = []
    named_licences: list[tuple[str, str]] = []
    with tarfile.open(archive_path, "r:") as outer:
        for member in outer:
            if not (member.isfile() and member.name.endswith(".deb")):
                continue
            checked += 1
            source = outer.extractfile(member)
            if source is None:
                failures.append(member.name)
                continue
            with tempfile.NamedTemporaryFile(suffix=".deb", delete=False) as out:
                temporary = out.name
                while chunk := source.read(1024 * 1024):
                    out.write(chunk)
            try:
                result = subprocess.run(
                    ["dpkg-deb", "--fsys-tarfile", temporary],
                    capture_output=True,
                    check=False,
                )
            finally:
                os.unlink(temporary)
            if result.returncode:
                failures.append(member.name)
                continue
            try:
                with tarfile.open(fileobj=io.BytesIO(result.stdout), mode="r:") as inner:
                    for entry in inner:
                        if any(
                            term in entry.name.lower()
                            for term in ("common-licenses", "gpl-3", "lgpl-3", "copying")
                        ):
                            named_licences.append((member.name, entry.name))
                        if not entry.isfile() or entry.size > 1_000_000:
                            continue
                        if "doc/" not in entry.name and "common-licenses/" not in entry.name:
                            continue
                        stream = inner.extractfile(entry)
                        if stream is None:
                            continue
                        data = stream.read()
                        has_heading = (
                            b"GNU GENERAL PUBLIC LICENSE" in data
                            or b"GNU LESSER GENERAL PUBLIC LICENSE" in data
                        )
                        if has_heading and b"END OF TERMS AND CONDITIONS" in data:
                            matches.append((member.name, entry.name, entry.size))
            except tarfile.TarError:
                failures.append(member.name)
    print(
        f"{archive_path.name}: checked_debs={checked} "
        f"parse_failures={len(failures)} named_license_entries={len(named_licences)} "
        f"full_gnu_text_candidates={len(matches)}"
    )
    for package, path in named_licences:
        print(f"named_license {package} {path}")
    for package, path, size in matches:
        print(f"candidate {package} {path} {size}")
    for package in failures:
        print(f"parse_failure {package}", file=sys.stderr)
    return not failures


def main(argv: list[str]) -> int:
    if not argv:
        print("usage: scan_deb_license_texts.py TAR [TAR ...]", file=sys.stderr)
        return 2
    results = [inspect(Path(arg)) for arg in argv]
    return 0 if all(results) else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
