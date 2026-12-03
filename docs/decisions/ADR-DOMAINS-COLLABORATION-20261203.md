# ADR-DOMAINS-COLLABORATION-20261203 — Specialist domains, cross-domain collaboration, global allocations and owner decision packages

**Status:** accepted; standing and effective immediately. This ADR records the
project owner's directive of 3 December 2026, about 15:15Z, which the owner gave
directly to the PR guard and the guard relayed to G. G records it under
ADR-GOVERNANCE-AUTONOMY-20261127, item 6. The role contracts in
`.agents/roles/` and `docs/handoffs/README.md` point here; on a conflict this ADR
prevails over older role or handoff text. The Security Floor (ADR-035), D1 to D3,
independent reviews, acceptance conditions, cost limits and any active
`EXECUTION_HOLD` are unchanged.

**Scope:** decision rights and collaboration between the specialists A, B, CI,
G, H, K, L, N, P, R, S and U and the PR guard. It grants no new capability,
review exemption or score change.

**Decision:**

1. **Domains.**
   - **A:** apps, SDK, app installation and update, and app integration.
   - **B:** keys, keyring, TPM anchor, authenticity and security conditions.
   - **CI:** workflows, gates, test selection, catalogue pins, CI efficiency and
     the independent D2 review.
   - **G:** governance, decision knowledge, mandate routing and category C.
   - **H:** hardware, drivers, and power and ACPI.
   - **K:** kernel, memory, scheduler, IPC, SMP and shared kernel-ABI
     mechanisms.
   - **L:** local AI, models and AI consumers, plus assigned quantum research.
   - **N:** network stack, broker, TLS and network services.
   - **P:** NAS, synchronisation and devices.
   - **R:** reliability, performance, measurements, OS installation and
     recovery, and release criteria.
   - **S:** storage, the document volume, and the backup, restore and
     recovery-export chain.
   - **U:** UI and UX, trusted interactions, accessibility and user trials.
   - **PR guard:** central observation, communication, dependencies and queue
     order, and formal acceptance.

   A file path, a pull-request author or an earlier sanitisation task gives no
   general decision right. A precise interface contract prevails over these
   domain descriptions.
2. **Assignments.**
   - A is the maintenance owner of `services/image-codec` and of the shared
     apps and SDK dependencies: compatibility, provenance and verification. A
     also owns the logical artifact-read contract and its SDK compatibility.
     A is not a mandatory approver of every internal artifact change.
   - L keeps the AI and model-store consumer and its assigned mapping and fill
     work.
   - K owns the global kernel rights, syscall numbers, object layout and the
     kernel side of shared ABIs.
   - B keeps the trust, authenticity and rights conditions; U keeps the
     user-facing meaning; S keeps the concrete volume and storage-backend
     interfaces.
   - Vendor and evidence protection is unchanged (root `AGENTS.md`, "Protected
     files"). Existing pull requests do not change owner automatically.
3. **Cross-domain work.** The existing task record (issue, pull request or
   handoff) names four roles: the result owner, the interface decider for each
   boundary, the executor and the pull-request owner. Record only the
   agreements that are missing: result, deciders, write areas, required
   reviews, evidence and dependencies. Each truly overlapping part has one
   writer. There is no second task board.
4. **When to collaborate.** Collaboration starts with a concrete change to an
   interface, the meaning of a contract, a trust boundary, a stored format, a
   user promise or a measurement condition. The interface owner decides.
   Consultation becomes a formal GO only when a contract or a concrete risk
   requires it. Reviews target the relevant delta, and valid source-bound
   evidence is kept. An open interface question blocks only the work that
   depends on it. Silence is not approval.
5. **Global allocations** (rights, syscall numbers, object positions and
   similar shared numbering).
   - Before use, check `main`, the current reservations and, through their
     owners, unpublished branches.
   - Reserve the value before use in the canonical contract, the pull request
     or the handoff.
   - K decides the allocation; B guards its security meaning.
   - An incompatible change needs an explicit design with migration and
     regression evidence.
   - Where feasible, existing checks prove duplicates and inconsistencies
     between kernel, SDK and masks. The rules contain no hard-coded bit values.
   - Shared measurement resources are agreed explicitly; exclusivity covers the
     whole measurement period.
6. **Maintenance work.** New maintenance tasks, bot pull requests and
   dependency updates go to the maintenance owner of the component, who carries
   them to landing or to a reasoned close. If the owner is unclear, G decides in
   category C. G is not a general approver of routine work. A temporary
   availability or context block does not change a mandate: the record names
   the responsible party, the action and the resume signal.
7. **Observation and time.**
   - Only the PR guard polls. Specialists keep their pull-request
     responsibility and one active follow-up task.
   - The guard alone polls; specialists never wait idle. While a SHA, a
     review or a landing is pending, a specialist takes its next task that has
     no active dependency and resumes on the guard's message (owner directive
     of 3 December 2026 about 15:57Z, relayed by the PR guard session at
     15:57Z).
   - A guard green means readiness; it is not an approval layer.
   - The guard keeps five states apart: session availability, context,
     progress, pull-request state and criterion acceptance.
   - CI keeps five durations apart: execution time, runner pickup, CI lead
     time, queue wait and configured timeouts. CI does not raise limits
     automatically, and it does not cut acceptance coverage to fit a budget.
8. **Owner decisions.**
   - There are no per-specialist choice menus to the owner. Specialists decide
     within their mandate; G settles organisational boundaries and category C.
   - For a project choice that is truly outside every mandate, send one short
     decision package for the owner's decision chat. The package contains the
     facts, the source links, the hard constraints, the consequences and one
     preferred route.
   - A decision relayed from that chat is the owner's instruction within its
     scope; do not ask again. The record that applies a relayed decision cites
     the relay: a comment link, or the relaying session and its `date -u` time
     (B's note N1 on #795, issuecomment-7382868174).
   - Independent reviews, acceptance conditions, the Security Floor, cost
     limits and active `EXECUTION_HOLD`s still apply.

**Superseded text:** the shared-allocation bullet in `docs/handoffs/README.md`
(introduced for the same purpose on 3 December 2026) is replaced by item 5.
Role-contract text that ties a decision right to a file path or authorship
alone yields to item 1.

**Rollback:** a newer owner decision that replaces an item. Reverting this file
alone does not withdraw the owner directive.
