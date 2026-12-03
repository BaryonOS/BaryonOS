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
project owner decides the form of distribution and publication. A qualified
lawyer assesses material unresolved legal questions. R owns the technical
release, B security decisions, U public naming, and the PR guard formal
acceptance and score.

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
local changes and evidence location. Cover the project-owned licence scope,
direct and transitive dependencies, vendored code and generated assets. Include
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
specific release and issue #849.

## Definition of done for the first delivery

- The image was inspected and is identified by its source, build profile and
  image hash. Each shipped component has a recorded version, provenance,
  licence, evidence location and applicable text or source reference.
- The validated inventory, actual licence texts, notices, source references
  and package manifest agree with each other and are bound to that image.
- An independent recheck can bind the inventory and licence set to the same
  image and reproduce the relevant results.
- Material blockers for the chosen distribution scenario are resolved or
  addressed in the checked composition, with each decision and its
  authorised source recorded.
- R has usable packaging instructions, and the PR guard has the evidence
  links for the existing release criteria. The project owner retains the
  publication decision.

## Execution

Use the [shared development loop](../../../.agents/skills/development-loop/SKILL.md)
and current [handoff and merge queue rules](../README.md). Claim one bounded
result, verify it, record the evidence and checkpoint the next safe action
before picking up the next eligible round. Keep live task state on the
existing issue. This roadmap supplies scope and exit criteria for J's work.
