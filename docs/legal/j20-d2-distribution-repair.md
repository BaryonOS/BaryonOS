# D2 distribution repair specification

**Recorded:** 2026-12-09 UTC. **Decision basis:** project-owner decisions D2–D4
of 9 December 2026 ([#667](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7550151239)).
The distribution pause (D1) stays in force. This document specifies what J
requires before any affected distribution resumes; R owns the release
packaging that implements it. It is an internal assessment, not legal advice
or a human legal audit.

## Existing distributions and their shortfall

| Distribution | Third-party firmware | Shortfall | Evidence |
|---|---|---|---|
| Public pre-releases `ci-qemu-apt-20261111` and `-r2` (`qemu-apt-noble.tar`, `qemu-apt-resolute.tar`) | Ubuntu `seabios` 1.16.3-2 and 1.17.0-1ubuntu1 (LGPL-3), Ubuntu `ovmf`, other Ubuntu packages | No GPL-3.0/LGPL-3.0 text with the object code; source access only through Ubuntu archive URLs, with no project-controlled durable copy | [F1](j10-f1-public-qemu-apt.md) |
| Windows QEMU test bundle | `bios-256k.bin`, `VGA.rom` (Ubuntu `seabios` 1.16.3-2); `OVMF_CODE.fd`, `OVMF_VARS.template.fd` (Ubuntu `ovmf` 2024.02-2ubuntu0.10) | GPL-3.0 §6 Corresponding Source not provided (C3); OpenSSL notice not yet set | [J-00](j00-bundle-redistribution.md), [package map](j20-package-files.json) |

The OVMF per-module reconciliation ([record](j20-ovmf-licences.json)) found
all 126 firmware modules under BSD-2-Clause-Patent. The statically linked
OpenSSL 3.0.9 in `TlsDxe` ships an Apache-2.0 `LICENSE.txt`, whereas the
Ubuntu `debian/copyright` labels that tree `License: OpenSSL`. Notices follow
the upstream Apache-2.0 text.

## Required for any reissue

1. **Licence texts with the object code:** the unmodified GPL-3.0 and
   LGPL-3.0 texts for each SeaBIOS binary
   ([`j20-seabios-COPYING.txt`](j20-seabios-COPYING.txt),
   [`j20-seabios-COPYING.LESSER.txt`](j20-seabios-COPYING.LESSER.txt)), the
   edk2 `License.txt` (BSD-2-Clause-Patent,
   [`j20-ovmf-edk2-License.txt`](j20-ovmf-edk2-License.txt)) and the OpenSSL
   Apache-2.0 `LICENSE.txt`
   ([`j20-ovmf-openssl-LICENSE.txt`](j20-ovmf-openssl-LICENSE.txt)) for OVMF,
   both inside each archive and beside each download. The exact text-to-binary
   mapping, with SHA-256 per text, is the notice set
   [`j20-d2-notice-set.json`](j20-d2-notice-set.json). OpenSSL is labelled
   `Apache-2.0`, not `OpenSSL`; its tree has no `NOTICE` file, so only the
   licence copy (Apache-2.0 §4(a)) is required.
2. **Corresponding Source:** the exact Ubuntu three-file source package
   (`.dsc`, upstream tar, Debian tar) for every bundled firmware version, kept
   as a hash-checked copy at a durable public location controlled by the
   project, with clear directions next to the object code (GPL-3.0 §6(d)).
   Archive URLs alone are not sufficient for continued availability.
3. **New release identity:** corrected assets are published under a new tag
   and new hashes; existing assets are not silently replaced. The old
   pre-releases are withdrawn or annotated only after CI no longer depends on
   them.
4. **J review gate:** no new distribution until J has reviewed the exact bundle
   bytes against items 1–3.

## OVMF-only option

In the Windows bundle the only SeaBIOS bytes are `bios-256k.bin` and
`VGA.rom`. If the guest boots with OVMF in pflash, without `-bios`, and with
the VGA option ROM disabled, both files can be dropped. All LGPL-3/GPL-3
duties for the bundle then disappear, leaving BSD-2-Clause-Patent and the
Apache-2.0 OpenSSL notice. R tests this as a reproducible build variant; J
reviews the resulting bundle.

R reported a Linux host run on 2026-12-09 (`run-report`): pflash OVMF (Ubuntu
`ovmf` 2025.11-3ubuntu7.4), no `-bios`, `-nodefaults`, QEMU 10.2.1 TCG on
`q35-10.0`, both without a display device and with `-device VGA,romfile=`.
Both runs reached the M1 markers with raw exit 33, and `openat` tracing
showed no access to `bios-256k.bin` or any `vgabios-*` file. This shows that the
boot path needs no SeaBIOS or VGA BIOS file; it is not evidence about the
bundled OVMF 2024.02-2ubuntu0.10 binary. It is also not the Windows bundle:
its QEMU binary differs, WHPX was not tested and the
GOP display was not checked visually. The bundle is therefore **not** marked
free of LGPL-3/GPL-3 duties until the same two cases pass on the Windows test
version, which belongs in the owner's bundled physical-test package. That
check (both cases plus a GOP screen dump) is requested in H's package
[#926](https://github.com/BaryonOS/BaryonOS/pull/926); the script and raw-log
hashes are recorded in the R handoff
[c7550244854](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7550244854).

Update of 16 December 2026: [#1224](https://github.com/BaryonOS/BaryonOS/pull/1224)
ships the package with OVMF only. The hosted run on main recorded OVMF hashes
that match the Ubuntu `ovmf` 2024.02-2ubuntu0.10 entries in the
[package map](j20-package-files.json), so the
[per-module result](j20-ovmf-licences.json) applies unchanged. The package
contains no SeaBIOS bytes and carries the two notice texts from the
[notice set](j20-d2-notice-set.json). The licence status depends on the bytes
that are shipped, not on the boot test, so the package carries no LGPL-3.0 or
GPL-3.0 duties. The Windows boot (WHPX) and GOP checks remain functional
acceptance items. The package ZIP hash is not yet recorded because the package
upload is paused under owner decision D1. See the
[OVMF-only record](j20-ovmf-only-bundle.json).

## Jurisdiction and licence election

The Netherlands is the establishment jurisdiction as far as it matches the
facts, with applicable European and international duties (D4). For now only
legally permitted source distribution takes place. Apache-2.0 is elected for
genuinely dual-licensed crates where allowed (D3); J records the election per
component in a separate record based on R's declared crate-licence register.

## Not run

No reissue, deletion or publication was performed. CI dependence on the old
pre-release assets, the OVMF-only Windows boot test, the package ZIP hash,
durable source hosting and a
human legal audit remain open.
