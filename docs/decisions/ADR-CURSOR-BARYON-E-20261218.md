# ADR-CURSOR-BARYON-E-20261218 — Direction E "Baryon" is the exclusive cursor design, built from the nine primitives of the logo

**Status:** accepted by the project owner (decisions of 17 and 18 December 2026). This record formalises those decisions; it does not decide anything the owner did not. It amends the visual geometry of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md) and keeps that ADR's role vocabulary, single rasteriser, hotspot invariant and compositor authority. It serves the existing criteria U02 and U04 and adds no criterion, points or weights.

**Amendment (22 December 2026):** items 2, 3, 4, 5 and 8 are amended by [ADR-CURSOR-BOND-20261222](ADR-CURSOR-BOND-20261222.md) (project-owner decision). That record lists what changes in each item and what stays. Items 1, 6 and 7 stay in full.

**Context:**
- Slice 1 of the cursor system (#1290) introduced compositor-owned roles, one integer rasteriser and canonical geometry in `ui/design/cursor/generate_cursor.py`. Its shapes followed conventional cursor pictograms.
- The project owner rejected the conventional arrow look of the earlier cursor proposals as game-like. The owner then commissioned a reset of the visual direction as a future interaction instrument and reviewed several families:
  - A, Confinement;
  - B, Clearance;
  - C, rejected earlier;
  - D, Field;
  - E, Baryon, derived from the official mark.
- The owner chose E on 17 December 2026 and specified its construction on 18 December 2026.

**Decision:**

1. **Exclusive direction.**
   - E "Baryon" is the only production cursor direction.
   - A, B, C and D are discontinued. Their useful design insights may be kept as notes, but not as alternative themes, user options or legacy fallbacks.
   - The direction is approved; the execution is not yet final.
2. **Baryon Geometric Grammar.**
   - The cursor family is built from the nine geometric primitives of the canonical full-colour mark (`ui/design/brand/generate_mark.py`, `mark-primary.svg`):
     - three blades;
     - three structural legs, which are the sides of the bond triangle whose corners the clearance rings carve away;
     - three particles: red, green and blue.
   - Every primitive starts from its geometry, proportions, angles, material and colour in the mark, all derived from one circumradius as `generate_mark.py` defines. A role changes a primitive only through the transforms listed in item 3, so its identity stays recognisable.
   - The grammar is an extension of Orbital v2, not a separate design system.
3. **Generative, not pictograms.**
   - Each role is a configuration of the nine primitives, which keep a persistent identity.
   - A primitive may translate, rotate, scale, extend or contract, reorient, connect or disconnect, merge visually, or be temporarily hidden.
   - A role need not show all nine primitives, but it uses no shape that is not one of them.
   - Rotating the whole static mark is not a role design.
4. **Function before decoration.**
   - Role meaning is carried by structure and motion: default is a precise directional instrument; text is a vertical axis with the three particles at top, centre and bottom.
   - Particles are functional components, not ornaments.
   - Busy and loading is a signature choreography of the particles around the structure (rotation, binding, convergence, structural transformation), not a generic spinner. It remains recognisable after any finite animation ends.
   - Not-allowed is a structural transformation, never colour alone.
5. **Brand colours.**
   - The mark's node colours and silver material are integral to E and are not desaturated for minimalism. Each particle keeps its own brand colour through transformations wherever accessibility permits.
   - Brand identity colours are distinct from Orbital v2 semantic colours: the cursor's colours must not imply a storage place, network activity or system status.
   - Colour is never the sole carrier of meaning.
6. **Interaction invariants.** These are in addition to the ADR-CURSOR-ROLES hotspot invariant:
   - the hotspot is stable and precise through every transformation;
   - no animation delays input, obscures targets or reduces precision;
   - there is no continuous motion during ordinary pointing.
7. **Adaptations.** Each adaptation is measured on rasterised output across the supported cursor scale range, not only on enlarged illustrations:
   - light, dark and high-contrast variants;
   - colour-perception adaptations;
   - reduced motion;
   - independent cursor scaling;
   - different backgrounds.
8. **Order of work.**
   - Refine E in the design harness until the whole family is consistent.
   - Obtain the project owner's final visual approval.
   - Only then implement E natively in the existing pipeline: `generate_cursor.py`, then `cursor_geometry.rs`, then `ui/graphics::cursor`.
   - Verify it independently and run regression tests.
   - Document the grammar in the canonical design system and add its requirements to the Orbital Design Integrity Gate.
   - Remove the replaced cursor geometry.

**Consequences:**
- The cursor shapes generated today by `ui/design/cursor/generate_cursor.py` are interim. They are replaced by E once it passes the owner's final visual approval, and then removed; they are not kept as a fallback.
- Infrastructure that does not fix a visual shape remains valid:
  - roles;
  - app role requests (#1297);
  - pointer size, contrast and visibility settings (#1300);
  - the rasteriser and compositor authority.
- The work-in-progress design record is `ui/design/concepts/baryon-e/`. It is not product code, it is not shipped, and it is not visual acceptance evidence. Native screenshots compared against the approved design remain the only UI acceptance evidence.
- No human usability validation exists. None may be claimed without actual human evidence.

**Rollback:** revert this record. The cursor direction then returns to the open state of ADR-CURSOR-ROLES-20261217 and needs a new owner decision. No code, stored data or protocol depends on this record.
