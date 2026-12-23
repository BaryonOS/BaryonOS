#!/usr/bin/env python3
"""Compare every file of a site directory with what the live address serves. Exit 0 only when all are equal."""
from __future__ import annotations

import argparse
import http.client
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

PAUSE = 15
# Read by the host itself and not served as pages. Dot files are skipped below: the publishing action packs none.
NOT_SERVED = {"CNAME"}


def fetch(url: str) -> bytes | None:
    try:
        with urllib.request.urlopen(url, timeout=30) as response:
            return response.read()
    except (urllib.error.URLError, http.client.HTTPException, TimeoutError, ConnectionError):
        return None


def differing(site: Path, address: str, names: list[str]) -> list[str]:
    # The query keeps a cached copy of the previous publication out of the comparison.
    query = f"?check={time.time_ns()}"
    return [name for name in names
            if fetch(f"{address}/{urllib.parse.quote(name)}{query}") != (site / name).read_bytes()]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path)
    parser.add_argument("address")
    parser.add_argument("--wait", type=int, default=0, help="seconds to wait for the new version to appear")
    args = parser.parse_args(argv)
    names = sorted(path.relative_to(args.site).as_posix() for path in args.site.rglob("*") if path.is_file())
    names = [name for name in names
             if name not in NOT_SERVED and not any(part.startswith(".") for part in name.split("/"))]
    if not names:
        print("no files to compare", file=sys.stderr)
        return 2
    deadline = time.monotonic() + args.wait
    left = differing(args.site, args.address.rstrip("/"), names)
    while left and time.monotonic() < deadline:
        time.sleep(min(PAUSE, max(0, deadline - time.monotonic())))
        left = differing(args.site, args.address.rstrip("/"), left)
    for name in left:
        print(f"differs or is missing: {name}")
    print(f"{len(names) - len(left)} of {len(names)} files are live as packed")
    return 1 if left else 0


if __name__ == "__main__":
    sys.exit(main())
