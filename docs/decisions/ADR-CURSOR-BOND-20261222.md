# ADR-CURSOR-BOND-20261222 — The cursor default is "Bond": two blades of the mark hold one particle

**Status:** accepted by the project owner on 22 December 2026, on pictures of the present, the 18 December and the new shapes, enlarged and at 100, 150 and 200 %, on light, dark and busy grounds. The question named the replacement of the earlier choice. This record formalises that decision. It amends items 1, 2, 3, 4 and 8 of [ADR-CURSOR-BARYON-E-20261218](ADR-CURSOR-BARYON-E-20261218.md) as stated below and adds no criterion, points or weights.

**Context:**
- ADR-CURSOR-BARYON-E-20261218 requires every role to be a configuration of the nine primitives of the mark, and nothing else. On rasterised output at 100 % its default has 41 px of ink, of which 28 % is fully covered. The present arrow has 107 px and 71 %. At the size people use, the thin bonds fall apart into grey.
- The owner asked on 22 December for a default that is recognised at once as a mouse pointer, belongs to BaryonOS, and is future-oriented without looking like science fiction.
- The drawings, measurements and comparison are design work outside this repository. They are not product evidence.

**Decision:**

1. **Default.** Two blades of the mark meet in one sharp point. Between them, in the open back, lies one particle. The geometry has four corners: (0, 0), (14.627, 13.640), (4.267, 9.813) and (0, 20) logical pixels at 100 %, with the hotspot in the first. The particle is a disc of 2.6 at (6.858, 15.773).
2. **The arrow does not change.** Every role that points with its tip, including the link role, has this same arrow. Only what stands in its open back changes. The hand shapes are not used.
3. **Grammar.** The family is still derived from the mark: blades, structural legs, particles and the clearance ring round a particle. The rule that a role uses only the nine primitives, each traceable to its place in the mark, no longer applies. A role may add a plain sign, such as a plus, a check mark or the outline of a window, when no part of the mark says the same.
4. **Fixed roles.** Text is one axis with the three particles. Something that can be moved shows four blades round a particle; held, the four close round it. Busy is the three particles on one ring. Not-allowed is a ring broken in two by a leg.
5. **Colour of the pointer.** By default light ink on the dark theme and dark ink on the light theme, each with an edge of the other. A person can choose another colour. High contrast has its own.
6. **Order of work.** The owner's visual approval required by item 8 of the earlier record is given. The next step is the existing pipeline: `ui/design/cursor/generate_cursor.py`, then `ui/graphics/src/cursor_geometry.rs`, then `ui/graphics::cursor`.

**Unchanged from ADR-CURSOR-BARYON-E-20261218:** one production direction without alternative themes; function before decoration; brand colours on the particles, separate from the semantic colours of Orbital v2; colour never the sole carrier of meaning; all interaction invariants of item 6; all adaptations of item 7, measured on rasterised output; no claim of human usability evidence. The role vocabulary, rasteriser, hotspot invariant and compositor authority of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md) also stay.

**Consequences:**
- The shapes that `generate_cursor.py` produces today stay interim until the new geometry has passed review and native checks. Then they are removed.
- The style of the rasteriser needs up to three particle colours beside ink and edge.
- Nothing native exists yet. Native screenshots remain the only acceptance evidence for the interface.

**Rollback:** revert this record and the note in ADR-CURSOR-BARYON-E-20261218. That record then applies again in full. No code, stored data or protocol depends on this record.
