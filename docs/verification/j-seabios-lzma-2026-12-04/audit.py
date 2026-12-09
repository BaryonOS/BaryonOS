#!/usr/bin/env python3
"""Bounded LZMA source and linked-symbol audit for the selected SeaBIOS ROM."""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path


PUBLISHED_SHA256 = "1a9ea4f17bcfb27bda5728e2c21d9fa074cf7947b9b4910bb28213a735c96735"
SYMBOLS = ("LzmaDecode", "LzmaDecodeProperties")


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def named_symbols(path):
    output = subprocess.run(
        ["nm", "--defined-only", str(path)], check=True, capture_output=True, text=True
    ).stdout
    return sorted(symbol for symbol in SYMBOLS if re.search(rf"\b{symbol}$", output, re.M))


def audit(source, published, rebuilt):
    config = (source / "build/bios-256k/.config").read_text()
    defines = (source / "build/bios-256k/autoconf.h").read_text()
    rules = (source / "debian/rules").read_text()
    makefile = (source / "Makefile").read_text()
    assert "bios-256k-config = QEMU=y ROM_SIZE=256" in rules
    assert "# CONFIG_COREBOOT is not set" in config
    assert "#define CONFIG_COREBOOT 0" in defines
    assert "#define CONFIG_COREBOOT_FLASH 0" in defines
    assert "fw/lzmadecode.c" in makefile
    callers = []
    for path in (source / "src").rglob("*.c"):
        if path.name == "lzmadecode.c":
            continue
        for line_number, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
            if re.search(r"\bLzmaDecode(?:Properties)?\s*\(", line):
                callers.append({"path": path.relative_to(source).as_posix(), "line": line_number})
    object_symbols = named_symbols(source / "build/bios-256k/src/fw/lzmadecode.o")
    linked_symbols = named_symbols(source / "build/bios-256k/rom.o")
    published_hash = sha256(published)
    rebuilt_hash = sha256(rebuilt)
    assert published_hash == PUBLISHED_SHA256
    assert object_symbols == sorted(SYMBOLS)
    assert linked_symbols == []
    assert all(item["path"] == "src/fw/coreboot.c" for item in callers)
    assert len(callers) == 2
    assert rebuilt_hash != published_hash
    return {
        "component": "SeaBIOS 1.16.3-2 LZMA decoder in bios-256k.bin",
        "build_profile": "QEMU=y ROM_SIZE=256",
        "coreboot": False,
        "coreboot_flash": False,
        "source_call_sites": callers,
        "compiled_object_symbols": object_symbols,
        "linked_rom_object_symbols": linked_symbols,
        "published_rom_sha256": published_hash,
        "rebuilt_rom_sha256": rebuilt_hash,
        "rebuilt_rom_matches_published": False,
        "published_rom_lzma_inclusion": "not yet determinable",
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path)
    parser.add_argument("published_rom", type=Path)
    parser.add_argument("rebuilt_rom", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--write", action="store_true")
    mode.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = audit(args.source, args.published_rom, args.rebuilt_rom)
    output = Path(__file__).with_name("result.json")
    encoded = json.dumps(result, indent=2, sort_keys=True) + "\n"
    if args.write:
        output.write_text(encoded)
    else:
        assert output.read_text() == encoded
    print(json.dumps({"published": result["published_rom_sha256"],
                      "rebuilt": result["rebuilt_rom_sha256"],
                      "linked_symbols": result["linked_rom_object_symbols"]}))


if __name__ == "__main__":
    main()
