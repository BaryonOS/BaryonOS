# ADR-CI-EARLY-GATE-20261228 — Confirm failures while core checks run

**Status:** Proposed for protected integration under #494.

**Decision:** Amend the wait in ADR-MERGE-HOLD-20261113 and ADR-CI-MERGE-GROUP-GATES-20261126
for rejection only. A [cancelled checkout](https://github.com/BaryonOS/BaryonOS/actions/runs/52341245942/job/161884974673)
preceded the [blocking report](https://github.com/BaryonOS/BaryonOS/actions/runs/52341245700)
by almost sixteen minutes. During the core wait, reuse completed blocking check signals
to request the existing full gate report under enforcement. Keep all admission checks,
attempt verification, retries, acceptance rechecks and shadow behavior unchanged.

**Rollback:** An advisory or outdated failure can cost an extra report.
Keep the existing per-trigger deduplication. Revert this change if API pressure rises
or rejection differs from the authoritative report. No checks are cancelled by the helper.
