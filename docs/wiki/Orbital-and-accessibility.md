# Orbital v2 and accessibility

A person moving from Files to an editor should recognise the selection, the focused control and the result of a command. [Orbital v2](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-ORBITAL-V2-DESIGN-INTEGRITY-20261217.md) covers layout, geometry, typography, icons, interaction and motion across the shell and applications. The [reference board](https://github.com/BaryonOS/BaryonOS/blob/main/ui/design/concepts/orbitaal-v2/index.html), [design system](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/DESIGN-SYSTEM.md), [type study](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/TYPOGRAPHY.md) and [token source](https://github.com/BaryonOS/BaryonOS/blob/main/ui/design/system/tokens.source.json) serve different purposes. The [integrity check](https://github.com/BaryonOS/BaryonOS/blob/main/tools/check_orbital_integrity.py) checks implementation rules. People still need to try the tasks.

## Selecting and acting

The [Baryon cursor decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-CURSOR-BARYON-E-20261218.md) derives direction E from the logo; the [Bond decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-CURSOR-BOND-20261222.md) sets its default, two blades that hold one particle. The native system still draws the interim shapes. The [cursor roles](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-CURSOR-ROLES-20261217.md) describe the meaning of the pointer, while the [brand colour decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-ORBITAL-BRAND-COLOURS-20261217.md) governs identity colours. A test must check where a click actually lands as well as which pointer appears.

Consider a keyboard user who wants to recover a document. Can the user find the selected revision, reach the recovery action, hear or read its result and return to the same context after cancelling? The [accessibility matrix](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/accessibility/ACCESSIBILITY-MATRIX.md), [recovery design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/RECOVERY-UX.md) and [accessibility statement](https://github.com/BaryonOS/BaryonOS/blob/main/ACCESSIBILITY.md) provide the checks. Zoom, high contrast, reduced motion and keyboard operation belong in the same workflow.

The [assistive broker design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/U04-ACCESSIBILITY-BROKER.md) separates reading a control's accessible information from performing an action. The [rights decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-U04-ASSIST-RIGHTS-20261209.md) names these permissions `ASSIST_READ` and `ASSIST_ACT`. Permission to announce a button cannot by itself authorise pressing it.

## What a sound confirms

[Baryon OS Sound 1.3.0](https://github.com/BaryonOS/BaryonOS/blob/main/ui/sounds/1.3.0/README.md) supplies 59 event identifiers, recordings and reproducible sources. A success sound belongs after confirmation. A muted system must convey the same outcome visually or through an accessible alternative. The [native integration notes](https://github.com/BaryonOS/BaryonOS/blob/main/ui/sounds/1.3.0/docs/NATIVE.md), [UI checklist](https://github.com/BaryonOS/BaryonOS/blob/main/ui/sounds/1.3.0/docs/UI-checklist.md) and [host checks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-sound-1-3-0.json) separate audio assets from playback in the OS.

## What requires participants?

The [usability protocol](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/U06-USABILITY-PROTOCOL.md) and [study kit](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/u06-study-kit/README.md) describe proposed measurements. The [user research decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-USER-RESEARCH-END-20261203.md) places the participant study near the end of the roadmap. A rendered screen or successful keyboard probe cannot establish how easily a new user completes the task.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
