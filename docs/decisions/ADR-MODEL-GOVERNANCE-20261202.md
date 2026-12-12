# ADR-MODEL-GOVERNANCE-20261202 — Adaptive model and effort governance with model stability as the default

**Status:** accepted. It records two owner decisions of 2 December 2026 given directly to the PR guard: "Project-wide Adaptive Model & Effort Governance" and its addendum "Model Stability & Net Token Efficiency". The addendum prevails on conflict.

**Decision:** any specialist may propose a model or effort change, but the current combination stays unless the net expected gain is substantial or a weighty quality or security interest justifies the cost. The PR guard filters and bundles proposals; the owner approves every change beforehand; a change follows a verified handover, a guard-written follow-up prompt, an owner-run `/clear` and owner-selected model and effort. The U, H and G specialists stay on their current model for now. The rules are in the root `AGENTS.md` (section "Model and effort governance"); no parallel instruction layer is introduced.

**Context-rotation basis:** two owner decisions of 2 December 2026, the later one prevailing, keep the operational context budget at 400,000 tokens (not the nominal model window), with the 70/75/80 % thresholds and the 85 % hard limit of ADR-GOVERNANCE-AUTONOMY-20261127 as preventive upper bounds. It adds no monitoring system; Token Guard and existing handoff structures are reused. The configuration changes only with the owner's permission.

**Consequences:** no model switch inside a built-up context, no `/compact` as a substitute, no periodic model reviews. Existing security, privacy, quality, performance and acceptance criteria and all guard duties are unchanged. Costs of a switch (request, coordination, review, handover, prompt, re-orientation, rework, owner time) are weighed against continuing, using realistic estimates.

**Local context profile (amendment of 12 December 2026):** the 400,000-token
operational budget and the rotation thresholds recorded above govern each Claude
Code specialist session. Other clients and supervised controller sessions run on
their own harness-configured budgets and do not consume or replace the Claude
session budget; that budget stays separate. Rotation governance is unchanged:
the existing thresholds remain preventive upper bounds, Token Guard and the
existing handoff structures are reused, the owner runs every reset, and any
change to this configuration needs owner permission. Source: integration-lead
controller instruction of 12 December 2026, formalising the owner decisions of
2 December 2026 already recorded above; no new configuration or monitoring is
introduced.

**Rollback:** a later project-owner decision may amend or supersede this ADR.
