# Orbital v2 cursor system

Status: **slices 1 and 2 built** except the drag-count badge (42 static roles, section 3); decision record [ADR-CURSOR-ROLES-20261217](../decisions/ADR-CURSOR-ROLES-20261217.md) (canonical geometry, native rasteriser, default role in every native renderer). Tracking issue: #1286. Criteria served: U02 (pointer use) and U04 (scaling and contrast). This document is the spec and the reference inventory. Evidence levels follow [README.md](README.md): this document is design; host tests are host evidence; only QEMU screenshots of the product image are native evidence.

## 1. Principles and their basis

Each principle is labelled by the kind of support it has:

- **E** (empirical): what the cited study reports, limited to its abstract as read.
- **C** (convention): established practice across desktop platforms, including web content.
- **A** (Orbital aesthetics): a project choice.

| # | Principle | Basis |
|---|---|---|
| P1 | The default cursor is a recognisable left-leaning arrow whose tip is the hotspot. No brand mark is used as the pointer. | C; ADR-058 (familiar desktop conventions). |
| P2 | The hotspot lands on exactly one physical pixel at every scale, and no ink of the default arrow lies left of or above it (only the light halo may extend there). | Pointing precision is modelled as movement to a target of finite width (Fitts 1954, doi:10.1037/h0055392; MacKenzie 1992, doi:10.1207/s15327051hci0701_3). An offset hotspot shifts every target. **E** for the model; the pixel rule is **C**. |
| P3 | Arrow orientation is kept conventional. | Phillips, Meehan and Triggs 2003 (doi:10.1207/s15327590ijhc1503_04) report that arrow direction interacted with movement direction under moderate precision. This is a reason not to rotate the default arrow for style. **E** (12 participants; abstract only). |
| P4 | Two tones, a dark ink and a light halo, so that at least one edge reaches 3:1 against any background. Colour is never the only cue: roles differ by shape. | WCAG 2.2 SC 1.4.11 and 1.4.1 as guidance; EAA Annex I Section I point 2 (c), (f) for the OS as a whole (section 6). Tested in `ui/graphics/src/cursor.rs` against every grey and primary ramp. |
| P5 | Size scales by a fixed-point factor (50 % to 800 %), independent of display scale, for large and extra-large settings. | Low-vision needs in [ACCESSIBILITY-MATRIX.md](accessibility/ACCESSIBILITY-MATRIX.md); **C**. |
| P6 | Pointer assistance (area cursors, gain reduction) is a separate input-service feature. It is not a cursor shape. | Worden et al. 1997 (doi:10.1145/258549.258724), Grossman and Balakrishnan 2005 (doi:10.1145/1054972.1055012) and Chapuis et al. 2009 (doi:10.1145/1518701.1518911) report faster acquisition with area-based cursors. **E**, abstracts only; graded *limited* in the matrix row "pointer-assist". |
| P7 | Animation only where it communicates state (busy, background progress), and none under reduced motion. | WCAG 2.2 SC 2.3.3 and 2.2.2 as guidance; EAA Annex I Section I point 2 (j) for photosensitivity; **A** for the restraint. |
| P8 | The compositor owns the cursor. Apps request a semantic role from a bounded set, never a bitmap. System and security roles cannot be set by apps. | Security Floor (anti-impersonation of system prompts); **A**. |

## 2. Assets and rendering

- **Canonical source.** `ui/design/cursor/generate_cursor.py` defines every role as one or more closed contours in 1/16 logical pixel units, plus one halo width.
  - Contours fill by nonzero winding: overlapping contours join, and a hole (such as the inside of the not-allowed ring) runs the other way.
  - Each role has a hotspot class. A *tip* role (the arrows) has its hotspot at the origin. A *centre* role (I-beam, resize, move and similar) is symmetric about its origin, which the rasteriser places on the centre of the hotspot pixel after scaling, so the shape stays centred at every scale.
  - Odd stroke widths put the straight edges of centre roles on pixel boundaries at 100 %. It emits `ui/graphics/src/cursor_geometry.rs`; `--check` fails if the generated file is stale; `tools/tests/test_cursor_geometry.py` runs it in host-quality. No SVG, image file or browser runtime is involved.
- **Rasteriser.** `ui/graphics/src/cursor.rs` uses integer arithmetic only.
  - 4×4 supersampled coverage: even-odd inside test for the ink; exact segment distance for the halo.
  - Only pixels inside the caller's clip (a 16×16 render tile) are computed, so a large cursor costs each tile only its own share.
  - A tip role's tip sits on the top-left corner of the hotspot pixel, so the tip covers at least a quarter of that pixel (coverage ≥ 64/255) and no ink lies left of or above it. Arithmetic runs in 1/64 px, which keeps every product inside i64 at the largest scale.
  - The scale is clamped to 128..2048 (50 %..800 %), which bounds the painted area of every role to at most 200×200 pixels and the work per frame.
- **Bounds.** `cursor::bounds(role, scale, hotspot)` returns a conservative damage rectangle: it holds every pixel the cursor can cover, halo included, with at most two pixels of margin per side. The window-session compositor uses it as `pointer_bounds`, so large cursors are not clipped.
- **Draw sites.**
  - `sdk/examples/window-session/src/scene.rs` (`pointer_foreground`): Orbital ink `#172a3a`, white halo.
  - `ui/native/src/render.rs` (both former 14-pixel wedges): theme text ink with surface halo, so dark and high-contrast themes keep a two-tone cursor.
  - The legacy line and wedge artwork is removed.
- **Hardware cursor plane: NOT IMPLEMENTED.** QEMU `-device VGA` exposes no cursor plane, so the cursor is always composited in software. A plane path requires a verified device and a fallback test.
- **Overhead measurement:** open (slice 6).

## 3. Role inventory

Columns:

- **CSS** gives the CSS UI 4 keyword (W3C WD 20 January 2026); it is a cross-check only, since there is no web runtime.
- **Hotspot** is in role geometry.
- **Fallback** is the role drawn while this one is not built.
- **Status** is *built* (geometry, rasteriser and host tests) or *open*. A built role is drawn by the compositor only once slice 3 lets it choose roles; today every draw site uses `default`.

| Role | Meaning | CSS | Hotspot | Fallback | Status |
|---|---|---|---|---|---|
| default | General pointing | default, auto | arrow tip | none | **built** |
| context-menu | Item has a context menu | context-menu | arrow tip | default | **built**, menu badge |
| help | Help is available | help | arrow tip | default | **built**, question mark beside the arrow |
| link | Activates a link or control | pointer | fingertip (centre class) | default | **built** |
| text | Text insertion | text | I-beam centre | default | **built** |
| vertical-text | Vertical text insertion | vertical-text | beam centre | text | **built** |
| cell | Cell selection | cell | centre | crosshair | **built** |
| crosshair | Precise selection | crosshair | centre | default | **built** |
| busy | The foreground app is not accepting input | wait | centre (no position meaning) | default | **built** as a static open ring; animation open (slice 5), static under reduced motion |
| background-progress | Working, but input is still accepted | progress | arrow tip | default | **built** as the arrow with a static ring badge; animation open (slice 5) |
| not-allowed | Action not available | not-allowed | centre | default | **built** |
| resize-n, -s, -e, -w | Resize one edge | n-, s-, e-, w-resize | centre | resize pair | **built** as the pair (Windows and common Linux themes) |
| resize-ne, -nw, -se, -sw | Resize a corner | ne-, nw-, se-, sw-resize | centre | diagonal pair | **built** as the pair |
| resize-ns, -ew, -nesw, -nwse | Bidirectional resize | ns-, ew-, nesw-, nwse-resize | centre | default | **built** |
| resize-column, -row | Column or row splitter | col-, row-resize | centre | resize-ew / -ns | **built** |
| move | Move an object | move | centre | default | **built** |
| all-scroll | Pan in any direction | all-scroll | centre | move | **built** |
| grab | Object can be grabbed | grab | palm centre | move | **built** |
| grabbing | Object is being dragged | grabbing | palm centre | move | **built** |
| drag-copy | Drop copies | copy | arrow tip | default | **built**, plus badge (shape, not colour) |
| drag-link | Drop creates a link | alias | arrow tip | default | **built**, diagonal-arrow badge |
| drag-move | Drop moves | (move) | arrow tip | default | **built**, right-arrow badge |
| drag-invalid / no-drop | Drop not possible here | no-drop | arrow tip | not-allowed | **built**, not-allowed badge |
| drag-multiple | Several items carried | (none) | arrow tip | the drag role | open: the count badge needs the count from the drag source (slice 3) |
| drag-cancel | Drop will cancel | (none) | arrow tip | not-allowed | **built**, cross badge |
| zoom-in, zoom-out | Zoom | zoom-in, zoom-out | lens centre | crosshair | **built** |
| rotate | Rotate an object | (none) | centre | move | **built** |
| pan | Pan a canvas | (all-scroll) | centre | all-scroll | **built** as all-scroll (no separate shape) |
| draw, pen, brush | Freehand input | (none) | nib point (centre class) | crosshair | **built** as one pen shape |
| eraser | Erase | (none) | eraser centre | crosshair | **built** |
| eyedropper | Pick a colour | (none) | dropper tip (centre class) | crosshair | **built** |
| selection | Marquee selection | (crosshair) | centre | crosshair | **built** as crosshair (no separate shape) |
| autoscroll-* | Middle-button autoscroll origin and direction | (none) | centre | all-scroll | **built**: the origin and eight directions |
| none | Hidden (for example, video playback) | none | n/a | n/a | **built** as `hidden` (draws nothing); an app may request it (ADR-CURSOR-APP-ROLE item 8), but the pointer stays visible with Keep pointer visible enabled, outside the app's own body and over system UI |

**Accessibility variants.** These apply to every role. Slice 4a built the first three items below. The rest are open (slice 4b):

- large and extra-large sizes, through the scale factor: **built**, 2x and 3x the display scale (settings schema 3), set on the Accessibility settings page;
- high contrast, as inverted tones: **built**, white ink with a black halo under the high-contrast theme;
- keep pointer visible: **built** (settings schema 3); while it is on, an app's `hidden` draws `default` (ADR-CURSOR-APP-ROLE-20261217 item 8); set on the Accessibility settings page;
- user-configured ink and halo colours, with the 3:1 rule enforced;
- left-handed, mirroring only roles whose meaning is handedness-neutral;
- location assist, a brief ring on demand that respects reduced motion;
- stylus, with the hotspot unchanged.

Settings are persisted in `settings-core` as a new schema version. Live changes use the display reconfiguration event (owner decision option B, 17 December 2026), with no restart.

## 4. Hotspot invariants (tested)

`ui/graphics/src/cursor.rs` tests every built role at scales 50, 100, 125, 150, 200, 250, 400 and 800 % and at negative and positive positions:

- tip roles (the arrow and every arrow with a badge): the hotspot pixel carries at least a quarter of ink, and no ink lies left of or above the hotspot (the halo may);
- centre roles: symmetric ones reach equally far on each side of the hotspot pixel, give or take one pixel of rounding; every centre role with a solid point there (including the fingertip, the pen nib, the dropper tip, the hands and the lens) carries ink on the hotspot pixel. The pointing hand, pen and dropper are centre class because a rounded or diagonal point cannot sit on a pixel corner at every scale;
- the geometry table follows the role order, and `hidden` draws nothing;
- the I-beam stem and the crosshair lines cover exactly one pixel column at 100 %;
- holes stay empty and overlapping contours stay solid (not-allowed, move). Hole edges sit one halo width from any sign inside them (the zoom lens), so the halo fills them evenly at every scale;
- every painted pixel lies inside `bounds`, which stays within 200×200 pixels at the largest scale;
- tiled rendering reproduces the whole cursor;
- the default arrow's body is solid at 100 % and 200 %, and every role's size follows the scale.

Per-monitor scaling and multi-monitor are open, pending multi-output compositor support. The rule they must meet is fixed here: the hotspot stays on the pointer's physical pixel on the output that contains it.

Design rule, not yet tested: hole edges sit one halo width from any sign inside them (the zoom lens), so the halo fills them evenly at every scale. No test checks the halo inside the zoom holes.

## 5. App interface (accepted, slice 3)

The design is in [ADR-CURSOR-APP-ROLE-20261217](../decisions/ADR-CURSOR-APP-ROLE-20261217.md), accepted with amendments by the project owner on 17 December 2026. In short:

- one SUR1 `Cursor` operation (7) carries a role code from a fixed wire-code table; unknown codes become `default`;
- no app-supplied bitmaps, hotspots, sizes or capabilities, and accessibility settings stay with the compositor;
- the role is drawn only while its surface is the pointer recipient, and covers, overlays, chrome and compositor drags always get the compositor's role;
- `busy` and `background-progress` stay compositor-owned;
- the compositor's own roles are `grabbing` while a window is moved by its title bar, `text` over a text field of the shell, `background-progress` while a sign-in is checked (Restart and Shut down still work then), and `busy` while the desktop is prepared and over an app that took none of its waiting input for a second; everything else of the compositor is `default`. The pointer never changes over a key of the on-screen keyboard;
- `hidden` is accepted on the wire but drawn as `default` while Keep pointer visible is enabled. Otherwise it applies only inside the recipient's body and never survives leaving the body, an overlay, a cover, the switcher, the lock screen, a focus change or the end of a capture;
- the operation is an explicit peer-profile opt-in with request–reply back-pressure.

## 6. Open questions and limits

- **Legal basis.** Specialist J, 17 December 2026: an AI legal assessment, not qualified counsel. Two sources, kept apart:
  - **From `docs/legal/j70-accessibility-and-export-assessment.md` A.1–A.3** (register row C-9): the EAA (Directive (EU) 2019/882) applies to the operating system as a whole (A.1). Annex I Section I point 2 (c) and (f), flexible magnification, brightness and contrast, and (j), photosensitive seizures, are open gaps (A.2). The size and contrast settings in section 3 are this design's contribution to the (c)/(f) gap, and the animation rules (P7) must respect (j). Which harmonised standard gives a presumption of conformity is still to be verified (A.1). Counsel question Q-13, whether a free Public Preview is placed on the market, stays open (A.3).
  - **From J's cursor-specific classification of 17 December 2026**, which is not yet recorded in a J-owned document. The EAA prescribes no cursor metrics. **EN 301 549 v3.2.1 clause 11** is guidance: clause 11.1.4.11 is the design target for the default pointer's contrast, and clause 11.5.2 touches the cursor only through the U04 broker (pointer position and role changes). **WCAG 2.2** is guidance, applied by analogy (WCAG2ICT):
    - SC 1.4.11 covers the pointer outline and contrast setting.
    - SC 2.5.8 covers hit targets and hotspot design, not pointer size.
    - SC 2.3.3 (AAA) covers busy and progress animation, together with the reduced-motion default.
  - **Not checked by J:** the current Official Journal list of EAA harmonised standards, and the Dutch implementing act.
- **Evidence limits:**
  - no human or physical-hardware validation;
  - the HCI citations are limited to their abstracts;
  - QEMU screenshots are emulation, not physical evidence.
