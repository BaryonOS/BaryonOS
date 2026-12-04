# J assessment: redistribution of firmware, fonts and licence texts in the Windows QEMU test bundle

Status: internal legal assessment by Specialist J under the owner's clarification of 2026-12-03 (~20:10Z). The owner decides on distribution and publication.
Date: 2026-12-03 (facts gathered 20:05–20:17Z UTC).

## Scope

- **Image:** `NieuwOS-Testversie-Windows-QEMU.zip`, sha256 `ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.
  - Source commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`, profile `native-system-materiaal`.
  - CI run 47190811676, artifact 15768601508.
  - Earlier J observation: all 20 entries hashed (see the J-00 record).
- **Scenario (J-40 scenario 2):** the project owner offers this bundle as a free downloadable test image to testers. Two forms are distinguished:
  - **S2a (as today):** the CI artifact on a public repository, uploaded on every push to `main`, with 1-day retention. An anonymous download request to the artifact API returned HTTP 401 (tested 2026-12-03T20:16Z). J has not tested which signed-in users can download it.
  - **S2b:** a deliberately published download, for example a release asset.
  - Each verdict below applies to S2b. S2a involves the same act of passing copies to other parties whenever someone other than the owner downloads the artifact, so the same conditions apply.
- **Jurisdiction:**
  - *Assumption, for the owner to confirm:* the distributor is established in the Netherlands, so Dutch copyright law (Auteurswet) applies to acts in NL.
  - Copyright infringement is governed by the law of the country for which protection is claimed (Rome II, Regulation (EC) 864/2007, Art. 8(1); *cited from knowledge, text not retrieved this round*). Each licence condition below is therefore applied as the licence states it, independent of country.
  - GPL-3.0, LGPL-3.0, Apache-2.0, MIT, BSD and OFL-1.1 contain no choice of law. MPL-2.0 §8 (read 2026-12-03) points to the courts and law of the jurisdiction where the defendant has its principal place of business.
- **Evidence tags:** `j-observed` = J hashed or inspected the bytes; `run-report` = CI log only; `upstream` = official upstream text or repository, with commit or tag; `judgement` = J's reasoning.

## Summary

| # | Component in the bundle | Licence | Verdict |
|---|---|---|---|
| 1 | OVMF: edk2 core (BSD-2-Clause-Patent) | BSD-2-Clause-Patent | **Permitted** (conditions met) |
| 2 | OVMF: OpenSSL inside the firmware | Apache-2.0 (3.x) or the OpenSSL licence (1.x) | **Permitted** (conditions met under either licence) |
| 3 | OVMF: any further third-party modules | MIT / BSD-2 / BSD-3 / other | **Not yet determinable** |
| 4 | SeaBIOS `bios-256k.bin`, `VGA.rom` (vgabios-stdvga) | LGPL-3.0, which incorporates GPL-3.0 | **Not permitted in this scenario** for the examined bundle: conditions C2 and C3 are unmet. A corrected bundle may be permitted once those conditions are met. |
| 5 | Open Sans 1.10 atlas in `kernel.elf` | Apache-2.0 | **Permitted** (conditions met) |
| 6 | Noto Sans Mono bitmaps (`noto-sans-mono-bitmap` 0.4.0) | OFL-1.1 (glyph data) + MIT (crate) | **Permitted** (conditions met) |
| 7 | Third-party Rust crates linked into the binaries | MIT OR Apache-2.0 (`r-efi`: also LGPL-2.1+) | Identified crates: **permitted** under the Apache-2.0 option (conditions factually met; decision point D3). Completeness of the crate set: **not yet determinable** (J-10/J-20). |
| 8 | Licence and notice texts themselves | GPL/LGPL/Apache/OFL/MIT verbatim-copy permissions | **Permitted** |
| 9 | Project-owned code, scripts and README | Owner's own work; MPL-2.0 per `LICENSING.md` | Owner-authored parts: **permitted**. Whether third-party contributions are included: **not yet determinable** (J-10). A notice is recommended. |

## 1. OVMF: edk2 core

- **Facts:**
  - `OVMF_CODE.fd` (`ad23261d…`) and `OVMF_VARS.template.fd` (`5d2ac383…`), both j-observed.
  - Origin: Ubuntu package `ovmf` 2024.02-2ubuntu0.10 (run-report and package `manifest.json`).
  - `licenses/OVMF-COPYRIGHT` (j-observed, `0169b5ae…`) is the Debian copyright file. It contains the full BSD-2-Clause-Patent text and the copyright lines for `OvmfPkg/*`, `MdePkg` and others.
- **Source:** BSD-2-Clause-Patent, condition 2: "Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution." (Text as included in `OVMF-COPYRIGHT`.)
- **Application:**
  - Condition 2 is met: the notice, conditions and disclaimer are in `licenses/` next to the binary.
  - Condition 1 concerns source code and does not apply.
  - BSD-2-Clause-Patent does not require source code to be provided.
- **Verdict:** Permitted.

## 2. OVMF: OpenSSL inside the firmware

- **Facts:**
  - Upstream `edk2-stable202402` pins submodule `CryptoPkg/Library/OpensslLib/openssl` at `de90e54b` ("Prepare for release of 3.0.9"). Its `LICENSE.txt` is Apache License 2.0, and the commit has no `NOTICE` file (HTTP 404). Evidence: upstream, via the GitHub API, 2026-12-03.
  - Ubuntu builds from a single repacked `edk2_2024.02.orig.tar.xz` (21,761,992 bytes, per the `.dsc`). J has **not** verified which OpenSSL version that tarball contains.
  - `OVMF-COPYRIGHT` labels `CryptoPkg/Library/OpensslLib/openssl/*` with the old "OpenSSL" licence and includes its full text. Apache-2.0 appears there only as a reference to a Linux path.
- **Source:**
  - Apache-2.0 §4(a): "You must give any other recipients of the Work or Derivative Works a copy of this License".
  - Apache-2.0 §4(d): applies only if the Work includes a "NOTICE" text file.
  - OpenSSL licence (1.x): conditions 2–3, binary notice and acknowledgement, as included in `OVMF-COPYRIGHT`.
- **Application:**
  - **If the firmware contains OpenSSL 3.x (Apache-2.0):** the package contains `licenses/OpenSans-Apache-2.0.txt`, which J found byte-identical to `https://www.apache.org/licenses/LICENSE-2.0.txt` (sha256 `cfc7749b…`, j-observed). §4(a) is therefore factually met, and §4(d) does not apply.
  - **If the firmware contains OpenSSL 1.x:** the full OpenSSL licence text, including the original SSLeay licence and the Eric Young attribution, and the copyright lines are present (`OVMF-COPYRIGHT`, j-observed).
- **Verdict:** Permitted. The conditions are met under either licence.
- **Recommended correction (accuracy, not a licence condition):** state in `OVMF-COPYRIGHT` or a project notice that the bundled edk2 2024.02 uses OpenSSL 3.0.x under Apache-2.0, and point to the included Apache text.

## 3. OVMF: completeness of third-party modules

- **Facts:**
  - The edk2 tree carries further submodules: brotli (MIT), oniguruma (BSD-2), MIPI SyS-T (BSD-3, listed), libfdt, mbedtls, berkeley-softfloat and others (upstream `.gitmodules` at `edk2-stable202402`).
  - J has not established which of these are compiled into `OVMF_CODE.fd`. `OVMF-COPYRIGHT` does not list brotli or oniguruma.
- **Verdict:** Not yet determinable on the available evidence.
- **Evidence that settles it:** the firmware-volume module list of `OVMF_CODE.fd` (for example via `uefi-firmware-parser`), or Ubuntu's build log and `OvmfPkgX64.dsc/.fdf` at 2024.02 with the build flags used.
- **Smallest conservative measure:** add to `licenses/` the licence texts of every edk2 submodule present in the orig tarball (MIT, BSD-2, BSD-3 and Apache-2.0 texts). This is a small superset that covers every outcome.

## 4. SeaBIOS: `bios-256k.bin` and `VGA.rom`

- **Facts:**
  - The bundle contains `bios-256k.bin` (`1a9ea4f1…`) and `VGA.rom` (`4eecd8e7…`), both j-observed, from Ubuntu `seabios` 1.16.3-2 (run-report and manifest).
  - Upstream `rel-1.16.3` ships `COPYING` (GPL-3.0) and `COPYING.LESSER` (LGPL-3.0).
  - `vgasrc/vgabios.c` states: "This file may be distributed under the terms of the GNU LGPLv3 license." (upstream).
  - `licenses/SeaBIOS-COPYRIGHT` (j-observed) contains the copyright holders. For the licence texts it says only "/usr/share/common-licenses/LGPL-3", a path that does not exist on Windows.
  - The bundle contains no GPL-3.0 or LGPL-3.0 text, no source code, no written offer, and no directions to the source.
- **Source:**
  - LGPL-3.0 preamble: "This version of the GNU Lesser General Public License incorporates the terms and conditions of version 3 of the GNU General Public License, supplemented by the additional permissions listed below."
  - GPL-3.0 §4: "…give all recipients a copy of this License along with the Program."
  - GPL-3.0 §6: "You may convey a covered work in object code form under the terms of sections 4 and 5, provided that you also convey the machine-readable Corresponding Source under the terms of this License, in one of these ways: …"
  - GPL-3.0 §6(d) permits access "from a designated place" and allows the source to sit "on a different server (operated by you or a third party)" with "clear directions next to the object code saying where to find the Corresponding Source". It adds: "you remain obligated to ensure that it is available for as long as needed to satisfy these requirements."
  - Official texts: `https://www.gnu.org/licenses/gpl-3.0.txt` and `https://www.gnu.org/licenses/lgpl-3.0.txt`, retrieved 2026-12-03.
- **Application:** the bundle conveys unmodified SeaBIOS object code as separate files. It is not combined with BaryonOS code; QEMU loads it. The LGPL's additional permissions for "Combined Works" are therefore not needed, and GPL-3.0 §4–6 apply directly through the LGPL.

  | Condition | Status in this build |
  |---|---|
  | C1. Keep the copyright notices | **Met** (`SeaBIOS-COPYRIGHT`) |
  | C2. Give a copy of GPL-3.0 and LGPL-3.0 | **Not met** |
  | C3. Provide the Corresponding Source by one of the ways in §6 | **Not met** |
- **Verdict for S2b with the examined bytes:** **not permitted in this scenario** because C2 and C3 are unmet. A corrected bundle could be permitted once both are met. The same conditions apply to S2a whenever the artifact reaches anyone other than the owner.
- **Smallest change, option A (keep SeaBIOS):**
  1. Add `licenses/GPL-3.0.txt` and `licenses/LGPL-3.0.txt` (upstream `COPYING`/`COPYING.LESSER` at `rel-1.16.3`, or the FSF texts).
  2. Publish next to the bundle, from the same place, the exact source for 1.16.3-2: `seabios_1.16.3.orig.tar.gz` (637,076 B), `seabios_1.16.3-2.debian.tar.xz` (8,908 B) and `seabios_1.16.3-2.dsc` (1,589 B). All three are present in the Ubuntu pool (HTTP 200, 2026-12-03).
  3. Add one line to `README.md` saying where the source is.

  A pool link alone is weaker. The project's own ADR (`docs/DECISIONS.md`, QEMU apt bundle) records that Ubuntu pocket indexes list only the newest version, and §6(d) leaves the obligation with the distributor.
- **Smallest change, option B (stop redistributing SeaBIOS):** use the `bios-256k.bin` and `vgabios-stdvga.bin` of the user's own QEMU installation instead of bundling them. This removes the obligation, but changes how the launcher pins hashes. It is a product decision for R and U. J has not verified that the Windows QEMU builds ship these files.

## 5. Open Sans 1.10 atlas

- **Facts:**
  - J found the full 193,017-byte `ui/graphics/assets/open-sans-atlas.rle` (sha256 `a4e3efa8…`) inside `esp/kernel.elf` (j-observed). The Inter atlas is absent (j-observed).
  - Repository provenance: Open Sans Regular/Semibold 1.10, name tables declare Apache-2.0, TTF hashes recorded.
  - Package: `OpenSans-Apache-2.0.txt` (identical to the official text, j-observed), `OpenSans-NOTICE.md`, `OpenSans-font-provenance.json`.
- **Source:** Apache-2.0 §4(a) (copy of the licence), §4(b) ("You must cause any modified files to carry prominent notices stating that You changed the files"), §4(d) (NOTICE file only if the Work has one).
- **Application (judgement):** the rasterised atlas is treated conservatively as a Derivative Work.
  - §4(a) is met.
  - §4(b) is met: `OpenSans-NOTICE.md` states that the atlas is derived and how.
  - §4(d): J found no evidence of an upstream NOTICE file for Open Sans 1.10. Not verified at the upstream source; low risk.
- **Verdict:** Permitted.
- **Defects (accuracy):** `OpenSans-NOTICE.md` refers to `licenses/Apache-2.0.txt` and `assets/font-provenance.json`. In the bundle these files are named `OpenSans-Apache-2.0.txt` and `OpenSans-font-provenance.json`. The notice also describes Inter (`licenses/OFL-Inter.txt`), which is not in this build. Fix the file names and mark the Inter section as not applicable to this bundle.

## 6. Noto Sans Mono bitmaps

- **Facts:**
  - Crate `noto-sans-mono-bitmap` 0.4.0 is compiled (run-report). `ui/native/Cargo.lock` and the `sdk/examples` locks pin 0.4.0 (source). Its symbols are present in `kernel.elf` (j-observed).
  - Crate licence: MIT. The local 0.4.0 `LICENSE` is identical to the bundled `noto-sans-mono-bitmap-MIT.txt` and to upstream at `d9c813ad` (`d084589a…`).
  - The glyph data is rasterised from `NotoSansMono-Regular.ttf`. That file has the same git blob (`c2bbb5a3…`) at upstream commits `d9c813ad` (0.4.0) and `636fb222` (0.3.2): same font, same copyright ("Copyright 2022 The Noto Project Authors"), OFL-1.1.
  - The bundled `NotoSansMono-OFL.txt` equals the official `notofonts/latin-greek-cyrillic` `OFL.txt` apart from trailing whitespace (j-observed).
- **Source:** SIL OFL 1.1, Conditions 1 (not sold by itself), 2 (each copy contains the copyright notice and the licence), 3 (Reserved Font Names) and 5 (the Font Software stays under the OFL; this does not extend to documents created with it).
- **Application (judgement):** the bitmaps are treated conservatively as a Modified Version of the Font Software.
  - C1 is met: no sale.
  - C2 is met: the copyright line and full licence are bundled.
  - C3 does not apply: the copyright line declares no Reserved Font Name.
  - C5 is met: `NotoSansMono-NOTICE.md` states that the glyph data is OFL. The MIT crate code is separate.
- **Verdict:** Permitted.
- **Defect (accuracy):** `NotoSansMono-NOTICE.md` (`Native-graphics-README.md` section) describes crate version 0.3.2 and its tarball hash, but 0.4.0 is built. Update the version and hash. The substance is unchanged (same MIT text, same font).

## 7. Third-party Rust crates in the binaries (preliminary; completed in J-10/J-20)

- **Facts:**
  - The run-report shows these external crates compiled in the build step: aead 0.6.1, block-buffer 0.12.1, cfg-if 1.0.5, chacha20 0.10.2, chacha20poly1305 0.11.0, cipher 0.5.2, cmov 0.5.4, cpufeatures 0.3.1, crypto-common 0.2.2, ctutils 0.4.7, digest 0.11.3, hybrid-array 0.4.15, inout 0.2.6, poly1305 0.9.1, rand_core 0.10.1, sha2 0.11.1, typenum 1.20.1, universal-hash 0.6.1, zeroize 1.9.2, the vendored hkdf 0.13.0 and hmac 0.13.0, and r-efi 7.2.0 in the loader.
  - Each is `MIT OR Apache-2.0`; r-efi is `MIT OR Apache-2.0 OR LGPL-2.1-or-later` (source: `Cargo.toml` of each crate).
  - Symbols for chacha20, poly1305, sha2, hkdf, hmac, zeroize, typenum and aead are present in `kernel.elf` (j-observed). The loader is stripped, so r-efi presence cannot be seen from symbols.
  - None of these crates has a NOTICE file in its package. The bundle contains no notice naming these crates.
- **Application (judgement):** under the Apache-2.0 option, only §4(a) applies to unmodified object code. The bundled Apache text meets it factually, and §4(d) does not apply. Under the MIT option, the copyright and permission notice of each crate must be included, which is **not** met.
- **Verdict:** for the crates identified above, permitted under the Apache-2.0 option. Whether the crate set is complete is not yet determinable: the embedded app ELFs have to be mapped to a full dependency graph (J-10/J-20).
- **Decision point D3 (owner):** formally elect Apache-2.0 (or MIT) for these crates, and add a third-party notice that lists the crates and versions and states the election. This is recommended in any case for clarity, and it is required if MIT is chosen.

## 8. The licence texts themselves

The GPL-3.0 and LGPL-3.0 texts permit verbatim copying in their own headers ("Everyone is permitted to copy and distribute verbatim copies of this license document"). The Apache-2.0, MIT, BSD and OFL texts are distributed because the licences themselves require recipients to receive them. **Permitted.**

## 9. Project-owned code, scripts and README

- **Facts:**
  - `kernel.elf`, `BOOTX64.EFI`, the embedded apps, `Start-NieuwOS.ps1`, `Acceleration.ps1` and `README.md` are project code.
  - `LICENSING.md`: MPL-2.0 for project-owned software, and "Anyone distributing MPL-covered source code or executable forms remains responsible for complying with MPL-2.0 and with the notices required by third-party components actually included in that distribution."
  - The bundle has no MPL text, no MPL notice and no pointer to the source.
- **Application (judgement):** as rightsholder, the owner needs no licence to distribute their own code. MPL §3.2 binds licensees who redistribute. Whether every contribution in these binaries is the owner's is a J-10 provenance item: contributor set and vendored code. If third-party MPL contributions are present, MPL §3.2(a) applies to the owner as distributor (inform recipients how to obtain the Source Code Form).
- **Verdict:** permitted for the owner-authored parts. Whether third-party contributions are included is not yet determinable (J-10 contributor and vendored-code check); if they are, MPL §3.2(a) applies ("You must inform recipients of the Executable Form how they can obtain a copy of such Source Code Form…", read 2026-12-03). Recommended: add the MPL-2.0 text and a source pointer (repository URL plus commit `7c42143e63d06b5487a0a48542f97f59f6082bb0`) to the bundle, so recipients actually receive the MPL rights `LICENSING.md` describes.

## Other factual defect

`README.md` in the bundle describes `native-window-session` as the opened profile, but `manifest.json` and the workflow say `native-system-materiaal` (j-observed). This is consumer information, not a licence condition. Correct it in the packager after GOLF.

## Formal assessment by a third party

None of the licences above requires an assessment, certification or signature by a competent party for redistribution. J-40 handles EU product rules (cyber resilience, accessibility) separately, after reading the official texts.

## Open decisions for the owner

- **D1. Decided:** The project owner directed that the per-push CI upload be paused (2026-12-03T20:23:39Z, [decision record](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391161885)). Execution belongs to CI and remains parked; this assessment does not change the workflow.
- **D2.** SeaBIOS: option A (texts + source next to the bundle) or option B (stop bundling SeaBIOS).
- **D3.** The licence election for the dual-licensed crates (Apache-2.0 recommended), and a crate notice.
- **D4.** Confirm the jurisdiction assumption (NL establishment).

## Parked remediation (after GOLF; proposals for R and CI, not pushed)

1. Packager: add `GPL-3.0.txt` and `LGPL-3.0.txt`, plus SeaBIOS Corresponding Source or option B.
2. Packager: add a third-party crate notice (D3), and the edk2 submodule licence texts (§3, conservative).
3. Notices: fix the file names in `OpenSans-NOTICE.md`, fix the 0.3.2→0.4.0 version in the Noto notice, and state Apache-2.0 for OpenSSL 3.x in the OVMF notice.
4. README: fix the profile name, and add the MPL text and source pointer.

## Follow-up questions logged

- **F1.** The `ci-qemu-apt-20261111-r2` pre-release is a durable public release. Its assets are `qemu-apt-noble.tar` (64,972,800 B), `qemu-apt-resolute.tar` (72,560,640 B), two `*-SOURCES.txt` files and `SHA256SUMS` (`gh release view`, 2026-12-03). It redistributes Ubuntu packages (QEMU, OVMF, SeaBIOS) and raises the same GPL-3.0 §6 source question. Not yet assessed; no verdict this round.
- **F3.** Who can download a CI artifact of this public repository: J only tested anonymous access (HTTP 401). GitHub's documentation on artifact access has not been read yet.
- **F2.** The OpenSSL version in Ubuntu's repacked edk2 orig tarball (§2) and the OVMF module list (§3).


## Evidence boundary

The file records the earlier Specialist J assessment and observations from [#849](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391099913), checked against the [J-00 identity record](j00-build-identity.json). The present documentation step did not rebuild the image or repeat its binary inspection. A later source or package change requires a new assessment. The distribution decision remains with the project owner; this is an internal finding, not external certification.

## Primary sources and provenance

The legal texts below are the primary sources for the stated provisions. This
documentation review checked the source pages on 2026-12-03 UTC; binary and
upstream-version findings retain the earlier J provenance stated above.

- Free Software Foundation, [GNU GPL version 3](https://www.gnu.org/licenses/gpl-3.0.en.html), 29 June 2007, §§4 and 6; [GNU LGPL version 3](https://www.gnu.org/licenses/lgpl-3.0.en.html), 29 June 2007, preamble and §0.
- Apache Software Foundation, [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0), January 2004, §4.
- SIL, [Open Font License 1.1](https://openfontlicense.org/), 26 February 2007, conditions 1–5.
- Mozilla, [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/), §3.2.
- Earlier upstream-version and artifact observations remain documented in [#849](https://github.com/BaryonOS/BaryonOS/issues/849#issuecomment-7391099913) and the [J-00 record](j00-build-identity.json); this step did not repeat the binary inspection.
