# Exact SeaBIOS ROM rebuild and LZMA inclusion audit, 2026-12-09

This audit rebuilds the two SeaBIOS members of the selected Windows QEMU test
image (source `7c42143e63d06b5487a0a48542f97f59f6082bb0`, artifact
`15768601508`) from the pinned Ubuntu SeaBIOS 1.16.3-2 source with the
toolchain recorded by the official Launchpad build, and then determines from
source-bound objects whether the LZMA decoder reaches the distributed bytes.

## Inputs

[`inputs.sha256`](inputs.sha256) lists the SHA-256 of every input: the
`.dsc`, upstream tarball and Debian tarball (identical to the hashes in
[`j20-seabios-acpi-rebuild.json`](../../legal/j20-seabios-acpi-rebuild.json)),
25 Ubuntu binary packages, and the Launchpad `.buildinfo` and build log.

- Launchpad build 27035009 (noble, amd64, built 2023-11-30):
  `https://launchpad.net/ubuntu/+source/seabios/1.16.3-2/+build/27035009`.
- Its `.buildinfo` (SHA-256 `613ebfb7…0d66`) records
  `gcc-13 13.2.0-7ubuntu1`, `binutils 2.41-7ubuntu1`, `acpica-tools 20230628-1`,
  `python3 3.11.4-5ubuntu1`, `make 4.3-4.1build1` and
  `SOURCE_DATE_EPOCH=1701364826`. The published ROM itself embeds the string
  `gcc: (Ubuntu 13.2.0-7ubuntu1) 13.2.0 binutils: (GNU Binutils for Ubuntu) 2.41`.
- Packages were fetched from `https://launchpad.net/ubuntu/+archive/primary/+files/`
  at the exact recorded versions. The raw build log is cited by URL and hash
  only; it is not committed.

## Commands and results

`INPUT`, `WORK`, `SOURCE`, `BUILD_LOG`, `PUBLISHED_ROM` and `PUBLISHED_VGA`
denote local roles, not recipient-facing paths. `PUBLISHED_*` are the
`bios-256k.bin` and `VGA.rom` members of the selected ZIP.

| Command | Exit | Observation |
| --- | ---: | --- |
| `PYTHON311=PYTHON_3_11_4 sh rebuild.sh INPUT WORK` | 0 | Clean extraction and build; `bios-256k.bin` SHA-256 `1a9ea4f1…6735`. |
| `make -f debian/rules build/vgabios-stdvga.bin V=1` in the same tree and environment | 0 | SHA-256 `4eecd8e7…f8a0`. |
| `cmp` of both rebuilt files against the published members | 0 | Byte-identical. A separate earlier clean run with the same recipe also gave `1a9ea4f1…6735`. |
| `python3 -B docs/verification/j-seabios-rom-rebuild-2026-12-09/audit.py SOURCE BUILD_LOG PUBLISHED_ROM PUBLISHED_VGA --write` | 0 | Wrote [result.json](result.json). |
| The same with `--check` | 0 | Recomputed and matched. |
| The same with `VGA.rom` passed as `PUBLISHED_ROM` | 1, expected | Pinned published-hash assertion fails. |
| The same with `bios-256k.bin` passed as `PUBLISHED_VGA` | 1, expected | Pinned published-hash assertion fails. |
| `python3 -B -m py_compile docs/verification/j-seabios-rom-rebuild-2026-12-09/audit.py` | 0 | Syntax checked. |

## What the audit asserts

1. **Configuration.** The QEMU profile `QEMU=y ROM_SIZE=256` yields
   `CONFIG_COREBOOT=0`, `CONFIG_COREBOOT_FLASH=0` and `CONFIG_LZMA=0`.
2. **Byte identity.** The rebuilt `bios-256k.bin` and `vgabios-stdvga.bin`
   equal the distributed members, so the inspected objects are the ones that
   produced the distributed bytes.
3. **Link inputs.** `src/fw/lzmadecode.c` is compiled into the whole-program
   unit `ccode32flat.o`; the separately compiled `lzmadecode.o` is a compile
   check only and appears on no `ld` command line.
4. **Symbols and sections.** `ccode32flat.o`, `code32flat.o` and the final
   `rom.o` define none of `LzmaDecode`, `LzmaDecodeProperties`, `ulzma` or
   `cbfs_run_payload` and contain no LZMA section. Positive control: the
   standalone `lzmadecode.o` defines both decoder symbols and the sections
   `.text.LzmaDecode` and `.text.LzmaDecodeProperties`; `handle_post` and
   `maininit` are present in all three linked objects.
5. **Inlining.** In the DWARF of `ccode32flat.o`, the `LzmaDecode`,
   `LzmaDecodeProperties` and `cbfs_run_payload` subprogram entries carry no
   code address, no inline attribute and no abstract-origin reference, and
   `ulzma` has no entry. Positive controls: `handle_post` and `maininit` carry
   code addresses; `memset` and `timer_setup` are inlined with at least one
   concrete instance.
6. **Published bytes.** Neither published file contains `Lzma`, including the
   decoder's two diagnostic strings; the ROM contains the control string
   `SeaBIOS (version %s)`.

## Correction of the 2026-12-04 rebuild

The [2026-12-04 LZMA audit](../j-seabios-lzma-2026-12-04/README.md) attributed
its nonidentical ROM to a newer host toolchain. The specific cause is that
SeaBIOS compiles with `cc`, the make default, not `gcc`; both names must
resolve to the pinned GCC 13. With that correction the ROM is reproduced
exactly. That historical directory is unchanged.

## Limits

- The `.dsc` OpenPGP signature and the binary packages were not checked against
  a signed archive index; their identity rests on the recorded hashes, the
  Launchpad `.buildinfo` and the byte-identical output.
- The rebuild used the host's GNU make 4.4.1, a non-Ubuntu CPython 3.11.4, a
  different build path and no chroot. Output identity shows these deviations
  did not affect the two files; they are recorded, not claimed harmless in
  general.
- The audit covers `bios-256k.bin` and `VGA.rom` of the selected image only.
  It classifies the LZMA decoder as **build-only source** for those bytes. It
  does not change the SeaBIOS GPL-3.0 and LGPL-2 findings, the J-00 whole-image
  verdict, owner decision D2, or the content of the SeaBIOS Corresponding
  Source, which still contains `src/fw/lzmadecode.c`.
