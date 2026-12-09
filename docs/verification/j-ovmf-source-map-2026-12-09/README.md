# OVMF module-to-source map

**Recorded:** 2026-12-09 UTC. **Inputs:** `OVMF_CODE_4M.fd`
(`ad23261d…cb083`) extracted from `ovmf_2024.02-2ubuntu0.10_all.deb`
(`78a6a3a4…a1473`) in the public
[`ci-qemu-apt-20261111-r2`](https://github.com/BaryonOS/BaryonOS/releases/tag/ci-qemu-apt-20261111-r2)
noble tar, and `edk2_2024.02.orig.tar.xz` (`3986e426…b5b21`) from the Ubuntu
archive, plus the Ubuntu patch tar `edk2_2024.02-2ubuntu0.10.debian.tar.xz`
(`590bbf02…0fd`). All four hashes equal the [F2](../../legal/j10-f2-ovmf-source.md)
record, and the firmware hash equals the J-00 image entry (`j-observed`).

## Method

[`map_sources.py`](map_sources.py) walks the firmware volumes with the PI
specification layout: FV headers, FFS files, user-interface and
firmware-volume-image sections, and the LZMA GUID-defined section used by
`FVMAIN_COMPACT`. Each FFS file GUID is matched to the `FILE_GUID` of every
`.inf` in the source tar. `OvmfPkg/OvmfPkgX64.fdf` is then read with its
`!include` files expanded: its `FILE_GUID` overrides resolve GUIDs that no
`.inf` declares, its listing selects between `.inf` files that share a GUID,
and its `!if` conditions are recorded but not evaluated. The script supports
only the section types present in this image and stops on any other. Each
patch in `debian/patches/series` is read for the paths it changes; a path
inside a mapped module's directory marks that module as patched. Patches are
matched by path, not applied.

## Result

- The two flash volumes cover all 3,653,632 bytes. The 212,992-byte tail that
  the 7-Zip listing left unparsed is the second volume (the SEC volume with the
  reset vector and `SecMain`), so that coverage gap is closed for this image.
- 130 FFS files: 128 modules and 2 apriori lists (`gPeiAprioriFileNameGuid`
  and `gAprioriGuid` from `MdePkg.dec`). There are no unresolved GUIDs.
- 125 modules map to exactly one `.inf` by `FILE_GUID`. The reset vector
  GUID is shared by six `.inf` files; the FDF selects
  `OvmfPkg/ResetVector/ResetVector.inf`. Two modules carry the FDF
  `FILE_GUID` overrides `UP_CPU_PEI_GUID` and `UP_CPU_DXE_GUID`, so
  `CpuMpPei` and `CpuDxe` are each present twice.
- The 128 modules come from 126 distinct `.inf` files in eight packages:
  MdeModulePkg 57, OvmfPkg 30, NetworkPkg 22, SecurityPkg 8, UefiCpuPkg 6,
  ShellPkg 3, PcAtChipsetPkg 1 and FatPkg 1.
- Every module in the binary is listed in the expanded FDF, and every
  unconditional FDF `INF` line is present in the binary. The 21 FDF modules
  absent from the binary are all conditional: 16 behind `SMM_REQUIRE`, three
  SCSI drivers, `SecureBootConfigDxe`, and one TPM 1.2 module in an `!else`
  branch. This matches a build without SMM and Secure Boot, but the evaluated
  Ubuntu build flags were not checked.
- `TlsDxe` is the only module whose PE32 image carries the OpenSSL provider
  parameter pair `openssl-version` / `3.0.9`, together with many
  `OpenSSL … method` strings. This confirms F2's source-chain finding at the
  binary level: OpenSSL 3.0.9 is statically linked into `TlsDxe`. The absence
  of these strings from other modules does not prove that they link no
  OpenSSL code (for example `BaseCryptLib` hash routines).
- Of the 36 active Debian patches, three change mapped module sources:
  `Disable-the-Shell-when-SecureBoot-is-enabled.patch` (Shell) and
  `CVE-2024-38805.patch` and `CVE-2025-2295.patch` (IScsiDxe). Fifteen
  backport OpenSSL fixes into `CryptoPkg/Library/OpensslLib`, so the TlsDxe
  OpenSSL is 3.0.9 with Ubuntu backports and still reports `3.0.9`. Three
  change libraries that modules link (`PlatformInitLib`, `BasePeCoffLib`,
  `DxeImageVerificationLib`); which modules link them is not resolved.
  `mbedtls-disable.diff` removes the MbedTls include paths from
  `CryptoPkg.dec`, and `brotlicompress-disable.diff` changes host BaseTools
  only. The remaining patches touch build configuration or modules that are
  not in this binary (ARM, RISC-V, SMM, Secure Boot enrolment and
  `FirmwarePerformancePei`).

Commands and raw results:

```text
python3 -I map_sources.py OVMF_CODE_4M.fd ORIG_TAR DEBIAN_TAR > j20-ovmf-source-map.json   exit 0
python3 -I map_sources.py OVMF_CODE_4M.fd ORIG_TAR DEBIAN_TAR | cmp - j20-ovmf-source-map.json  exit 0
python3 -I map_sources.py OVMF_VARS_4M.fd ORIG_TAR DEBIAN_TAR   exit 1 (negative control)
```

## Not run and open

The Debian patch series was matched by path but not applied or rebuilt. FDF and DSC
build options were not evaluated. Library instances statically linked into
each module, including `OpensslLib` in the TLS, HTTP, iSCSI and
`HttpDynamicCommand` modules, are not resolved from the binary beyond the
`TlsDxe` version string. Licence and
notice reconciliation per module remains open, as do an independent firmware
rebuild, native QEMU acceptance and a human legal audit.
