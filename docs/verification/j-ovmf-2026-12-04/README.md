# Exact OVMF firmware-volume listing

**Recorded:** 2026-12-04 UTC. **Selected source:**
`7c42143e63d06b5487a0a48542f97f59f6082bb0`.
The audit opens Actions artifact `15768601508`, checks the outer and inner
archive SHA-256 values, and extracts only the exact `OVMF_CODE.fd` whose hash
matches [F2](../../legal/j10-f2-ovmf-source.md). The installed 7-Zip 26.00
UEFIf parser lists 160 files and 29 folders, including 126 EFI file entries
with 103 distinct base names. The full parser path list is recorded in
[j20-ovmf-modules.json](../../legal/j20-ovmf-modules.json).

The parser reports 3,440,640 bytes of physical UEFI archive content and an
unparsed 212,992-byte tail in the 3,653,632-byte firmware file. The tail is
kept as an explicit coverage gap. `TlsDxe.efi` is present in the list; its name
does not prove an OpenSSL library or version inside the module. F2's OpenSSL
3.0.9 identification remains a source/build-chain finding.

Commands and raw results:

```text
7z l -slt OVMF_CODE.fd                    exit 0 (UEFIf, tail warning)
python3 -B docs/verification/j-ovmf-2026-12-04/audit_ovmf_modules.py ARTIFACT_ZIP
```

The second command regenerates and compares the committed JSON record. Its
wrong-artifact negative control returns exit 1. This listing is bounded to
the exact selected firmware bytes; a module-by-module comparison with the
versioned edk2 build source, linked third-party libraries and original
licence texts remains open.
