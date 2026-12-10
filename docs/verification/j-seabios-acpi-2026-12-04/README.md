# SeaBIOS ACPI DSDT inclusion recheck

This check is bound to the selected test image's source commit
`7c42143e63d06b5487a0a48542f97f59f6082bb0`, Actions artifact
`15768601508` and outer SHA-256
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
It uses the exact SeaBIOS 1.16.3-2 Debian binary package and the pinned
upstream and Debian source archives, with hashes in the [record](../../legal/j20-seabios-acpi-dsdt.json).

The selected `bios-256k.bin` equals the pinned Debian package member, SHA-256
`1a9ea4f17bcfb27bda5728e2c21d9fa074cf7947b9b4910bb28213a735c96735`.
That Debian package also contains `acpi-dsdt.aml` (4,585 bytes, SHA-256
`c47c3b72cc85165f35756f261a10c5b93286d29d63536c8cade37734728542fe`).
Those **exact AML bytes occur once** in the published ROM, at zero-based
offset **203336**. The pinned upstream `src/fw/acpi-dsdt.dsl` header names
GNU Library GPL version 2. The source `src/fw/acpi.c` includes the generated
hex and copies `AmlCode` into the DSDT; the upstream Makefile defines the
DSL-to-hex `iasl` route, and Debian rules regenerate the hex before building
the 256 KiB QEMU ROM. The pre-generated hex in the upstream tarball differs
from the Debian-built AML; it is not the selected binary's byte source.

The [original GNU Library GPL v2.0 text](../../legal/j20-seabios-LGPL-2.0.txt)
was downloaded from the [GNU licence archive](https://ftp.gnu.org/pub/gnu/Licenses/lgpl-2.0.txt)
on 2026-12-04 UTC. SHA-256 `cc535c21133c895b56b374c8a1dc1eb948d99003ed2b47372069456b62f42b24`;
it also matches the local Debian common-licence copy byte for byte. The
selected ZIP contains no exact copy of those original text bytes. The
[separate legal assessment](../../legal/j20-seabios-acpi-dsdt.md) keeps the
scope and remaining licensing questions explicit.
`curl --connect-timeout 5 --max-time 15 -fLSs https://ftp.gnu.org/pub/gnu/Licenses/lgpl-2.0.txt -o OUTPUT` exited **0**.
An earlier retrieval attempt from a different GNU URL was cancelled after
it stalled (exit **130**); no bytes from that attempt were used.

## Recheck

Download the Debian binary and source files from the pinned URLs in the
package map and original-text record. Independently download the GNU licence
text and compare its hash with the preserved copy. Then run:

```text
python3 -B docs/verification/j-seabios-acpi-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP SEABIOS_DEB ORIG_TAR DEBIAN_TAR --check
```

The `--write` and `--check` runs on 2026-12-04 UTC each exited **0** and
reported the ROM and AML hashes above with `offset=203336`.
Wrong-source, wrong-artifact and wrong-Debian-package inputs each exited
**1** at their expected source-commit or digest checks. An intermediate
`--check` exited **1** because the audit's evidence-limit wording had changed
after record generation; regenerating the record and repeating `--check`
resolved that record mismatch without changing source or artifact inputs.

**NOT RUN:** `iasl` rebuild of the DSL into the Debian package AML, DSC
OpenPGP signature verification, full firmware component mapping, native
QEMU acceptance and independent final-dossier verification. Exact AML
inclusion and the inspected source build route support a narrow provenance
finding; they do not prove all source or licence duties were met.
`command -v iasl` exited **1** on the audit host.
