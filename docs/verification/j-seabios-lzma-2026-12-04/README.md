# Bounded SeaBIOS LZMA audit, 2026-12-04

This check uses the pinned Ubuntu SeaBIOS 1.16.3-2 source and binary package
already identified in the [ACPI source audit](../j-seabios-acpi-2026-12-04/README.md).
The exact package `bios-256k.bin` equals the selected image member. A fresh
source extraction was built with the historical `iasl` 20230628 used by the
[ACPI rebuild](../j-seabios-acpi-rebuild-2026-12-04/README.md); the host C
compiler and linker were newer than those identified in the published ROM.
No package was installed on the host for this audit.

## Commands and results

The following arguments denote the extracted pinned source, the exact
package ROM, and the disposable rebuilt ROM. They are local input roles,
not recipient-facing paths.

| Command | Exit | Observation |
| --- | ---: | --- |
| `dpkg-source -x DSC SOURCE` | 0 | Extracted pinned source; signature verification reported unavailable. |
| `env PATH=HISTORICAL_IASL:PATH make -f debian/rules build/bios-256k.bin` | 0 | Produced a QEMU ROM with the source package's declared profile. |
| `python3 -B docs/verification/j-seabios-lzma-2026-12-04/audit.py SOURCE PUBLISHED_ROM REBUILT_ROM --write` | 0 | Wrote [result.json](result.json). |
| `python3 -B docs/verification/j-seabios-lzma-2026-12-04/audit.py SOURCE PUBLISHED_ROM REBUILT_ROM --check` | 0 | Recomputed and matched the stored result. |
| `cmp PUBLISHED_ROM REBUILT_ROM` | 1 | Different ROMs; first differing byte was 73185. |
| `python3 -B docs/verification/j-seabios-lzma-2026-12-04/audit.py SOURCE REBUILT_ROM REBUILT_ROM --check` | 1, expected | A substituted published input fails the pinned hash assertion. |
| `python3 -B -m py_compile docs/verification/j-seabios-lzma-2026-12-04/audit.py` | 0 | Script syntax checked. |
| `python3 -B -m json.tool docs/verification/j-seabios-lzma-2026-12-04/result.json` | 0 | Stored JSON parsed. |
| `python3 -B tools/progress.py --check` | 0 | Existing score and generated views remained consistent at 46/100; this does not accept evidence. |

The audit asserts the exact published ROM hash, the Debian QEMU/256 KiB
profile, both disabled Coreboot settings, the two non-decoder source call
sites, compiled decoder symbols, absence of those named symbols from the
linked rebuilt `rom.o`, and full-ROM nonidentity. This is a source and
linkage screen, not proof of published-ROM exclusion.

## Limit

The published ROM SHA-256 is
`1a9ea4f17bcfb27bda5728e2c21d9fa074cf7947b9b4910bb28213a735c96735`.
The rebuilt ROM SHA-256 is
`f8fc879aba6ddb0612cdbcf20284fc5646b1d86d3967581a1b9e218c425caac0`.
The published ROM contains a GCC 13.2.0 and GNU binutils 2.41 build string;
the disposable rebuild used the current host GCC 15.2.0 and GNU binutils
2.46. No exact full-ROM reproduction, code-section equivalence, or binary
proof of LZMA absence from the distributed bytes is claimed. The `.dsc`
signer was not verified. The component remains unresolved for J-50.
