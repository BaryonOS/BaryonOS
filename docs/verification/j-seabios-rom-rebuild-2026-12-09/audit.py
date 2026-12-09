#!/usr/bin/env python3
"""Exact SeaBIOS ROM rebuild check and LZMA inclusion audit for the selected image.

Inputs are a disposable source tree built by rebuild.sh, its V=1 build log, and
the two SeaBIOS members of the selected distributed ZIP. Every "absent" test is
paired with a positive control that must fire on code known to be present.
"""

import argparse
import hashlib
import json
import re
import subprocess
from pathlib import Path


PUBLISHED_ROM_SHA256 = "1a9ea4f17bcfb27bda5728e2c21d9fa074cf7947b9b4910bb28213a735c96735"
PUBLISHED_VGA_SHA256 = "4eecd8e752efc02c6c0fe87eb92bf66934cb9ea67b0e1bc41e86f8430c8bf8a0"
LZMA_FUNCTIONS = ("LzmaDecode", "LzmaDecodeProperties")
LZMA_CALLERS = ("ulzma", "cbfs_run_payload")
LZMA_STRINGS = (b"LzmaDecodeProperties error", b"LzmaDecode need")
EMITTED_CONTROLS = ("handle_post", "maininit")
INLINED_CONTROLS = ("memset", "timer_setup")
PRESENT_STRING_CONTROL = b"SeaBIOS (version %s)"


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tool(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def defined_symbols(path):
    return {line.split()[-1] for line in tool("nm", "--defined-only", str(path)).splitlines()
            if line.strip()}


def lzma_sections(path):
    names = re.findall(r"^\s*\d+\s+(\S+)", tool("objdump", "-h", str(path)), re.M)
    return sorted({name for name in names if "lzma" in name.lower()})


def subprogram_dies(path):
    """Top-level DW_TAG_subprogram DIEs with code/inline flags and abstract-origin counts."""
    dies, current, refs = {}, None, {}
    for line in tool("readelf", "--debug-dump=info", str(path)).splitlines():
        head = re.match(r"\s*<(\d+)><([0-9a-f]+)>: Abbrev Number: \d+ \((\w+)\)", line)
        if head:
            current = None
            if head[1] == "1" and head[3] == "DW_TAG_subprogram":
                current = {"offset": head[2], "code": False, "inline": False}
            continue
        origin = re.search(r"DW_AT_abstract_origin.*<0x([0-9a-f]+)>", line)
        if origin:
            refs[origin[1]] = refs.get(origin[1], 0) + 1
        if current is None:
            continue
        if "DW_AT_name" in line:
            dies.setdefault(line.rsplit(":", 1)[-1].strip(), current)
        elif "DW_AT_low_pc" in line or "DW_AT_ranges" in line:
            current["code"] = True
        elif "DW_AT_inline" in line:
            current["inline"] = True
    for die in {id(d): d for d in dies.values()}.values():
        die["abstract_origin_refs"] = refs.get(die.pop("offset"), 0)
    return dies


def audit(source, log, published_rom, published_vga):
    out = source / "build/bios-256k"
    defines = (out / "autoconf.h").read_text()
    for setting in ("COREBOOT", "COREBOOT_FLASH", "LZMA"):
        assert f"#define CONFIG_{setting} 0\n" in defines, setting
    assert "bios-256k-config = QEMU=y ROM_SIZE=256" in (source / "debian/rules").read_text()

    build_log = log.read_text()
    for line in ("gcc-13 (Ubuntu 13.2.0-7ubuntu1) 13.2.0", "GNU ld (GNU Binutils for Ubuntu) 2.41",
                 "Python 3.11.4"):
        assert line in build_log, line
    ld_lines = [line for line in build_log.splitlines() if re.match(r"\s*ld\s", line)]
    assert ld_lines and all("lzmadecode" not in line for line in ld_lines)
    whole_program = [line for line in build_log.splitlines()
                     if line.startswith("printf") and "ccode32flat.o.tmp.c" in line]
    assert len(whole_program) == 1 and "src/fw/lzmadecode.c" in whole_program[0]

    rom_hash, vga_hash = sha256(published_rom), sha256(published_vga)
    assert rom_hash == PUBLISHED_ROM_SHA256 and vga_hash == PUBLISHED_VGA_SHA256
    rebuilt_rom = sha256(source / "build/bios-256k.bin")
    rebuilt_vga = sha256(source / "build/vgabios-stdvga.bin")
    assert rebuilt_rom == rom_hash and rebuilt_vga == vga_hash

    control_object = out / "src/fw/lzmadecode.o"
    control_symbols = sorted(set(LZMA_FUNCTIONS) & defined_symbols(control_object))
    control_sections = lzma_sections(control_object)
    assert control_symbols == sorted(LZMA_FUNCTIONS) and control_sections

    linked = {}
    for name in ("ccode32flat.o", "code32flat.o", "rom.o"):
        symbols = defined_symbols(out / name)
        linked[name] = {
            "lzma_symbols": sorted(symbols & set(LZMA_FUNCTIONS + LZMA_CALLERS)),
            "lzma_sections": lzma_sections(out / name),
            "control_symbols_present": sorted(symbols & set(EMITTED_CONTROLS)),
        }
        assert not linked[name]["lzma_symbols"] and not linked[name]["lzma_sections"]
        assert linked[name]["control_symbols_present"] == sorted(EMITTED_CONTROLS)

    dies = subprogram_dies(out / "ccode32flat.o")
    for name in LZMA_FUNCTIONS + ("cbfs_run_payload",):
        assert dies[name] == {"code": False, "inline": False, "abstract_origin_refs": 0}, name
    assert "ulzma" not in dies
    for name in EMITTED_CONTROLS:
        assert dies[name]["code"], name
    for name in INLINED_CONTROLS:
        assert dies[name]["inline"] and dies[name]["abstract_origin_refs"] > 0, name

    rom_bytes, vga_bytes = published_rom.read_bytes(), published_vga.read_bytes()
    assert PRESENT_STRING_CONTROL in rom_bytes
    assert not any(text in data for text in LZMA_STRINGS for data in (rom_bytes, vga_bytes))
    assert all(b"Lzma" not in data for data in (rom_bytes, vga_bytes))

    return {
        "component": "SeaBIOS 1.16.3-2 bios-256k.bin and vgabios-stdvga.bin (image VGA.rom)",
        "toolchain": {"gcc": "13.2.0-7ubuntu1", "binutils": "2.41-7ubuntu1",
                      "python": "3.11.4", "source_date_epoch": 1701364826},
        "build_config": {"profile": "QEMU=y ROM_SIZE=256", "CONFIG_COREBOOT": 0,
                         "CONFIG_COREBOOT_FLASH": 0, "CONFIG_LZMA": 0},
        "published_rom_sha256": rom_hash,
        "rebuilt_rom_sha256": rebuilt_rom,
        "published_vga_sha256": vga_hash,
        "rebuilt_vga_sha256": rebuilt_vga,
        "rebuilt_matches_published": True,
        "lzmadecode_c_in_whole_program_source": True,
        "lzmadecode_o_on_any_ld_line": False,
        "control_lzmadecode_o": {"symbols": control_symbols, "sections": control_sections},
        "linked_objects": linked,
        "dwarf_ccode32flat": {name: dies[name] for name in
                              LZMA_FUNCTIONS + ("cbfs_run_payload",) + EMITTED_CONTROLS
                              + INLINED_CONTROLS},
        "dwarf_ulzma_die_present": False,
        "lzma_strings_in_published_bytes": False,
        "published_rom_lzma_inclusion": "absent (build-only source)",
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source", type=Path, help="rebuilt seabios-1.16.3 tree")
    parser.add_argument("build_log", type=Path, help="rebuild.sh V=1 log")
    parser.add_argument("published_rom", type=Path, help="bios-256k.bin from the selected ZIP")
    parser.add_argument("published_vga", type=Path, help="VGA.rom from the selected ZIP")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--write", action="store_true")
    mode.add_argument("--check", action="store_true")
    args = parser.parse_args()
    result = audit(args.source, args.build_log, args.published_rom, args.published_vga)
    output = Path(__file__).with_name("result.json")
    encoded = json.dumps(result, indent=2, sort_keys=True) + "\n"
    if args.write:
        output.write_text(encoded)
    else:
        assert output.read_text() == encoded
    print(json.dumps({"rom": result["rebuilt_rom_sha256"], "vga": result["rebuilt_vga_sha256"],
                      "lzma": result["published_rom_lzma_inclusion"]}))


if __name__ == "__main__":
    main()
