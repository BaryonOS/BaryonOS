#!/usr/bin/env python3
"""Read-only bytes of linked app ELFs (measurement only; builds nothing).

For each ELF: the read-only PT_LOAD MemSiz (flags exactly "R") and the
.rodata and .text section sizes. Each app's linker.ld asserts
SIZEOF(.rodata) <= 0x80000 (512 KiB).
Usage: python3 -I measure_ro.py LABEL=PATH... > sizes.json
"""
import json
import subprocess
import sys

LIMIT = 512 * 1024


def run(*cmd):
    return subprocess.run(cmd, check=True, text=True, capture_output=True).stdout


def measure(path):
    loads = [l.split() for l in run("readelf", "-lW", path).splitlines() if l.strip().startswith("LOAD")]
    # Flags print as "R", "RW" or "R E"; only a lone R followed by the alignment is read-only.
    readonly = [int(l[5], 16) for l in loads if l[6] == "R" and l[7].startswith("0x")]
    assert len(readonly) == 1, loads
    sections = {}
    for line in run("size", "-A", "-d", path).splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[0] in (".rodata", ".text") and parts[1].isdigit():
            sections[parts[0]] = int(parts[1])
    return {"readonly_pt_load_memsz": readonly[0], "rodata": sections[".rodata"],
            "text": sections[".text"], "rodata_margin_to_512kib": LIMIT - sections[".rodata"]}


if __name__ == "__main__":
    result = {}
    for argument in sys.argv[1:]:
        label, path = argument.split("=", 1)
        result[label] = measure(path)
    json.dump(result, sys.stdout, indent=2, sort_keys=True)
    print()
