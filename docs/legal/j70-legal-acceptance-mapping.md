# J-70 legal obligations mapped to release acceptance

Status: **approved by the owner on 17 December 2026** (decisions A-MAP, A-GATE and A-R6 in the [owner decisions](j70-owner-decisions.md)). This document does not change the
binding matrix in [FULL-TEST-RELEASE.md](../FULL-TEST-RELEASE.md) or the
criterion register in `docs/progress.json`. Checks marked *new* are sub-checks
of the named FR criteria under decision A-MAP; they add no criteria or weights.

Sources: the [legal requirements register](j70-legal-requirements-register.md),
the [binary preview assessment](j70-binary-preview-distribution.md) (R-1 to R-6),
the [accessibility and export assessment](j70-accessibility-and-export-assessment.md),
the [update and support policy draft](j70-update-and-support-policy-draft.md)
and the [owner decisions](j70-owner-decisions.md). Legal readings are J's
`judgement` and are not legal advice; items marked *counsel* need qualified
review.

Coverage values: **covered** (an existing FR criterion already tests it),
**partial** (an existing criterion or gate covers part of it), **new** (no
criterion tests it), **process** (a document or procedure, not a product test).

Stage: **Preview** means the first official Public Preview (owner decision S-6
puts accessibility there as well); **Commercial** means the paid release.

## 1. Release image (R-1 to R-6)

| ID | Obligation | Existing criterion or gate | Coverage | Proposed acceptance check | Owner | Stage |
| --- | --- | --- | --- | --- | --- | --- |
| R-1 | No debug information or embedded source in shipped binaries | FR-R04; `tools/release_image_gate.py` (#1226, issue #1209), report-only | partial | The gate blocks the release image when a debug section is present | CI | Preview |
| R-2 | Build-host paths are remapped | FR-R04; same gate, report-only | partial | The gate blocks on any build-host path prefix in shipped files | CI | Preview |
| R-3 | Notices cover everything shipped, including fonts, models and firmware | FR-R04 ("missing license/SBOM ... block acceptance"); crate notices #1233/#1246; OVMF notices in the gate | partial | The notice file in the image is generated from the image SBOM and fails closed on any shipped component without a licence record. Font records: `j20-assets.json`, `j20-open-sans-license.*`, `j10-copying-noto.md`. The current profile ships no model files (`j20-model-profile.json`) | CI (gate), J (records) | Preview |
| R-4 | No QEMU, SeaBIOS or OVMF in the consumer image | FR-R04; same gate, report-only | partial | The gate blocks the consumer image when any of these is present | CI | Preview |
| R-5 | The installer shows the Public Preview licence and requires explicit acceptance | FR-S01 (first use) | new | The licence text shown matches the build; declining exits without installing or creating a profile; the accepted licence version is recorded locally | Builder (installer, #1236), CI (test) | Preview |
| R-6 | A non-public SBOM and build record exist for each preview build | FR-R04 | partial | The build record (reproduction report and package hash) and the image SBOM are produced for every preview build and stored at the location the owner chooses | CI | Preview |

## 2. Accessibility (Directive (EU) 2019/882, Annex I Section I point 2)

| Point | Obligation | Existing criterion | Coverage | Proposed acceptance check | Owner | Stage |
| --- | --- | --- | --- | --- | --- | --- |
| (c), (f) | Flexible magnification, brightness and contrast | FR-U05 (scale/zoom, contrast) | partial | A system magnifier and a brightness control work in every native surface, including sign-in and recovery | Builder | Preview |
| (d) | Alternative to colour | FR-U05 ("information without color alone") | covered | — | Builder | Preview |
| (e) | Alternative to audible signals | FR-U05 | new | Every audible alert has a visual equivalent | Builder | Preview |
| (h) | Sequential instead of simultaneous key control | FR-U05 | new | Sticky keys or an equivalent make every key combination usable one key at a time | Builder | Preview |
| (j) | No triggers for photosensitive seizures | FR-U05 (reduced motion) | new | No system animation flashes more than three times per second | Builder | Preview |
| (l) | Alternative to biometric identification | FR-S02 | covered | Sign-in is secret-based; any later biometric option keeps a non-biometric path | Builder | Preview |
| (m) | Enough and adjustable time | FR-U05, FR-S02 | new | Every timeout (lock, dialog, notification) can be extended or turned off | Builder | Preview |

## 3. Updates and security (Regulation (EU) 2024/2847, CRA)

| Source | Obligation | Existing criterion | Coverage | Proposed acceptance check | Owner | Stage |
| --- | --- | --- | --- | --- | --- | --- |
| Annex I Part I (2)(c) | Security updates install automatically by default, with a clear opt-out, a notification and temporary postponement | FR-B03 | new | Default on; opt-out, notification and postponement work natively; postponement is temporary | Builder | Preview (best effort), Commercial |
| Annex I Part II (2) | Security updates separate from functionality updates where technically feasible | FR-B03 | new | A security update installs without a feature update | Builder, CI | Commercial |
| Annex II (7), (8) | User information: support end date, how to install updates, how to turn automatic updates off | FR-A10 | new | Help and update settings state the support end date and both instructions | Builder, J (text) | Commercial |
| Annex II (8); Annex I Part I (2)(c) | Release limitation (owner B03 decision, 17 December 2026): without a working TPM, verified security updates are staged but not applied until a separate non-TPM update path exists | FR-A10 | new | While the build record has `tpm_less_security_updates` other than `"applied"`, Help, update settings and the release notes state the limitation and the edition is not production | Builder, CI (gate), J (text) | Preview: documented; production: blocking |
| Art. 13(9) | Each security update stays available for at least ten years | — | process | Signed update archive retention in the release procedure | CI | Commercial |
| Art. 14 | Report actively exploited vulnerabilities and severe incidents (from 11 September 2026) | — | process | Vulnerability-handling procedure and contact in `SECURITY.md` (S-1, S-2) | Owner, J | Now |
| Annex III Class I point 11; Art. 32 | Operating systems are important products (Class I); conformity route | — | process, counsel | Conformity assessment route chosen before the commercial release | Owner, J, counsel | Commercial |

## 4. AI features (Regulation (EU) 2024/1689, AI Act, as amended by Regulation (EU) 2026/1744)

| Source | Obligation | Existing criterion | Coverage | Proposed acceptance check | Owner | Stage |
| --- | --- | --- | --- | --- | --- | --- |
| Art. 50(1) | Users are told that they interact with an AI system, unless obvious | FR-L02 | new | Every AI surface states that it is AI before the first interaction | Builder | First release with AI UI |
| Art. 50(2) | Generated synthetic content is marked in a machine-readable way | FR-L02 | new | Generated text, image, audio or video carries a machine-readable AI-generated marker | Builder | First release with generative output (dates per register C-12) |

## 5. Owner product decisions

| Decision | Obligation | Existing criterion | Coverage | Proposed acceptance check | Owner | Stage |
| --- | --- | --- | --- | --- | --- | --- |
| D-8 | A preview build states its end date; no time bomb, forced shutdown, data lockout or forced conversion | — | new | The end date shows in system information and the licence; after it, data stays readable and exportable and the system keeps starting | Builder, CI | Preview |
| D-9 | No mandatory account, telemetry, advertising identifier or automatic crash upload | FR-S01, FR-B04 | covered | — | Builder | Preview |
| D-13 | Device licence: offline verification, no hardware fingerprint leaves the device, component swaps keep the licence, a failed check never locks data, recovery or security updates | — | new (after the ADR is accepted) | Negative tests for each clause on VM-FR | Builder, CI | Commercial |

## 6. Documents (not product tests)

| Register | Obligation | Coverage | Next step | Owner | Stage |
| --- | --- | --- | --- | --- | --- |
| D-1 | Privacy notice (GDPR Art. 13) for downloads, bug reports and support | process | [Notice draft](j70-security-and-privacy-notices-draft.md) ships in the package (FR-R04) | J, owner | Preview |
| B-6 | Licensor identity and contact before a paid sale | process, counsel | Depends on owner decision D-2 | Owner | Commercial |
| C-10 | Export classification (Category 5 Part 2) | process, counsel | Classification before distribution outside the EU | J, counsel | Before export |
| F-2 | Codec patents for FR-A06 and FR-A07 | process | [Codec patent assessment](j70-media-codec-patents.md); owner decision D-17 fixes the agreed formats | Owner, J | Preview |

## 7. Owner decisions (17 December 2026)

All three were decided on 17 December 2026: the *new* checks become sub-checks of the named FR criteria (A-MAP); the R-1, R-2 and R-4 gate becomes blocking for the release image (A-GATE); R-6 records are kept in private local storage (A-R6). The original questions were:


1. Approve this mapping and decide whether the *new* checks become sub-checks of
   the named FR criteria (no new weights) or separate criteria.
2. Switch the R-1, R-2 and R-4 gate from report-only to blocking for the
   release image.
3. Choose the non-public storage location for the R-6 SBOM and build record.
