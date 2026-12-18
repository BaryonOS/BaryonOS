# Licensing and provenance — durable handoff

[ADR-BUILDER-INTEGRATION-20261218](../../decisions/ADR-BUILDER-INTEGRATION-20261218.md)
ends the standing appointment. The Builder retains the dossier, open work
and review obligations. J denotes a scoped assignment throughout this record.

The [coordination issue #849](https://github.com/BaryonOS/BaryonOS/issues/849)
contains the newest live `HANDOFF J` comment, decisions and J's current task
state. The [roadmap](ROADMAP.md) defines J-00 through J-60 and their exit
criteria. The [handoff convention](../README.md) defines the required fields
and transfer procedure. This pointer contains no live branch or lock state.

## Mandate and boundary

The Builder is accountable for the internal legal assessment of provenance, copyright,
licences, distribution conditions and targeted patents for an identified
BaryonOS image. Every verdict uses one of the four forms in the roadmap and
distinguishes `j-observed`, `run-report`, `upstream` and `judgement`. The
project owner decides publication and distribution. R owns release packaging,
CI owns workflows, B owns security decisions, U owns public naming, and the PR
guard owns formal acceptance and the score. J makes no product change or
request to GOLF specialists while GOLF remains active.

Since 2026-12-16 the mandate also covers intellectual-property protection and
commercial readiness for a paid proprietary product (roadmap round J-70). J
prepares drafts and assessments; the owner approves any licence change,
publication, filing, payment or commercial commitment. Builder owns OS
implementation and native acceptance; CI owns infrastructure and verification.

J's write set is `docs/handoffs/J/`, `docs/legal/`, new
`docs/verification/j-*-<date>/` directories and
`docs/progress/assessments/<date>-j-*.json`. Other paths are read-only.
Defects in another owner's files are routed to that owner.

## Source-bound evidence and next work

The [J-00 record](../../legal/j00-build-identity.json) identifies the inspected
Windows QEMU test bundle. The [internal redistribution assessment](../../legal/j00-bundle-redistribution.md)
applies to that bundle and its documented scenario. J-00 does not constitute a
reproduction, a release approval, or R03 acceptance. The independent
[recheck](../../verification/j-image-2026-12-03/README.md) verified the
downloaded artifact's outer and inner hashes, all 20 package entries and seven
embedded ELF identities. The [build comparison](../../legal/j20-rebuild-comparison.json)
then built the same source twice in a second environment. Both local outputs
match each other and the recorded source fingerprint; the loader matches the
published image, while the kernel and all seven embedded ELF files differ.
The [source-location diagnosis](../../legal/j20-rebuild-path-diagnosis.json)
shows that the same pinned `desktop-init` source built in another checkout
location changes Cargo crate metadata and its loadable bytes. This is a
bounded cause of non-identity, not a complete explanation or an exact
reproduction of the published kernel. R03 remains open. The
[20-entry package map](../../legal/j20-package-files.json) reconciles every
top-level file with the exact packager route, manifest digest and selected
source commit; ten repository files, six hash-pinned Ubuntu package inputs and
the freshly generated empty volume match the packaged bytes. This is a
file-level map. The [exact OVMF parser listing](../../legal/j20-ovmf-modules.json)
identifies 126 EFI entries (103 distinct names) but reports an unparsed tail.
The [module-to-source map](../../legal/j20-ovmf-source-map.json) parses both
flash volumes, including that tail, and maps all 128 modules to 126 edk2
`.inf` files by `FILE_GUID` and the FDF without unresolved GUIDs, confirms
OpenSSL 3.0.9 in TlsDxe and matches the Ubuntu patch series by path; evaluated
build options and linked-library reconciliation remain open. Complete
linked-crate and generated-output provenance also remains open.

J-10 [F1](../../legal/j10-f1-public-qemu-apt.md) assesses the public
`ci-qemu-apt-20261111-r2` release; [F2](../../legal/j10-f2-ovmf-source.md)
traces the exact OVMF binary to the edk2 source package and OpenSSL 3.0.9;
[F3](../../legal/j10-f3-artifact-access.md) bounds artifact access. The
[Cargo candidate graph](../../legal/j10-cargo-candidates.json) identifies 55
reachable packages, including 21 registry archives verified against their
lock checksums, two vendored crates compared with upstream and 32 project
packages audited against the explicit MPL file register. These are candidate
sets and provenance checks, not a complete image-inclusion map or a licence
selection.
The [contributor-history audit](../../legal/j10-contributor-history.json)
rechecked all 302 candidate project source paths at the selected commit.
Four distinct Git author identities occur in their history; 58 paths retain
lines attributed by Git blame to identities other than the source-commit
author. These are a bounded evidence-request set, not proof of distinct legal
contributors or of their rights. Rights and copied-material review remain
open.
The [Noto material investigation](../../legal/j10-copying-noto.md) identifies
three exact raster-resource inclusions, traces their font and crate sources,
and records the OFL basis. Its J-50 dossier verdict is conditional on the
original upstream text and corrected 0.4.0 notice; other suspected material
and unmatched glyph retention remain open.
The [SeaBIOS original-text audit](../../verification/j-seabios-texts-2026-12-04/README.md)
preserves the unmodified GPL-3.0 and LGPL-3.0 texts from both pinned upstream
tarballs used in the selected image and public QEMU APT release. The texts are
byte-identical across those source versions. The selected image lacks separate
full licence files, and preserving them in J evidence does not meet the
distribution or Corresponding Source conditions. D2 remains open.
The [SeaBIOS copyright-path audit](../../verification/j-seabios-copyright-2026-12-04/README.md)
finds that the selected copyright file exactly matches both pinned Debian
source packages, but 46 of its 80 named source paths are absent as literal
paths in each upstream tree. In the selected 1.16.3 source, the LGPL version
2 ACPI DSDT and dual LGPL/CPL LZMA files have moved under `src/fw/`.
The [exact SeaBIOS rebuild audit](../../verification/j-seabios-rom-rebuild-2026-12-09/README.md)
reproduces the selected `bios-256k.bin` and `VGA.rom` byte for byte with the
toolchain recorded by Launchpad build 27035009; SeaBIOS compiles with `cc`,
which must also resolve to the pinned GCC 13. In those source-bound objects
the LZMA decoder has no symbol, section, code address or inlined instance,
with positive controls. The [LZMA assessment](../../legal/j20-seabios-lzma.md)
therefore classifies the decoder as build-only source for the distributed
SeaBIOS bytes; it stays in any SeaBIOS Corresponding Source, and the J-00
verdict and D2 are unchanged.
The [ACPI DSDT byte audit](../../verification/j-seabios-acpi-2026-12-04/README.md)
finds the exact Debian package AML once inside the selected SeaBIOS ROM at
offset 203336. The pinned source's DSL header names GNU Library GPL version
2; its original GNU text is preserved in J evidence but absent as exact bytes
from the selected ZIP. An [exact historical `iasl` rebuild](../../verification/j-seabios-acpi-rebuild-2026-12-04/README.md)
independently confirms the source transformation:
the pinned DSL yields the exact Debian package AML and selected ROM bytes.
The [component's current-image verdict](../../legal/j20-seabios-acpi-dsdt.md)
is not permitted in this scenario
because the original Library GPL v2.0 text and a recipient-facing source
route are not evidenced in the ZIP. The whole-image J-00 blockage and D2
persist; other firmware components remain unmapped.
The [Open Sans regeneration](../../verification/j-open-sans-rebuild-2026-12-04/README.md)
uses independently retrieved, hash-pinned Debian source fonts and the selected
generator. Its atlas and formatted table reproduce the selected source bytes;
the atlas occurs at the recorded offset in the published kernel. This closes
only that asset's byte-generation question, not the full image reproduction,
notice, or inclusion obligations.
The [Open Sans licence case](../../legal/j20-open-sans-license.md) preserves
the exact Debian source-bundle Apache-2.0 text and checks both TTF name tables.
The selected ZIP's licence has the same words but different formatting, and
its packaged notice points to a path absent from the ZIP. The J-50
original-text and notice-accuracy conditions therefore remain open for the
UI/release file owners; this is not a standalone Apache-2.0 legal-violation
finding.
The [targeted XChaCha20-Poly1305 patent screen](../../legal/j10-patents-xchacha.md)
compares three US/EP grant publications with the pinned keyring source. It
records technical distinctions but no clearance: NL territorial status,
complete linked-code mapping and other risky techniques remain open.
The [SPDX 2.3.1 file-level draft](../../legal/j30-spdx-file-draft.json)
validates structurally against the pinned official schema and covers all 20
package files. Its 20 `NOASSERTION` values have explicit
[dispositions](../../legal/j30-spdx-dispositions.json); linked components,
original upstream texts and distribution permission remain open.
The same document now contains [55 Cargo candidate package dispositions](../../legal/j30-spdx-component-dispositions.json),
linked through explicit `OTHER` relationships that do not assert image
inclusion. The candidate set still needs complete
shipped/build-only/outside-profile classification and D3 licence election
where applicable.
The [exact-image symbol screen](../../legal/j20-linked-symbols.json) finds
direct named symbols for 38 of the 55 candidates across the published kernel
and seven embedded ELFs. Five more namespaces occur only in another symbol's
generic type, and 12 have no named match; the stripped UEFI loader has no
symbols. These matches narrow inclusion questions but cannot prove candidate
versions or exclude inlined and stripped code.
The [twelve no-symbol candidates](../../legal/j20-no-symbol-candidates.json)
have a separate feature-bound audit. It classifies the exact rebuilt loader
root and two retained `elf-loader-core` symbols as bundled, using a
[byte-identical map-enabled rebuild](../../legal/j20-loader-map.json).
The selected kernel's inactive `block-protocol` dependency is build-only.
The [byte-attribution audit](../../verification/j-cargo-candidates-2026-12-09/README.md)
classifies the nine remaining candidates against an exact CI-path rebuild:
seven are bundled (six as inlined code, r-efi as loader constants), cfg-if is
build-only, and cpufeatures is bundled conservatively because its macro
expansion cannot be separated from the invoking crates. Line tables are
file-granular and do not cover constants or type layout.
Four further [firmware and font dispositions](../../legal/j30-spdx-non-cargo-dispositions.json)
tie exact OVMF and SeaBIOS package members and embedded Open Sans/Noto
bytes to SPDX metadata packages. Their licence conclusions remain open;
the [model-profile audit](../../legal/j20-model-profile.json) classifies the
specifically pinned Qwen2.5-0.5B-Instruct weight file outside this profile.
Other possible embedded model data remain unresolved.
The [J-40 scenario draft](../../legal/j40-distribution-scenarios.md) assigns
separate internal verdicts to public source, the exact test image and a
future supported release. The exact test image remains blocked by SeaBIOS;
public-source and future-release judgements need further facts. D2–D4 stay
with the project owner.

D1 is decided by the project owner: pause the CI upload; CI execution is
parked. The project owner decided D2–D4 on 9 December 2026
([#667](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7550151239)).
The [D2 distribution repair specification](../../legal/j20-d2-distribution-repair.md)
states what any reissue requires, and the
[D2 notice set](../../legal/j20-d2-notice-set.json) maps each firmware binary
to its hash-checked licence texts. The per-module
[OVMF licence reconciliation](../../legal/j20-ovmf-licences.json) labels the
OpenSSL 3.0.9 tree Apache-2.0. The D1 pause stays in force; the D3 per-component
election record is still open.

## Open J-50 conditions

The responsibilities below were reconciled on 17 December 2026. The former
three permanent appointments, PR guard and GOLF freeze are historical.
The Builder coordinates all open conditions and retains the independent
verification requirement.

| Condition | Owner | State and next step |
| --- | --- | --- |
| Reproduce the selected image and package hash | Builder (build route), CI (comparison), J (diagnosis) | Open. A path-independent build route and an exact kernel and package comparison are still needed (R03). |
| Close the component inventory | J; CI for the per-image SBOM | Crates closed on `main`: 53 crates in `docs/legal/j20-crate-notices.json`, checked by `tools/crate_notices.py` and shipped as `licenses/THIRD-PARTY-CRATES.txt` (#1246). The per-image SBOM (#1274) covers the loader, the kernel and r-efi. Open: fonts, firmware and model data in the SBOM (R03 item 2). |
| Decide crate licences and original-text distribution | Owner (decided) | Closed for crates: owner decision D3 (9 December 2026) elects Apache-2.0 for multi-licensed crates, never LGPL for r-efi. Original texts ship in the crate notices. |
| Resolve SeaBIOS source and licence duties | J; CI for packaging | Closed for the Windows QEMU package: it is OVMF-only and carries no SeaBIOS bytes (`docs/legal/j20-d2-distribution-repair.md`). Reopen only if SeaBIOS returns to a bundle. |
| Complete provenance, contributors and targeted patents | J | Open. AVC/AAC: five B1 claim-1 readings and the AAC list wait for the patent register texts by hand (automated access is refused); no paid counsel (owner, 17 December 2026). |
| Make three scenario decisions | J; owner for distribution choice | Open. Public source and the Public Preview follow the licensing transition and the preview terms in #1196; the supported paid release waits on the CRA conformity items, including the non-TPM update path (owner B03 decision). |
| Obtain independent full-dossier verification | A separate session or a human | Open. |
| Deliver and accept release evidence | CI (release-image gate), Builder (image) | Open. The legal sub-checks are FR sub-checks (owner decision A-MAP; #1255 to #1261 under #849). |

No distribution scenario is yet free of open legal and reproduction
conditions. Each open item has an owner and a next step above.

## Resume procedure

Read root and applicable directory `AGENTS.md`, `.agents/roles/specialist_j.md`,
the roadmap and the newest authorised `HANDOFF J` comment. Verify its claims
against the current repository branch, HEAD, status, ownership and GitHub PR
state. Work in a fresh worktree from current `origin/main`, recall the affected
paths through hosted Graphify, and preserve other specialists' work. Record a
source-bound D3 assessment for each J PR. Only the Builder may enqueue these PRs after
all review and verification conditions hold. Keep auto-merge disabled.

Each new J step records its goal, invariant, exact write set, acceptance
commands and evidence limit before editing. A source-bound assessment records
the unchanged score unless formal acceptance evidence warrants a change by
the designated acceptance authority. Keep J-00 and subsequent evidence
separately reviewable.
