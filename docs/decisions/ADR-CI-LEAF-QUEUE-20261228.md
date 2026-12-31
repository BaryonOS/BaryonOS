# ADR-CI-LEAF-QUEUE-20261228 — Component tests on combined queue commits

**Status:** Proposed for protected integration under #494 after the app package trial.

**Decision:** Reuse the two matching plans required by ADR-CI-APP-QUEUE-20261228.
Limit component exclusions to the reviewed variants in QUEUE_LEAVES with explicit
no-input-match. Keep the existing checkout matrix values and compatibility checks.
The small-suites group includes external generator inputs and remains unconditional.
NVMe, new variants and advisory jobs retain their existing queue behavior.

**Validation:** Compare the full candidate matrix against the protected plan on
combined changes. Check prior entries, stale plans, unknown variants and rollback.
The independent merge-hold report still requires every selected gate.

**Rollback:** Revert the variant renderer change or use full policy if an omitted
variant has an untracked input or the selected and executed check names disagree.
