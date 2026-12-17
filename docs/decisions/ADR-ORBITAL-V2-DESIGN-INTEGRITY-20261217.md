# ADR-ORBITAL-V2-DESIGN-INTEGRITY-20261217 — Orbital v2 as the exclusive design system, with a permanent design integrity gate

**Status:** accepted (category A, decided by the project owner). This ADR
records the binding project-owner directive "Permanent Orbital v2 design
integrity" of 17 December 2026. It changes no score, criterion, weight or
rubric point; it adds a mandatory product-wide acceptance condition. It needs
independent review, like every ADR.

**Relationship:** it strengthens, and does not change, the Orbital v2 identity
rule in the root `AGENTS.md`, [ADR-PRODUCT-NAME-20261209](ADR-PRODUCT-NAME-20261209.md)
item 5 ("Orbitaal covers the whole system") and
[ADR-058](../DECISIONS.md#adr-058--familiar-consumer-controls-on-the-projects-own-kernel)
(familiar controls with an original visual identity). Materiaal remains the
data, history and permissions model under ADR-058; only its presentation
language is rejected here. Technical identifiers (for example
`nieuw-os-graphics`) keep their spelling under ADR-PRODUCT-NAME-20261209
item 2. [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md) remains
valid for cursor shapes.

**Context:** two presentation systems exist side by side. The Orbital v2
board (`ui/design/concepts/orbitaal-v2/index.html`) and ds-1.1
(`docs/design/DESIGN-SYSTEM.md`) are generated from
`ui/design/system/tokens.source.json`. The legacy NieuwOS/Materiaal
presentation is still compiled into the native shell: `ui/native/src/design.rs`
includes the frozen `ui/prototype/tokens.css` (Materiaal P02) at build time.
This dual architecture lets legacy presentation reappear through native
builds, fallback paths and recovered branches.

**Decision:**

1. **Exclusive design system.** Orbital v2 is the exclusive canonical visual
   and interaction design system of Baryon OS. The legacy NieuwOS/Materiaal
   presentation language is permanently rejected as a product design. It must
   not reappear through old branches, recovered work, fallback paths,
   generated assets, delegated implementations or future development. Native
   implementation does not mean legacy appearance: reusable native
   infrastructure (kernel, drivers, compositor, IPC, renderer primitives)
   stays; obsolete presentation code is replaced.
2. **One authoritative, versioned source.** The canonical source is
   `ui/design/system/tokens.source.json`, based on the approved Orbital v2
   boards and specifications, with `tools/gen_design_tokens.py` as its only
   generator (`--write` to generate, `--check` to verify; host tests in
   `tools/tests/test_design_tokens.py` keep `ui/design/system/tokens.css` and
   `ui/graphics/src/tokens.rs` in step). It defines tokens and semantic
   colours, typography, geometry and spacing, native component metrics,
   iconography and cursor parameters, material and depth hierarchy, the Blade,
   Bond, Particle and Orbit principles, motion and interaction, light, dark and
   high-contrast variants, reduced motion, accessibility and adaptive scaling.
   Whatever it does not yet cover is added there, never in a second file. All
   native consumers derive their presentation from it. No competing token set,
   duplicated component library or alternative design system is permitted.
   Existing generators and files for content that is not a token (cursor
   contours under ADR-CURSOR-ROLES-20261217, `components.css`, `icons.js`) are
   not competing token sources; they take their themable values from the
   canonical source.
3. **Migration is more than a recolour.** Component geometry, typography,
   layout, iconography, interaction patterns, motion and rendering behaviour
   move to Orbital v2. Recolouring the legacy Materiaal shell does not satisfy
   this decision.
4. **Complete legacy elimination.** Every active legacy presentation path
   (runtime code, assets, tokens, prototypes, fallback paths, build
   configuration and historical work being integrated) is identified. Its
   required functionality moves to Orbital v2, and the obsolete presentation
   code, assets, tokens and dependencies are removed after verified
   replacement. Functional behaviour, security, accessibility, ABI
   compatibility and necessary native infrastructure are preserved. Historical
   records may remain in Git history or in explicitly non-runtime archives;
   they are never selectable, compiled or distributed as an alternative
   presentation. `ui/prototype/tokens.css` stays frozen and protected and
   becomes a non-runtime historical record that no runtime crate may consume.
5. **Permanent Orbital Design Integrity Gate.** Specialist CI owns and
   enforces the gate inside the existing merge-hold and release verification:
   - `tools/check_orbital_integrity.py`, a deterministic static ratchet, runs
     as step `orbital-integrity` in the existing required job
     `ci.yml#host-quality`, so it applies to merge-hold and the merge queue;
   - its baseline `.github/orbital-integrity-baseline.json` may only shrink;
     an entry that no longer matches fails as a stale baseline, and adding an
     entry is a protected change that needs independent review;
   - release verification runs
     `tools/check_orbital_integrity.py --release-manifest <manifest>` in the
     existing release verification, against the image manifest of the built
     product (where `tools/image_sbom.py` binds the manifest to the ELF files);
   - native visual verification follows with `tools/orbital_visual_check.py`
     on the native runners, with references under
     `ui/design/orbital-references/`.

   The gate detects unauthorised design sources and token definitions, legacy
   presentation dependencies, reintroduced obsolete assets or components,
   unauthorised hard-coded presentation values, component and geometry
   deviations, incorrect theme or accessibility behaviour, native rendering
   regressions, legacy fallback presentation, and release images that contain
   obsolete presentation implementations. It uses deterministic checks where
   possible and independent visual verification where necessary, binds
   evidence to exact source revisions, configurations and release artifacts,
   and does not rely solely on colour matching, AI aesthetic scoring or static
   mockups. No existing check is weakened and no CI work is duplicated
   without need.
6. **Native visual regression.** Approved native reference renders are derived
   from the canonical design and compared against the booted product at
   representative resolutions, scaling levels and theme variants. Coverage
   includes the desktop, launcher, windows, applications, menus, dialogs,
   notifications, cursors, settings, accessibility, authentication and
   recovery, with interaction states and not only static screenshots, using
   deterministic fixtures and appropriate tolerances. Every reference update
   gets an independent protected review. A failing visual test is never
   resolved by replacing the reference with the regressed output.
7. **Future development.** Every new UI feature uses Orbital v2 from its first
   implementation. All specialists, subagents and local coding models inherit
   this requirement. Recovering old work does not authorise restoring old
   presentation code. No specialist may replace or materially redefine
   Orbital v2; a future design-system generation requires an explicit,
   owner-approved, versioned decision.
8. **Acceptance.** A product image is not accepted unless its actual native
   user experience conforms to Orbital v2. The fixed 100-point rubric is
   unchanged: design integrity is a mandatory product-wide acceptance
   condition and adds no points. Builder owns implementation and migration;
   CI owns independent verification and enforcement. Both workstreams continue
   concurrently.

**State at decision time:** the legacy runtime path
(`ui/native/src/design.rs` including `ui/prototype/tokens.css`), the gate
script, its baseline, the visual check and the reference renders do not yet
meet this decision or do not yet exist. They are open migration and
enforcement work, not accepted evidence.

**Consequences:** `docs/design/DESIGN-SYSTEM.md` and
`docs/FULL-TEST-RELEASE.md` record the single source and the acceptance
condition; the root `AGENTS.md` carries one binding line in a separate
`docs(agents):` change. No matrix row, criterion or evidence code changes.

**Rollback:** only by a new, versioned decision of the project owner.
Reverting this file does not restore the legacy presentation as a product
design.
