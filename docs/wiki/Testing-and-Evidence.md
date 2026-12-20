# Testing and Evidence

Evidence answers a particular question for a particular source version and environment. The [test strategy](https://github.com/BaryonOS/BaryonOS/blob/main/docs/TEST-STRATEGY.md) defines the layers and their limits.

| Evidence | What it can establish | Boundary |
|---|---|---|
| Host tests | Behavior of tested libraries, tools or prototypes on the development OS | Does not establish execution under the project kernel |
| Build checks | That the selected sources compile under the selected configuration | Does not establish runtime behavior |
| QEMU tests | Native guest behavior in the recorded virtual configuration | Does not establish physical-device support |
| Physical hardware tests | Behavior on the exact tested hardware and configuration | Does not generalize to all PCs |
| Human review | Findings within a stated review scope | Is distinct from automated tests or AI review |

The [verification directory](https://github.com/BaryonOS/BaryonOS/tree/main/docs/verification) holds version-bound results, logs and acceptance reports. The [release contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md) specifies required evidence; [PROGRESS](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) explains when a criterion counts. A plan, simulation, successful compilation or another AI's review must retain its own label. No test totals or pass/fail register are maintained in this wiki.

## Read a claim backwards

For a claim such as “the document survived a restart”, identify the document, the expected revision and the body that was compared after boot. Then check the image, profile, source commit and whether the same volume was reopened. The [Files assessment](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-files-details.json) illustrates the distinction between checks in a packaged VM and checks on the host.

A [CI run](https://github.com/BaryonOS/BaryonOS/actions) may combine a host check, a smoke test and gates selected for the changed files. Read the [CI contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CI-CONTRACT.md), [evidence guide](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CI-EVIDENCE.md) and [active workflows](https://github.com/BaryonOS/BaryonOS/tree/main/.github/workflows) to see which jobs actually ran. A skipped job supplies no observation. A test-only service and the ordinary product image can provide different evidence.

A reproducibility check must compare the artefacts that would actually be delivered. The [current integration handoff](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) distinguishes the complete boot disk from its EFI payload and the separate writable volume. A [physical test plan](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PHYSICAL-TEST-PACKAGE.md) or [participant protocol](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/U06-USABILITY-PROTOCOL.md) records intended work until a corresponding result exists.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Canonical project status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)
