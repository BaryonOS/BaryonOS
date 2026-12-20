# Desktop and Files

The [desktop design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/DESKTOP-SHELL.md) starts with a familiar sign-in, taskbar, windows, menus, search and keyboard shortcuts. **Files** is the place to find a document. **Projects** is an optional way to organise related work inside Files. Opening a document does not require setting up a project. The [naming decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/FILES-AND-PROJECTS-NAMING.md) explains how these terms relate to the older [Material model](https://github.com/BaryonOS/BaryonOS/wiki/Material).

## A document has more than a name

Suppose two documents have similar names. A reliable check follows the selected document through to its contents.

1. Find the document in Files. Check its location, full suffix and selected revision. A suffix is a hint about the file, never permission to execute it.
2. Open it from the detail pane. Check that the editor shows the same document as the search route.
3. Inspect History, including the keyboard route with **Alt+H**. Verify the revision and the body together. A matching title alone could identify the wrong copy.
4. Save a change, close the editor and reopen the confirmed revision. If another writer has changed the source, the [save and recovery design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/UX-MATERIAAL-SAVE-RECOVERY.md) calls for a visible choice that preserves the user's work.

The [native Files check](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-files-details.json) followed two named documents across disposable-disk boots and compared the detail, search and history routes. The [U03 report](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/u03-acceptance-20261216/U03-ACCEPTANCE.md) defines the broader evidence for opening, editing and saving. These results concern the tested document path. The default [BYUF format](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) has a separate integration requirement.

## Which control opens?

In the [Orbit check](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-orbit-power.json), choosing Power opened the session controls. It granted no direct authority to shut down. Escape returned to the unsaved text. Selecting the clock opened the same notifications as **Alt+N**. These observations apply to the tested packaged VM.

## What survives a restart?

The [settings test](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-19-builder-settings-restart-product.json) checked the Light appearance and reduced motion after a cold restart. [Later desktop checks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-native-desktop.json) covered window controls, Calculator, Files and contrast. The [Calculator contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/NATIVE-CALCULATOR.md) defines the supported operations. Retaining a preference across boot and keeping it isolated between authenticated users require different tests. See [profiles and users](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PROFILES-AND-USERS.md) and the [integration notes](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md).

For the intended first session, see the [installer design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/product/new-os-installer-spec.md), [onboarding design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/product/new-os-onboarding-spec.md) and [interaction principles](https://github.com/BaryonOS/BaryonOS/blob/main/docs/product/interaction-principles.md). These specifications describe the target experience.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
