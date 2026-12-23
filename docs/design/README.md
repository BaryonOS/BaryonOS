# BaryonOS design

Design work for the BaryonOS visual identity and shell (started 13 November
2026, branch `claude/baryon-os-ui-ux-design-152adb`). Evidence levels are kept
apart: **design** (documents and boards), **simulation** (browser prototype,
labelled as such) and **native** (QEMU screenshots from the project's own
renderer). A design or simulation is never evidence of a working OS feature.

| Document | Content | Status |
|---|---|---|
| [FUTURE-VISION-2026-2051.md](FUTURE-VISION-2026-2051.md) | Shared future vision: eleven patterns, three horizons, six principles with tests, and the shared rules of behaviour | Canonical text; proves no implementation |
| [future-concepts.json](future-concepts.json) | Assessment of 97 future interaction concepts (A01 to J03) against the vision: result, reason, limit, design state and native state per concept, and six foundations that native work needs first | Assessment; no decision to build |
| [AUDIT-2026-11-13.md](AUDIT-2026-11-13.md) | Phase A audit of the current native UI with QEMU screenshots | Done |
| [BRAND.md](BRAND.md) | BaryonOS mark, variants, wordmark, how the mark informs the system | Wordmark v2 (Saira 600 at 125 % width), selected by a pre-registered AI review, not a human test (route (a) was not blind; see the [record](../verification/logotype-review-20261114/README.md)); the original raster wordmark stays the reference and reversible fallback, and v1 (Archivo) is in Git history; the project owner can redirect it |
| [NAMING-AND-IA.md](NAMING-AND-IA.md) | Naming review, recommended names, IA, vocabulary, localisation, old → new mapping | Proposal P-NAMES-1, awaiting project-owner decision |
| [RECOVERY-UX.md](RECOVERY-UX.md) | Herstelcode (recovery key) creation, unlock-failure screens and the Herstel environment for ADR-O2-RECOVERY-20261210: texts, states, accessibility, acceptance tests | U proposal; design only, not built |
| [NAS-ADMIN-SCREEN-COPY.md](NAS-ADMIN-SCREEN-COPY.md) | Copy table for the P04 box 2 NAS administration screen (LP-21): rows, status, refresh, read failures, reserved action labels | U copy, read-only screen until box 6; not built |
| [NATIVE-FEASIBILITY.md](NATIVE-FEASIBILITY.md) | Renderer capabilities, test oracles, plan for the native slice | Analysis |
| [CONCEPTS.md](CONCEPTS.md) | Three visual directions, rubric critique and selection | Orbitaal selected, v2 revision pending |
| [TYPOGRAPHY.md](TYPOGRAPHY.md) | Typeface research, measurements, specimens, selection, token specification, native assessment | Tie under the decision rule (Atkinson Hyperlegible Next 73.00, Inter 72.45 of 100); Inter selected by the lead on 14 November 2026 under the project owner's delegation, reversible. Tokens `type-1.0`. Native integration: font vendored; Inter atlas (nine records) behind the `inter-atlas` feature, off by default, host evidence only ([record](../verification/native-inter-atlas-20261114/README.md)); default build still Open Sans |
| [CURSOR-SYSTEM.md](CURSOR-SYSTEM.md) | Orbital v2 cursor system: principles with their basis, canonical geometry, native rasteriser, role inventory, hotspot invariants, app interface | Slice 1 built (default role, host tests); remaining roles, settings, app interface and native gate open (#1286) |
| DESIGN-SYSTEM.md | Tokens, components, motion, themes, accessibility | Pending |

Assets: `ui/design/brand/` (generated mark files), `ui/design/fonts/`
(OFL typefaces with [provenance](../../ui/design/fonts/FONTS.md)),
`ui/design/concepts/` (concept boards), `ui/design/typography/` (measurement
and specimen tooling).
