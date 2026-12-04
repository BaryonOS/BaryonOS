# Selected image package-entry provenance

**Source:** `7c42143e63d06b5487a0a48542f97f59f6082bb0`.
**Artifact:** Actions artifact `15768601508` from run `47190811676`.
**Recorded:** 2026-12-04 UTC.

`audit_package.py` reopens the exact downloaded outer archive, verifies its
SHA-256 and the inner package SHA-256 against the [J-00 identity](../../legal/j00-build-identity.json),
and checks all 20 inner files against `manifest.json`. It reads the two static
copy tables from the packager at the selected source commit and compares all
ten copied repository files byte for byte with their packaged entries. The
[result](../../legal/j20-package-files.json) records the route and SHA-256 for
every entry. Six firmware or copyright inputs are also byte-equal to members
of hash-pinned official Ubuntu [`ovmf` 2024.02-2ubuntu0.10](https://archive.ubuntu.com/ubuntu/pool/main/e/edk2/ovmf_2024.02-2ubuntu0.10_all.deb)
and [`seabios` 1.16.3-2](https://archive.ubuntu.com/ubuntu/pool/main/s/seabios/seabios_1.16.3-2_all.deb)
packages. The synthetic 1 MiB `volume.empty.img` also matches a fresh
`create_image(..., "empty")` invocation from the selected source commit.
Three entries remain generated or copied from build output: the package
manifest, loader and kernel. The Debian
copyright files are exact package copies, but they do not supply every full
upstream licence text required for redistribution.

Executed command (exit 0):

```text
python3 -B docs/verification/j-package-2026-12-04/audit_package.py SOURCE_CHECKOUT ARTIFACT_ZIP OVMF_DEB SEABIOS_DEB
```

This command requires the source checkout HEAD to equal the selected commit.
It also rejects tracked edits in that checkout and mismatched Debian package
hashes. Pointing it at the J dossier
checkout instead of the selected source checkout returned exit 1, as intended.
The audit's result is checked against the committed JSON record, so either a
changed package or a changed record is rejected. The independent image-byte
recheck remains in [the earlier receipt](../j-image-2026-12-03/README.md).

**Evidence limit:** File routes and exact copied bytes do not establish which
Rust code survived linking, the full firmware module graph, original upstream
licence texts for every component, or a reproduced package hash. The volume
generator writes a random identity to a sidecar JSON file, which is not part
of the package; the image bytes are deterministic. Those matters remain
open J-50 conditions.
