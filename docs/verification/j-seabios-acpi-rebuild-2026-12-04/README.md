# Exact SeaBIOS ACPI DSDT rebuild

This [record](../../legal/j20-seabios-acpi-rebuild.json) is bound to the
selected test image source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`,
Actions artifact `15768601508` and outer SHA-256
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
It extends the [prior byte-inclusion audit](../j-seabios-acpi-2026-12-04/README.md).

A fresh extraction of the pinned SeaBIOS 1.16.3-2 `.dsc`, upstream archive
and Debian patch archive was built with `iasl` **20230628**. The compiler
binary came from [Ubuntu's historical `acpica-tools` package](https://archive.ubuntu.com/ubuntu/pool/universe/a/acpica-unix/acpica-tools_20230628-1_amd64.deb),
SHA-256 `1282c3e0f5f3e53759350e98e68b96bf31d1f381aaf1e0abdbd750f7a131841c`.
It was extracted into temporary storage; no host package was installed. The
upstream tarball's pre-generated `acpi-dsdt.hex` was removed from the fresh
extraction so the Makefile had to compile the pinned DSL. `dpkg-source`
applied the Debian patch series. The resulting 4,585-byte
`build/src/fw/acpi-dsdt.aml` matched the pinned Debian binary package's AML
**byte for byte**: SHA-256
`c47c3b72cc85165f35756f261a10c5b93286d29d63536c8cade37734728542fe`.
Those same bytes occur once at offset 203336 in the selected `bios-256k.bin`.

The installed system's available `iasl` was absent (`command -v iasl` exit
**1**). A temporary Ubuntu 20251212 compiler was first tried and built a
same-size AML with 4 different header bytes: the creator revision's three
bytes and the resulting checksum. Its payload from offset 36 matched, but
the whole-file hash did not. The historical 20230628 package reproduced all
bytes. These observations explain the initial mismatch without changing the
source or relaxing the comparison.

## Independent recheck

Download the pinned SeaBIOS source trio and Debian binary package from the
URLs and SHA-256 values in the [original-text record](../../legal/j20-seabios-original-texts.json)
and [package map](../../legal/j20-package-files.json). Download the historical
`iasl` package above and verify its SHA-256. From a J checkout, run:

```text
python3 -B docs/verification/j-seabios-acpi-rebuild-2026-12-04/audit.py SOURCE_CHECKOUT ARTIFACT_ZIP DSC ORIG DEBIAN_TAR SEABIOS_DEB IASL_DEB BUILD_LOG --check
```

The script uses a new temporary source directory for each run, saves the
full extraction and build output at `BUILD_LOG`, and compares the rebuilt
AML with both the Debian package and exact selected ROM. The `--write` and
`--check` runs on 2026-12-04 UTC each exited **0** with the hash and offset
above. Wrong-source, wrong-artifact and wrong-compiler-package inputs each
exited **1** at the expected identity or digest check. The original source
archive's pre-generated hex does not match the Debian-built AML; a fresh
compile is necessary.

**NOT RUN:** cryptographic verification of the `.dsc` OpenPGP signature,
complete SeaBIOS ROM rebuild, full source-to-binary mapping for other modules,
recipient-side licence/source delivery, independent final-dossier review
or native QEMU acceptance. `dpkg-source -x` exited **0** but reported that
the signer key was unavailable, so source authenticity remains bounded by
the pinned hashes and archive provenance. This exact component rebuild does
not establish whole-image reproducibility or distribution compliance.
