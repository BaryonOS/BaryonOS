#!/usr/bin/env python3
"""Refuse new uses of the former product name (ADR-PRODUCT-NAME-20261209, amendment, point 5).

  python3 check_product_name.py --base <commit> [--head HEAD]

Existing identifiers may be used until the mechanical rename. A change may not add a name that the
base does not have yet, nor write the product name with a space more often than the base does.
After the rename the base has none left, so every use is refused. Records and foreign sources are kept.
"""
import argparse
import re
import subprocess
import sys
from collections import Counter

KEEP = re.compile(
    r"^docs/(verification|history|audits?|research|decisions|progress/assessments|roadmap-pipeline|legal|third-party)/"
    r"|^docs/(DECISIONS|WORK-QUEUE)\.md$|^MPL-2\.0-FILES\.txt$|^\.agents/skills/os-dev/references/"
    r"|/verification[^/]*/|/(vendor|third-party|fixtures)/|\.patch$|^LICENSE"
    r"|^tools/check_product_name\.py$|^tools/tests/test_(check_product_name|orbital_integrity)\.py$|^tests/test_publication_audit\.py$")
NAME = re.compile(r"(?i:[a-z0-9_-]*nieuw[-_ ]?os[a-z0-9_-]*)|\bNOS_[A-Z0-9_]+")
FORMER_REPOSITORY = "simonvanieperen/nieuw-os"


def names(rev: str, cwd=None) -> dict[str, Counter]:
    """For every name in the tree of rev: how often each file uses it."""
    run = subprocess.run(["git", "grep", "-zIiE", "-e", r"nieuw[-_ ]?os|NOS_", rev, "--"],
                         cwd=cwd, capture_output=True)
    if run.returncode > 1:
        raise SystemExit(run.stderr.decode(errors="replace"))
    found: dict[str, Counter] = {}
    for line in run.stdout.decode(errors="replace").split("\n"):
        path, _, text = line.partition("\0")
        path = path.removeprefix(rev + ":")
        if text and not KEEP.search(path):
            for name in NAME.findall(text.replace(FORMER_REPOSITORY, "")):
                found.setdefault(name, Counter())[path] += 1
    return found


def findings(base: dict[str, Counter], head: dict[str, Counter]) -> list[str]:
    result = []
    # Rust writes the package nieuw-os-x as nieuw_os_x.
    known = {name.replace("-", "_") for name in base}
    # tools/build.py composes NOS_<APP>_ELF for every program until the rename changes it there.
    composed = any(name.startswith("NOS_") and name.endswith("_ELF") for name in base)
    for name, files in sorted(head.items()):
        if composed and name.startswith("NOS_") and name.endswith("_ELF"):
            continue
        if name.replace("-", "_") not in known:
            result.append(f"{min(files)}: new name with the former product name: {name}")
        elif " " in name and files.total() > base.get(name, Counter()).total():
            result.append(f"{min(files - base.get(name, Counter()))}: the product is called Baryon OS, not {name}")
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", required=True)
    parser.add_argument("--head", default="HEAD")
    args = parser.parse_args()
    found = findings(names(args.base), names(args.head))
    for line in found:
        print(f"::error::{line}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
