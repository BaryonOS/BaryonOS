# J-70 free Public Preview without proprietary source disclosure

> **DRAFT — internal assessment, not legal advice.** Prepared by Specialist J
> (AI-assisted). It answers one owner requirement of 2026-12-16: a publicly
> accessible, free testing release must not disclose proprietary source code
> unnecessarily. Counsel questions are in [the owner decision list](j70-owner-decisions.md).

**Recorded:** 2026-12-16. **Source:** `origin/main` at `c56e3b70e`.

## 1. Which components force source disclosure when a binary is distributed

| Component group | Licence | Source duty on binary distribution | Evidence |
| --- | --- | --- | --- |
| Project-owned code, including file versions already licensed under MPL-2.0 | Owner's own; MPL-2.0 for earlier public versions | **None for the owner** (`judgement`). MPL-2.0 §3.2 binds those who distribute Covered Software they received under the licence. The owner distributes the owner's own code as licensor. A third party redistributing an MPL-licensed version would carry the §3.2 duty. Counsel to confirm (Q-8). | `j-observed`: the 17 SPDX-tagged files and the register are project files with only owner commits ([assessment](j70-mpl-transition-assessment.md)). |
| Token Guard plugin (`plugins/token-guard/`) | MPL-2.0, own `LICENSE`, owner-authored | As above. It is a development tool, not part of the OS image. | `j-observed` |
| Permissive third-party code and fonts (MIT, Apache-2.0, Zlib, BSD, Unlicense, OFL-1.1, public domain) | Per [THIRD-PARTY.md](../../THIRD-PARTY.md) | None. Licence texts, copyright notices and Apache-2.0 NOTICE content must ship with the binary. | `j-observed` registers; `upstream` licence texts in the component directories |
| Copyleft code in the OS source tree | — | None found. No GPL, LGPL or AGPL SPDX line or licence file occurs in the tree outside `docs/legal/` evidence copies. | `j-observed` (tree search, 2026-12-16) |
| SeaBIOS (`bios-256k.bin`, `VGA.rom`) and QEMU | LGPL-3.0/GPL-3.0; GPL-2.0 | **Yes**: Corresponding Source or a valid written offer, plus full licence texts. | [J-40](j40-distribution-scenarios.md), [SeaBIOS records](j20-seabios-acpi-dsdt.md) |
| OVMF (edk2 firmware) | BSD-2-Clause-Patent; OpenSSL 3.0.9 under Apache-2.0 | No source duty for the permissive parts; notices required. Linked-library licences are not yet fully resolved. | [OVMF licence record](j20-ovmf-licences.json): 126 modules consistent with their source headers; linked library instances unresolved |

## 2. Conclusions (`judgement`)

1. A Baryon OS preview image can lawfully be distributed as a binary without
   publishing Baryon OS source code, provided it ships the third-party licence
   texts and notices.
2. The GPL/LGPL source duty arises only from QEMU and SeaBIOS in test
   bundles. The simplest route is to ship the preview as a Baryon OS disk
   image plus OVMF, and to tell users to install QEMU from their own
   distribution. Bundling QEMU or SeaBIOS requires their Corresponding Source
   and full licence texts (D1 remains in force until then).
3. A binary-only preview does not protect source code while the repository
   itself is public. The owner accepted on 16 December 2026 that the source
   stays publicly readable under source-available terms (#1200); copyright,
   the licence notice and trademarks protect it, not secrecy. Selected future
   components could be kept private ([hybrid study](j70-hybrid-private-components.md)).
4. A lawful user may still observe, study and test the binary, and decompile
   it where indispensable for interoperability (Directive 2009/24/EC
   Articles 5(3) and 6). Binary distribution limits disclosure; it does not
   create secrecy against these acts.
5. Product law does not require public source code. The CRA requires a
   software bill of materials in the technical documentation, which is given
   to market-surveillance authorities on request, not published (Regulation
   (EU) 2024/2847, Annex I Part II(1) and Annex VII point 8; checked against the
   OJ text on 16 December 2026).

## 3. Release-engineering requirements for a binary-only preview

To be implemented by Builder (image contents) and CI (release gate), not by J. They are release-image acceptance criteria: no preview build is distributed until all six pass on the exact image bytes and J has reviewed them.

| ID | Requirement | Reason |
| --- | --- | --- |
| R-1 | Ship release builds without debug information and without embedded source text. | Avoids unnecessary disclosure. |
| R-2 | Remap or remove build-machine paths in binaries (for example Rust `--remap-path-prefix`). | The [J-20 path diagnosis](j20-rebuild-path-diagnosis.json) showed that checkout paths reach the loadable bytes; they can also reveal private local paths. |
| R-3 | Include a `THIRD-PARTY-NOTICES` file with every licence text and Apache-2.0 NOTICE content for the components actually in the image, generated from the release SBOM. | Permissive-licence duties (section 1). |
| R-4 | Keep QEMU and SeaBIOS out of the preview package, or ship them only with complete Corresponding Source and licence texts. | GPL/LGPL duties. |
| R-5 | Show the Public Preview licence before download and in the installer, with an explicit acceptance step. | Contract formation; see the [preview licence draft](j70-public-preview-licence-draft.md). |
| R-6 | Keep a non-public SBOM and build record per preview build. | CRA technical documentation; J-60 dossier. |

## 4. Evidence limits

- The tree search covers SPDX lines and licence files, not copied snippets
  without notices.
- OVMF linked-library licences remain open in the J-20 record.
- Section 2.1 relies on the owner being the sole rights holder, which awaits
  owner statement D-3.
