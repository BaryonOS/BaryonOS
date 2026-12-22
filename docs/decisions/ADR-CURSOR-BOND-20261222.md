# ADR-CURSOR-BOND-20261222 — The cursor default is "Bond": two blades of the mark hold one particle

**Status:** accepted by the project owner on 22 December 2026, on pictures of six roles (default, link, text, held, busy and not-allowed) beside the present shapes, and of four candidates for the default. The pictures were enlarged and at 100, 150 and 200 %, on light, dark and busy grounds. The question named the replacement of the earlier choice. This record formalises that decision. It amends items 2, 3, 4, 5 and 8 of [ADR-CURSOR-BARYON-E-20261218](ADR-CURSOR-BARYON-E-20261218.md) as stated below and adds no criterion, points or weights.

**Context:**
- ADR-CURSOR-BARYON-E-20261218 requires every role to be a configuration of the nine primitives of the mark, and nothing else. At the size people use, the thin bonds of its default fall apart into grey.
- Design measurements at 100 %, taken from the coverage of each pixel in a rasterised drawing: the 18 December default has 41 px of ink (the sum of the coverage) and 28 % of its touched pixels are at least 95 % covered. The present arrow has 107 px and 71 %, the new default 108 px and 59 %. The drawings and measurements are design work outside this repository. They are not product evidence.
- The owner asked on 22 December for a default that is recognised at once as a mouse pointer, belongs to BaryonOS, and is future-oriented without looking like science fiction.

**Decision:**

1. **Default (item 4).** Two blades of the mark meet in one sharp point. Between them, in the open back, lies one particle. The outline has four corners: (0, 0), (14.627, 13.640), (4.267, 9.813) and (0, 20) logical pixels at 100 %, with the hotspot in the first. The particle is a disc with a radius of 2.6 logical pixels and its centre at (6.858, 15.773).
2. **The arrow does not change (item 4).** Every role that points with its tip, including the link role, has this same arrow. Only what stands in its open back changes. The hand shapes are not used.
3. **Grammar (items 2 and 3).** The family is still derived from the mark: blades, structural legs, particles and the clearance ring round a particle. The rule that a role uses only the nine primitives, each traceable to its place in the mark, no longer applies. A role may add a plain sign, such as a plus, a check mark or the outline of a window, when no part of the mark says the same. Rotating the whole static mark is still not a role design, and the grammar is still an extension of Orbital v2.
4. **Other roles that were shown (item 4).** Text is one axis with the three particles. Something that is held shows four blades closed round a particle. Busy is the three particles on one ring; this replaces the choreography around the structure. Not-allowed is a ring broken in two by a leg.
5. **Material (item 5).** The blades and legs are plain ink with a contrasting edge, dark on light and light on dark, as in the pictures. The silver material of the mark is no longer used in the cursor. Which ink is the default, and whether a person can choose it, is not decided here.
6. **Approval (item 8).** The owner's visual approval covers the direction and the six roles that were shown. The other roles follow the same grammar and still need to be shown to the owner before they become final.

**Unchanged from ADR-CURSOR-BARYON-E-20261218:**
- item 1: one production direction, without alternative themes, user options or legacy fallbacks;
- item 4: function before decoration, busy stays recognisable after any finite animation ends, and not-allowed is never colour alone;
- item 5: the particles keep the brand colours, separate from the semantic colours of Orbital v2, and colour is never the sole carrier of meaning;
- items 6 and 7 in full, including reduced motion and measurement on rasterised output;
- item 8: the pipeline `ui/design/cursor/generate_cursor.py`, then `ui/graphics/src/cursor_geometry.rs`, then `ui/graphics::cursor`; independent verification and regression tests; the grammar in the canonical design system and its requirements in the Orbital Design Integrity Gate; removal of the replaced geometry;
- no claim of human usability evidence.

The role vocabulary, rasteriser, hotspot invariant and compositor authority of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md) also stay.

**Consequences:**
- The shapes that `generate_cursor.py` produces today stay interim until the new geometry has passed review and native checks. Then they are removed.
- The style of the rasteriser needs up to three particle colours beside ink and edge.
- Nothing of Bond is implemented natively yet. Native screenshots remain the only acceptance evidence for the interface.

**Rollback:** revert this record and the note in ADR-CURSOR-BARYON-E-20261218. That record then applies again in full. No code, stored data or protocol depends on this record.
