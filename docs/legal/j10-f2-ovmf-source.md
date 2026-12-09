# J-10/F2 — OVMF source and OpenSSL version

**Recorded:** 2026-12-03 UTC. **Scenario:** redistribution of the inspected
Windows QEMU image identified by [J-00](j00-build-identity.json), whose
`OVMF_CODE.fd` and `OVMF_VARS.template.fd` came from Ubuntu `ovmf`
`2024.02-2ubuntu0.10`. This is source and package inspection, not an
independent firmware rebuild or a complete module parse.

## Source-to-binary chain

The public [CI QEMU APT release](https://github.com/BaryonOS/BaryonOS/releases/tag/ci-qemu-apt-20261111-r2)
contains `ovmf_2024.02-2ubuntu0.10_all.deb` in its noble tar. Its SHA-256 is
`78a6a3a4ffa666f1cb25e9069e4ec9270b5ceac7987b6eefc2674bd3f58a1473`.
The extracted `OVMF_CODE_4M.fd` and `OVMF_VARS_4M.fd` hashes are respectively
`ad23261d43116abc3747d59a7837fbf578c9586a8993f4eeba064cd07eccb083`
and `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e`.
Both exactly match the earlier J-observed image entries. This binds the
inspected firmware bytes to the Ubuntu package, not merely to a version
string (`j-observed`).

The release `SOURCES.txt` lists Ubuntu's three source files. Each was
downloaded and matched to its listed SHA-256 (`j-observed`):

- `edk2_2024.02.orig.tar.xz`: `3986e42620845cf799ed2cc863fe97603a433e64842e335fe8f4746d9b3b5b21`.
- `edk2_2024.02-2ubuntu0.10.debian.tar.xz`: `590bbf0244e81e689ce325304c45fe20ac2d5ad9682470e3bc84352e2b1970fd`.
- `edk2_2024.02-2ubuntu0.10.dsc`: `98eb54dcbaab20528fb3392dbf65eeb02283905b6a77f7cfb69f3fd502921d8b`.

The orig tar contains
`CryptoPkg/Library/OpensslLib/openssl/VERSION.dat`, which declares
`MAJOR=3`, `MINOR=0`, `PATCH=9`, and `LICENSE.txt`, whose heading identifies
Apache License 2.0. No OpenSSL `NOTICE` file is listed in this tar. Ubuntu's
`debian/rules` invokes `OvmfPkg/OvmfPkgX64.dsc` for the non-secure 4 MiB x64
firmware; that DSC selects `OpensslLib` and `OpensslLibCrypto` instances. The
source package therefore resolves the earlier OpenSSL-version question to
**3.0.9 under Apache-2.0**, with a direct package-byte link to the inspected
image. A binary-level confirmation of the linked module version was not
performed, so this is a source/build-chain finding (`upstream` plus
`j-observed`), not a direct string recovered from the firmware.

## Module coverage and verdict

The source tar includes brotli, oniguruma, mbedtls and libfdt trees. The
selected `OvmfPkgX64.dsc` and `OvmfPkgX64.fdf` do not name those components in
the targeted text search; absence from those two files is insufficient to
prove absence from all included build fragments or the binary. The exact
firmware-volume module list has **not** been parsed. The missing evidence is a
module/FV listing of the exact `OVMF_CODE.fd`, reconciled against Ubuntu's
build options and each third-party component's licence and notice.

**Verdict for OpenSSL 3.0.9 in the examined image: permitted** under Apache-2.0
§4(a), because the bundle contains a byte-verified Apache-2.0 text. This
inherits the narrower [J-00 assessment](j00-bundle-redistribution.md); it does
not establish that every OVMF module's obligations are met.

**Verdict for OVMF third-party module completeness: not yet determinable.**
The smallest evidence step is a parse of the exact firmware volume and a
module-by-module licence reconciliation. If a present module's notice or
licence text is missing, add the upstream text and attribution to the package
before distribution. The release packaging belongs to R after GOLF.

**Primary sources:** Ubuntu's
[`edk2_2024.02-2ubuntu0.10.dsc`](https://archive.ubuntu.com/ubuntu/pool/main/e/edk2/edk2_2024.02-2ubuntu0.10.dsc)
and linked source tarballs, retrieved 2026-12-03;
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0), January 2004,
§4. No supported-release or whole-firmware compliance is claimed.

## Module-to-source update (2026-12-09)

The [module-to-source map](j20-ovmf-source-map.json) parses both flash volumes
of the exact image, including the tail the 7-Zip listing left open. It maps all
128 modules to 126 edk2 `.inf` files by `FILE_GUID` and the `OvmfPkgX64.fdf`
listing, with no unresolved GUID; method and limits are in
[its verification record](../verification/j-ovmf-source-map-2026-12-09/README.md).
The `TlsDxe` image carries the OpenSSL provider parameter
`openssl-version` = `3.0.9`, which confirms the OpenSSL 3.0.9 finding above at
the binary level for that module (`j-observed`).
No brotli, oniguruma, mbedtls or libfdt module is present as a separate
firmware file; whether any of them is statically linked into a module is
not determined. Ubuntu's 36 active patches include 15 OpenSSL CVE backports
in `OpensslLib`, a patch that removes the MbedTls include paths and one that
disables brotli compression in host BaseTools.
**Module completeness verdict: the module list is now
determined; third-party licence completeness remains not yet determinable**
until each module's linked library instances and the notices are reconciled.
