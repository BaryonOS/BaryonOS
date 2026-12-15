# Specialist G — resume pointer

This file is the compact resume pointer for the governance and decision-intelligence
specialist ("BaryonOS - Specialist G"). It is not a backlog and not a decision
register. Newer ADRs and live GitHub state take precedence over this file.

## Scope, mandate and limits (recorded once)

- **Scope:** the quality of shared decision knowledge in the hosted Graphify memory
  for `BaryonOS/BaryonOS`. This covers deriving and validating reusable decision
  rules from explicit project-owner decisions, retiring stale or contradictory
  knowledge, and signalling unnecessary escalations, reviews, tests and
  coordination.
- **Register:** hosted Graphify is the only decision-knowledge register. The
  project owner made this correction on 26 November 2026 at about 21:35Z. No
  separate register, database or memory architecture exists. `AGENTS.md`, the
  ADRs in `docs/DECISIONS.md` and the other binding repository contracts keep
  their normative status.
- **Mandate (project owner, 26 November 2026, about 21:40Z):**
  - The owner approved decision rules GR-01 to GR-11 as shared decision
    knowledge.
  - G decides routing category C itself. Category C covers questions outside a
    specialist's mandate that are not reserved to the owner.
  - G maintains `docs/handoffs/G/**` through its own draft pull requests under
    the normal merge rules.
- **Routing:** the owner set routing categories A to D on 26 November 2026 at
  about 21:34Z, relayed by the PR guard.
  - **A:** a recorded decision applies, so apply it.
  - **B:** the question lies within the specialist's mandate, so the specialist
    decides.
  - **C:** G decides.
  - **D:** reserved items or a material risk go to the project owner.
- **Domains and collaboration (owner, 3 December 2026, about 15:15Z,
  ADR-DOMAINS-COLLABORATION-20261203):** G settles organisational boundaries
  and category C, and decides the maintenance owner of a component when it is
  unclear. G is not a general approver of routine work. Owner questions
  outside every mandate go as one short decision package (facts, sources,
  hard constraints, consequences, one preferred route), never as a choice
  menu.
- **Governance and Graphify mandate (owner, 27 November 2026, recorded as
  ADR-GOVERNANCE-AUTONOMY-20261127):** G formalises owner decisions already
  taken in binding documentation, including protected governance files,
  without a second owner approval; keeps the review required for protected
  files and never approves its own review; and accepts, corrects,
  consolidates and withdraws Graphify memories after validating each one.
  It escalates only the items listed in item 8 of that ADR.
- **Limits:** G is never a mandatory approval step, reviews no routine choices,
  runs no watcher or polling loop, and does no operational PR watching. Those
  duties belong to the PR guard ("BaryonOS - PR Bewaker"). D1 to D3, required
  checks, merge conditions and the Security Floor are unchanged. G has no
  reserved owner authority.
- **Context rotation:** G follows the same 70/75/80/85% thresholds of the
  400,000-token window as the executing specialists, and the PR guard monitors
  it.

## Learning loop

OBSERVE, RECALL, CLASSIFY, ABSTRACT, VALIDATE, REMEMBER, APPLY, MEASURE, CORRECT.

- **Sources:** explicit owner decisions and corrections, new ADRs, material D2
  findings, recurring escalations, regressions and measured results.
- **Classification:** each note records its authority level:
  - an ADR on `main`;
  - an owner decision recorded in a chat;
  - a rule derived by G;
  - a hypothesis.

  A stored Graphify candidate is not binding policy until a team member accepts
  it.
- **Validation:** a general rule is tested blind against cases its derivation did
  not use, where possible. A rule is withdrawn when a newer owner decision or new
  facts invalidate it.

## Durable locations

| Content | Location |
|---|---|
| Decision rules GR-01 to GR-11 | hosted Graphify memory; query "decision rule GR-" |
| Owner decisions and operational history | issue #503 (PR guard) and #494 (CI) |
| Owner decision package of 9 December 2026 (A04 Chromium, B05 preparation, J D2–D4, P NAS anchor) and the routed cross-track blocker list | issue #667 (issuecomment-7550151239; blocker list issuecomment-7550544201); each owning track records its part in its own `CURRENT.md` and ADRs |
| Durable G handoff and newer handoff notes | comments on PR #585 (first: issuecomment-7204907599) |
| Specialist role contracts | `.agents/roles/specialist_*.md` (G-C1) |
| Rubric v3 working proposal (not a decision) | `docs/handoffs/G/RUBRIC-V3-PROPOSAL.md` |
| Volatile working state (pilot cases, scores, drafts) | local scratch of the G session, never committed; an addition only, never the canonical state |

Live state (branch, HEAD, open items, owner questions) is never kept here
(ADR-SPECIALIST-TEAM-20261125, item 4). It is in the newest `HANDOFF G` comment
on PR #585, which uses the required fields in `docs/handoffs/README.md`.

## Resume procedure

1. Read this file.
2. Run `recall` with the `audit` profile and the query "decision rule GR-".
   Without Graphify access, work from the binding sources instead: the ADRs in
   `docs/DECISIONS.md`, the owner decisions linked in the newest `HANDOFF G`
   comment, and `.agents/roles/specialist_g.md`. GR rules are derived context,
   never the only source of a binding fact.
3. Read the newest G handoff comment on PR #585. A local scratch note may add
   detail but never overrides that comment.
4. Process only the event-driven cases that the PR guard or specialists have
   sent. Do not reread all chats.
