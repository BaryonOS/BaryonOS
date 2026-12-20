# Release and acceptance

A successful boot answers one question. A daily-use release must also keep a person's work usable through failures, upgrades and recovery. The [release matrix](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#acceptatiematrix) sets the outcomes. The [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) records weighted acceptance. [Project state](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) records work at particular revisions. A milestone, a merged change and a passed criterion have different meanings.

## Which build was tested?

The [profile definitions](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#profielen-grenzen-en-bewijs) distinguish **VM-B0**, a small regression profile, from **VM-FR**, the integrated functional target. **VM-AI** adds a declared model and resource budget. Record whether a service ran in the ordinary image or a dedicated test configuration. [Temporary limits on a candidate](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#c6-temporary-limits) cannot reduce the final requirements.

The [release scope](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-SCOPE-20261203.md) covers a native desktop and a managed, signed suite. It also covers communication, migration, assistive technology, recovery, supported peripherals and the native browser. Broader third-party installation, managed deployment and developer compatibility have distinct profiles. Check the original scope before treating any one professional function as mandatory on every machine.

## Seven checks that cross component boundaries

| Required outcome | What an observer should check |
|---|---|
| Application rights | Stop an app. Inspect and revoke its grant, then reopen it and test the denied action. |
| Hardware support | Match the exact device and OS version to tested functions and visible limitations. |
| Patch delivery | Trace a synthetic report to a verified fix running in the affected build. |
| Document fidelity | Exchange a document and check content, layout, formulas and accessible structure. |
| Upgrade and restore | Reopen data across successive upgrades and recover it independently. |
| Migration and undo | Undo one import while preserving edits made afterwards. |
| Website passkeys | Manage a site's credential independently of the OS sign-in. |

The [seven work packages](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#release-tasks-20261220) map to existing rows. The [acceptance decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-ACCEPTANCE-20261220.md) describes failure cases and evidence. See [product cases](https://github.com/BaryonOS/BaryonOS/wiki/Product-tasks) and [application workflows](https://github.com/BaryonOS/BaryonOS/wiki/Professional-applications) for the detailed tasks.

## What remains to be demonstrated?

For any row, distinguish missing implementation, integration and executed tests from outstanding hardware or human review. The [four-part reporting rule](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#owner-correction-20261209) prevents a deferred user study from hiding a missing function. The [integrated release inputs](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/FR-R01-R04-INPUTS.md) cover end-to-end checks, reproducibility and maintenance. The [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) takes precedence over dated inventories.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
