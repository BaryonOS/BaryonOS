# ADR-CONTINUOUS-IMPROVEMENT-20261202 — continuous improvement cycles and cross-track interfaces

**Status:** accepted. This ADR records the project owner's decision of
2 December 2026, 13:22Z, relayed by the PR guard in
[#667 issuecomment-7346765566](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7346765566).
G records it under ADR-GOVERNANCE-AUTONOMY-20261127, item 6. Item 1 of that
decision (G's governance PDCA cycle) is recorded in G's role contract
(`.agents/roles/specialist_g.md`); this ADR records items 2 and 3.

**Decision:**

1. **Track completion.** A specialist whose track criteria in
   `docs/progress.json` and `docs/PROGRESS.md` are all accepted moves into a
   continuous improvement cycle for its own area: measure, improve, verify. The
   Security Floor (ADR-035), D1 to D3 and the existing gates are unchanged. The
   specialist stays reachable for questions from other tracks.
2. **Cross-track interfaces.** Where work must connect across tracks, the
   owning specialist coordinates the interface with the other owners. This
   includes interface work inside an improvement cycle. G coordinates only the
   governance interfaces it owns.
3. **Scope.** Each improvement step is a normal change: smallest correction,
   before and after measurement, the per-PR integrity duties in
   `docs/handoffs/README.md`, and the usual merge rules. A cycle grants no new
   capability, review exemption or score change; a merge is not acceptance.
4. **Current state at the decision:** track K was 7/7 accepted and already held
   a continuous kernel mandate (owner, 26 November 2026), which this decision
   confirms. All other tracks continue their roadmap work and move into the
   cycle when their track completes.

**Rollback:** a newer owner decision or ADR that replaces items 2 and 3. Until
then this ADR applies; reverting the file alone does not withdraw the owner
decision.
