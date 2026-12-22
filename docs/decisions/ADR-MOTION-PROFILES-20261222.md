# ADR-MOTION-PROFILES-20261222 — Three motion profiles, and a fade of at most 140 ms in Reduced

**Status:** accepted. This is a project-owner decision of 22 December 2026, given in the project chat in two messages (19:25 and 19:28 UTC) in answer to a proposal of the UI/UX workstream. It is recorded here and applied to the design system in the same change.

**Context:** The product specification allowed "maximum 50 ms fade" under reduced motion, and the design system set every duration to 0 ms. A fade of 50 ms gives a 60 Hz display two half-shown frames, which is hardly different from no transition. `ADR-OWNER-BUILDER-20261216`, item 2, makes reduced motion the default and keeps "subtle, functional transitions"; with 0 or 50 ms the default profile had none.

**Decision:**

1. **There are three clearly different motion profiles.**
   - **Normal:** the full functional motion and animation of Orbital v2 and of the established UI/UX future vision.
   - **Reduced:** an opacity fade of at most 140 ms for what has a function.
   - **None:** every state changes at once, 0 ms.
2. **Reduced shows a change with opacity only.**
   - No spatial shift, no change of scale, no parallax, no pulsing effect and no spring.
   - No decorative animation.
   - Input never waits for a transition.
   - It follows the accessibility preference of the device.
3. **The 140 ms limit holds for the accessibility profile Reduced only.** It is no general limit on the motion of BaryonOS.
4. **All three profiles keep the same functions, the same information and the same control.**
5. **The default does not change:** reduced motion stays on by default (`ADR-OWNER-BUILDER-20261216`, item 2).

**Where it is applied:**

- `docs/implementation/PRODUCT-SPEC.md`, row `reducedMotion`.
- `docs/design/DESIGN-SYSTEM.md`, sections 12 and 21, with the acceptance conditions per profile.
- `ui/design/system/tokens.source.json`, key `motion`: `reduce_fade` and `reduce_still`. `tools/gen_design_tokens.py` writes from it the `reduce` and `none` blocks of `tokens.css` and the modules `motion_reduce` and `motion_none` of `ui/graphics/src/tokens.rs`.
- `ui/design/system/components.css`: under Reduced a rise becomes an opacity fade, a loop is removed, and every property that is not opacity (a movement, a width, a colour) takes 0 ms.
- `docs/implementation/UX-MATERIAAL-SAVE-RECOVERY.md`.

**Not changed by this record:** the native shell stores reduced motion as one on or off value (`sdk/examples/window-session`). On is Reduced and off is Normal. Storing None needs more than one bit and is work for the native settings record. No native code reads `motion_reduce` today, so no native behaviour changes with this record.

**Open work:** the owner also asked for a validation of the 140 ms fade in representative user situations. That validation with people has not been done and is not claimed here; it stays open work of the UI/UX workstream.

**Rollback:** Revert the change that carries this record. The token generator then writes the earlier blocks again: every duration 0 ms under `reduce`, and no `none` profile. No native code and no stored value depends on it. A person who wants the earlier behaviour without a revert chooses None.

**Evidence kind:** this is a decision and a change of design tokens. The token check and its unit tests ran. No native build and no test with people is claimed here.
