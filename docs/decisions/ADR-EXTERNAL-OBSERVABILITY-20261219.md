# ADR-EXTERNAL-OBSERVABILITY-20261219 — Limit recognition across contexts

**Status:** Accepted by the project owner on 19 December 2026, category A. This is a
product requirement. Implementation and acceptance remain open.

**Decision:** At each affected integration, answer two questions.
Which principal can read or change the data? What can an observer infer
about a device, installation, user or OS from permitted operations?
Encryption can protect content while lengths, timing and identifiers
still link sessions. Removing one identifier can leave a distinctive
combination of other signals.

Keep accurate state within the authorised boundary. Minimise what crosses
it. Where identity is necessary, bind it to its purpose and context.
Omit unnecessary fields or use measured, protocol-conforming normalisation.
Do not impersonate another OS, device or principal. A scoped pseudonym
or a random address represents its own context. A compatibility exception
must neither fabricate identity nor confer a capability. Reduce variability
in observable output without reducing cryptographic entropy.

**Integration and review.** The [privacy contract](../LOCAL-PRIVACY-CONTRACT.md#external-observability)
owns the mappings and evidence requirements. Use the existing service,
broker and test path at the next affected change. The responsible domain
records the observer, necessary disclosures, before/after comparison,
remaining correlation and regressions in the usual verification record.
The Builder retains integration responsibility under
[ADR-BUILDER-INTEGRATION-20261218](ADR-BUILDER-INTEGRATION-20261218.md).
Unrelated work continues. Address a new serious disclosure or a design
that prevents later protection before integration. Earlier preparation
requires evidence that deferral would cause substantial rework.

**Consequences:** No new service, grant, score, release ID or permission to
activate deferred VPN, proxy or licence functionality follows from this
decision. Existing owner reservations and the Security Floor apply.

**Rollback:** Revert an incompatible implementation through the existing
protected path. Preserve authenticated state, revocation and data recovery.
Report unavailable protection and keep the affected check open. Changing
the requirement itself requires a reviewed owner decision.
