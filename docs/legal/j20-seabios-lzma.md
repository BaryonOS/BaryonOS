# Internal assessment: SeaBIOS LZMA decoder in the selected image

**Scenario.** Redistribution by the project owner of the selected Windows
QEMU test image, source `7c42143e63d06b5487a0a48542f97f59f6082bb0`,
artifact `15768601508`, under the J-00 scenario. The Netherlands is a
provisional jurisdiction pending owner decision D4. This is J's internal
judgement, not an external certification.

**Facts and provenance.** `upstream`: SeaBIOS 1.16.3-2
`src/fw/lzmadecode.c` identifies LZMA SDK 4.40 and offers GNU LGPL or CPL
with an express linking exception. The source Makefile lists the decoder
in `SRC32FLAT`; the only non-decoder call sites are in
`src/fw/coreboot.c`. The Debian `bios-256k` build profile sets `QEMU=y`
and `ROM_SIZE=256`. `j-observed`: a fresh build of that profile sets
`CONFIG_COREBOOT=0` and `CONFIG_COREBOOT_FLASH=0`. Its decoder object
defines `LzmaDecode` and `LzmaDecodeProperties`, but its linked `rom.o`
contains neither named symbol. The [bounded audit](../verification/j-seabios-lzma-2026-12-04/README.md)
of 2026-12-04 could not bind that result to the published bytes because its
rebuild differed. `j-observed` on 2026-12-09: with the toolchain recorded by
Launchpad build 27035009 (GCC 13.2.0-7ubuntu1 for both `cc` and `gcc`,
binutils 2.41-7ubuntu1), the [exact rebuild audit](../verification/j-seabios-rom-rebuild-2026-12-09/README.md)
reproduces the published `bios-256k.bin` and `VGA.rom` byte for byte. In those
source-bound objects the decoder is compiled into the whole-program unit but
has no symbol, section, code address or inlined instance, its only caller
`ulzma` is discarded, the standalone decoder object is on no link line, and
neither published file contains any `Lzma` string. Positive controls confirm
that each test detects present code.

**Primary licence source.** The pinned SeaBIOS 1.16.3-2 `src/fw/lzmadecode.c`
header (LZMA SDK 4.40, dated 2006-05-01; source package hashes in
[`j20-seabios-acpi-rebuild.json`](j20-seabios-acpi-rebuild.json), read
2026-12-09) offers the GNU LGPL, without a version number, or the Common Public License
at the recipient's choice, plus a linking exception. Under either licence the
conditions examined here attach to distribution of the decoder's code, for
example LGPL-2.1 sections 4 to 6 (object or executable form of the Library)
and CPL-1.0 section 3 (distribution in object code form). Where no decoder code
is distributed, those conditions are not triggered for the distributed
file. The Dutch Auteurswet 1912, article 12 (reproduction and making
available, consolidated text on wetten.overheid.nl, read 2026-12-09), is the
provisional basis for why a licence is needed at all; its application stays
provisional until D4.

**Judgement: permitted in this scenario, as far as the LZMA decoder is
concerned.** The decoder is build-only source for the distributed SeaBIOS
bytes of the selected image: no LZMA decoder code is distributed in
`bios-256k.bin` or `VGA.rom`, so the LGPL/CPL binary-distribution conditions
of `lzmadecode.c` do not attach to those files. The file remains part of the
SeaBIOS source tree, so any Corresponding Source supplied for SeaBIOS under
D2 option A carries it with its own licence header. This judgement is limited
to the two examined files and the selected image; another SeaBIOS build
profile or version needs its own check. The [J-00 whole-image
judgement](j00-bundle-redistribution.md) remains **not permitted in this
scenario** on independently established SeaBIOS grounds, and D2 remains with
the project owner.
