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
records the commands and hashes. The rebuilt ROM differs from the exact
published ROM, so this is not a binary inclusion result for the selected
image.

**Primary licence source.** The pinned upstream decoder header states the
dual LGPL/CPL selection and linking exception. If the decoder is present in
the distributed image, the applicable version, original text and obligations
must be established from the exact source and chosen licence before release.
No licence choice or exemption follows solely from a disabled config in a
nonidentical rebuild.

**Judgement: not yet determinable.** The decoder's status in the published
ROM remains unresolved. The smallest evidence step is an exact full-ROM
rebuild using a pinned matching C toolchain, or a separately validated
source-to-published-byte disassembly that establishes the decoder's presence
or absence. If present, record the selected LGPL or CPL path and provide its
original text and applicable source conditions. The [J-00 whole-image
judgement](j00-bundle-redistribution.md) remains **not permitted in this
scenario** on independently established SeaBIOS grounds. D2 remains with
the project owner.
