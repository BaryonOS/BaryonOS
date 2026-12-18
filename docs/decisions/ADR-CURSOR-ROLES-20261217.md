# ADR-CURSOR-ROLES-20261217 — Compositor-owned semantic cursor roles from one canonical geometry

**Status:** proposed. Implements the project owner's directive of 17 December 2026 for an evidence-based Orbital v2 cursor system (#1286). It serves the existing criteria U02 and U04 and adds no criterion. It needs independent review, like every ADR.

**Context:** before this decision, two native renderers each drew their own pointer:
- `ui/native` drew a 14-pixel wedge.
- The window-session compositor drew a line-and-wedge shape with a hard-coded damage rectangle.

Neither had a hotspot rule, a contrast rule, size settings or a role vocabulary.

**Decision:**

1. **Shape is data.** Every cursor role is one or more closed contours in 1/16 logical pixel units, filled by nonzero winding (a hole runs the other way), with a hotspot class: *tip* (the hotspot pixel's top-left corner is the origin) or *centre* (the origin is the hotspot pixel's centre). It is defined once in `ui/design/cursor/generate_cursor.py` and generated into `ui/graphics/src/cursor_geometry.rs`. `--check`, run by `tools/tests/test_cursor_geometry.py` in host-quality, keeps the two in step. No SVG, image asset or browser runtime is involved.
2. **One rasteriser.** `ui/graphics::cursor` rasterises with integer arithmetic only. It uses supersampled coverage, draws a two-tone ink and halo, and clips to the caller's tile. Every native draw site calls it. `cursor::bounds` is the only source of the cursor's damage rectangle: a conservative rectangle that holds every pixel the cursor can cover, including the halo, which a host test checks by rasterising a wider window.
3. **Hotspot invariant.** At every supported scale (fixed-point 128..2048, so 50 %–800 %), a tip role's tip lies on the top-left corner of the hotspot pixel, that pixel carries at least 64/255 ink coverage, and no ink of the arrow lies left of or above it (only the halo may extend there); a centre role reaches equally far on each side of the hotspot pixel, within one pixel of rounding. Host tests enforce this.
4. **Compositor authority.**
   - Apps may later request a role from a bounded enum. Unknown values become `default`, and apps never supply bitmaps.
   - System and security roles (busy over system UI, `none` over system UI, cursors on trusted surfaces) are set only by the compositor.
   - The app interface widens an app-to-compositor boundary, so it needs its own ADR and negative tests before implementation.
5. **Software cursor.** The cursor is composited in software. A hardware cursor plane is used only on a device where it is verified, with this path as fallback. None is verified today: QEMU `-device VGA` has no cursor plane.

The role inventory, the basis for each principle and the evidence limits are in [`../design/CURSOR-SYSTEM.md`](../design/CURSOR-SYSTEM.md).

**Consequences:**
- Size, contrast and role settings change one renderer, not every app.
- The legacy pointer artwork is removed.
- Per-tile clipping keeps the cost of a large cursor bounded to the tile being rendered.
- Legal basis (Specialist J, 17 December 2026; an AI legal assessment, not qualified counsel): the EAA applies to the OS as a whole, and Annex I Section I point 2 (c), (f) and (j) are open gaps (j70 A.1–A.2). Counsel question Q-13 stays open (j70 A.3). J's cursor-specific classification, not yet in a J-owned document, adds that the EAA prescribes no cursor metrics and that EN 301 549 v3.2.1 clause 11 and WCAG 2.2 are guidance. See CURSOR-SYSTEM.md §6.

**Rollback:** revert the PR that introduces `ui/graphics::cursor`; both renderers return to their previous inline pointer drawing. No stored data or protocol depends on it yet.

**Amendment (18 December 2026):** the visual geometry of the roles is superseded by [ADR-CURSOR-BARYON-E-20261218](ADR-CURSOR-BARYON-E-20261218.md) (project-owner decisions of 17 and 18 December 2026). The role vocabulary, single rasteriser, hotspot invariant and compositor authority above are unchanged.
