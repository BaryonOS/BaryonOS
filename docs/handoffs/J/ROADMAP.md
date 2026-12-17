# Specialist J — Legal and Licensing roadmap

The first delivery is one reproducible licence and distribution package for one
identifiable BaryonOS image. It supplies evidence for the existing R03 release
criterion and EU-06 and EU-08. The route covers the package from identification
through delivery and subsequent updates.

[Issue #849](https://github.com/BaryonOS/BaryonOS/issues/849) holds the active
round, decisions and the newest `HANDOFF J` comment. The
[handoff convention](../README.md) defines the resume procedure and the fields
for live state. J maintains its own durable resume pointer in this directory.

## Scope and dependencies

The [appointment](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7390591023)
covers provenance and licences of bundled components, release notices and
source references, and evidence for European distribution decisions. The
project owner decides the form of distribution and publication. J performs
the internal legal assessment of the concrete scenario. A formal external
assessment is requested only when an applicable rule requires it or the owner
asks for one. R owns the technical release, B security decisions, U public
naming, and the PR guard formal
acceptance and score.

Each legal finding states one of four verdicts: **permitted**, **permitted once
conditions are met**, **not permitted in this scenario**, or **not yet
determinable**. It identifies the distribution scenario, jurisdiction and any
assumption about it, facts with provenance tags, the primary source and exact
provision, the application to those facts, and the smallest corrective action
or missing evidence. These are J's internal findings, not external
certification. For a concrete potentially relevant patent, record the
technique, countries, search date, claims, comparison with the actual function,
and the resulting scoped verdict.

During GOLF, J works from existing source and artefacts without requesting an
inventory, review or build from other specialists. Record missing facts in the
dossier and continue independent analysis. Product changes arising from this
work remain parked until GOLF closes.

Start with [LICENSING.md](../../../LICENSING.md), the
[project-owned file register](../../../MPL-2.0-FILES.txt), the
[third-party register](../../../THIRD-PARTY.md), component-specific notices,
[EU-06 and EU-08](../../implementation/EUROPE-AND-RELEASE.md#technical-acceptance-criteria)
and [R03](../../PROGRESS.md#r03--reproducible-release-and-maintenance).
Record the exact upstream version and original licence text. For EU questions,
record the official source, version or retrieval date, and the facts that
determine applicability.

## Rounds

### J-00 — Identify one real build

Select one existing build or candidate with a retrievable artefact. Record its
source commit, build profile and relevant options, artefact origin and image
hash. Distinguish each source-derived value from values observed in the artefact.

**Exit:** Another reader can identify exactly the same image. If no image can
be inspected, keep image verification open and start the source work in J-10.

### J-10 — Record source provenance

Record each in-scope component, its version or upstream commit, origin, licence,
local changes and evidence location. Assess provenance and usage rights for
bundled code, texts, designs and assets. For possible copying, identify the
material, source, similarity and legal basis. Cover the project-owned licence
scope, direct and transitive dependencies, vendored code and generated assets. Include
fonts, firmware, codecs and model assets where the selected profile uses them.

**Exit:** All relevant source records exist. Exceptions and unknown licences
have an explicit disposition or an open verification step.

### J-20 — Reconcile against the image

Compare the source inventory with the actual image, package manifests and
available build or link evidence. Classify each component as shipped,
build-only or outside the selected profile. Include compiled-in dependencies
and embedded assets.

**Exit:** Each shipped component maps to an evidence-backed inventory record.
An unexplained component keeps the reconciliation open. Record its location
and the specific check needed next.

### J-30 — Assemble the licence package

Produce the machine-readable inventory in the agreed SPDX format, applicable
licence texts, attribution notices and source references. Map them to the
components in the package manifest and state how R can include them. Record
ambiguous combinations and distribution conditions next to the relevant record.

**Exit:** The inventory validates against the selected schema. Each manifest
reference resolves, and the set can be reassembled from the same source and
artefact.

### J-40 — Prepare the European distribution decision

Assess public source code, a downloadable test image and a supported release as
separate scenarios. For each, record the distributor, the facts that determine
applicability, existing evidence and material open decisions. Cover licensing,
cyber resilience and support, accessibility, support-data privacy and local AI
where applicable.

**Exit:** The decision sheet identifies the chosen scenario, the evidence for
each material finding and the specific questions that need an owner decision
or legal review.

### J-50 — Independently verify and hand off the package

Have a second verifier recheck the selected image, its hash, component coverage,
licence and notice mappings, and the reproduced results. Record the commands,
exit codes, evidence locations and evidence limits. Deliver one manifest,
notice set and inclusion instruction to R, and link the evidence in issue
#849 for the PR guard.

**Exit:** All first-delivery criteria below are met. Missing evidence or a
material issue blocking the chosen distribution keeps J-50 open.

### J-60 — Maintain the delivered set

For each subsequent selected image, compare dependencies, assets, licence
terms and distribution facts against the previous record. Update affected
records and run the relevant checks on the new image.

**Exit per update:** The checked delta and its evidence link to both the
specific release and issue #849. Each supported release image receives a
current dossier; a prior image's verdict never transfers without a checked
delta.

### J-70 — Proprietary licensing and commercial readiness

Owner decision of 2026-12-16: Baryon OS becomes a paid proprietary operating
system; designated test, evaluation and Public Preview releases may be free.
J prepares the legal framework as drafts; the owner approves every licence
change, publication, filing, payment and commercial commitment.

Order of delivery, each step a separate reviewable PR:

1. [MPL transition and relicensing-authority assessment](../../legal/j70-mpl-transition-assessment.md),
   [owner decisions](../../legal/j70-owner-decisions.md),
   [legal requirements register](../../legal/j70-legal-requirements-register.md)
   and [Public Preview licence draft](../../legal/j70-public-preview-licence-draft.md).
2. [Binary-only preview assessment](../../legal/j70-binary-preview-distribution.md),
   [commercial licensing model comparison](../../legal/j70-commercial-licensing-models.md)
   and [commercial EULA draft](../../legal/j70-commercial-eula-draft.md).
   Source-available transition: #1200. [Option C](../../legal/j70-option-c-repository-split.md) (not pursued),
   [hybrid study](../../legal/j70-hybrid-private-components.md),
   [Rust dependency licence inventory](../../legal/j70-dependency-licence-inventory.md).
3. Trademark policy, contributor terms (and CLA if justified), copyright and
   attribution notice templates.
   [Name and logo use policy draft](../../legal/j70-trademark-policy-draft.md). Contributor
   terms and a CLA are not needed while D-6 pauses outside contributions.
4. Privacy notice, vulnerability disclosure policy, update and support policy,
   consumer information.
   [Vulnerability disclosure and privacy notice draft](../../legal/j70-security-and-privacy-notices-draft.md)
   (owner decisions S-1 to S-3) and [update and support policy draft](../../legal/j70-update-and-support-policy-draft.md)
   (S-4, S-5); [accessibility and export assessment](../../legal/j70-accessibility-and-export-assessment.md)
   (S-6, Q-13, Q-14); [product and consumer information template](../../legal/j70-product-information-template.md); [contributor terms draft](../../legal/j70-contributor-terms-draft.md) (D-6); [counsel review package](../../legal/j70-counsel-review-package.md) (D-12). [Legal obligations mapped to release acceptance](../../legal/j70-legal-acceptance-mapping.md) (owner decision requested). [Media codec patent assessment](../../legal/j70-media-codec-patents.md) (D-17).
5. The transition PR #1200 (`LICENSE`, `LICENSING.md`, `CONTRIBUTING.md`,
   `README.md`, SPDX lines, Token Guard metadata, ADR) awaits owner approval.

**Exit:** The section 13 release gate of the J-70 mandate holds for the first
official Public Preview: verified licensing inventory, established relicensing
authority, preserved third-party obligations, consistent licence metadata, an
approved preview licence and evaluation EULA, accurate attribution, privacy
and consumer information, and explicit owner approval. The commercial release
additionally needs an approved paid licensing framework.

## Definition of done for the first delivery

J-50 for one selected image is complete only when all eleven conditions are
demonstrated:

1. One image has a source commit, build profile and options, artefact origin
   and SHA-256. A second reader reproduces that hash.
2. Every bundled component has a version or upstream commit, origin, licence,
   local changes and evidence location. This includes direct and transitive
   Rust crates, vendored code, OVMF and SeaBIOS, fonts, assets and models. An
   unknown licence remains only with a recorded disposition.
3. Every image component maps to an inventory record, and every record is
   classified as shipped, build-only or outside the profile. No component is
   unexplained.
4. The SPDX document validates against the selected schema with exit 0. The
   licence texts are original upstream texts. Notices and source references
   agree with the manifest, and the package can be rebuilt identically.
5. Every copyleft obligation is demonstrably met or has a **not permitted in
   this scenario** verdict with the smallest corrective change. This includes
   GPL-3.0 §6 for SeaBIOS in both the Windows QEMU bundle and the public
   `ci-qemu-apt-20261111-r2` release.
6. Every suspected instance of copying is examined by material, original
   source, similarity and legal basis. Missing provenance has an evidence
   request or replacement.
7. Each concrete risky technique has a patent search recording countries,
   search date and sources. Relevant hits have a reasoned claim-to-function
   comparison, verdict and measure.
8. Public source, downloadable test image and supported release each have a
   distribution decision in one of the four verdict forms, with jurisdiction,
   primary source, provision and version or retrieval date. Owner decisions
   D2–D4 are recorded or explicitly block the affected scenario.
9. A second verifier, in another session or a human, independently checks the
   complete set. Its commands, exit codes and evidence are stored in a new
   `docs/verification/j-*-<date>/` directory.
10. R receives one manifest, one notice set and inclusion instructions. The
    evidence is linked on #849 and supplied to the PR guard for R03, EU-06 and
    EU-08. J does not change the score.
11. No blocker remains for the selected scenario. Other open points are in
    `CURRENT.md`, each with an owner and next step.

Every verdict names the scenario, facts and provenance tags, jurisdiction,
primary source and provision with version or retrieval date, one of the four
forms, and the smallest change when a condition is unmet. No compliance is
claimed without evidence. The project owner retains the publication decision.

**Ready for the project** means every supported release image has a current
dossier, no legal blocker remains for the 1.0 distribution, and the PR guard
has accepted R03, EU-06 and EU-08 on their required evidence. J-50 for one
image alone does not establish that wider state.

## Execution

Use the [shared development loop](../../../.agents/skills/development-loop/SKILL.md)
and current [handoff and merge queue rules](../README.md). Claim one bounded
result, verify it, record the evidence and checkpoint the next safe action
before picking up the next eligible round. Keep live task state on the
existing issue. This roadmap supplies scope and exit criteria for J's work.
