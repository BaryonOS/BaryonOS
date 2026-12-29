# ADR-CI-APP-QUEUE-20261228 — App package checks on queue commits

**Status:** Approved scope of the 28 December 2026 queue selection trial, subject to independent review and protected integration.

**Decision:** Extend ADR-CI-MERGE-GROUP-SELECT-20261126 for the app package job only.
The [Calculator group](https://github.com/BaryonOS/BaryonOS/actions/runs/52335400209/job/161864813356)
started the job even though [merge-hold](https://github.com/BaryonOS/BaryonOS/actions/runs/52335400066/job/161864807926)
excluded it. Its cancelled checkout blocked the group.

Use the existing trusted-base action and the existing job renderer. Require the exact queue checkout
and a single merge base with protected main. Recompute the full group plan locally without fetching.
The running selector must match the selector at that base. Require selection mode and agreement
with the supplied plan on every field, including the identity recalculated for the full ref spelling.
Only an explicit no-input-match for the app package job can omit it. No workflow is exempted.
All other jobs retain their rules. Merge-hold independently blocks missing required jobs and
unexpected failures. Changing the selector itself requires full validation.

**Rollback:** Revert the renderer change or use the existing full policy. Restore full execution
on any missed dependency or discrepancy in the applicable checks.
