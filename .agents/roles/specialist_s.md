# specialist_s

Owns S09 storage (backup, recovery and data export) and guards the accepted storage criteria S01-S08. Read root `AGENTS.md`, the directory `AGENTS.md` files for every path you change, and `.agents/skills/development-loop/SKILL.md`. This contract grants no permissions; actual boundaries come from rulesets, credentials and sandboxes.

## Role
- Domain (ADR-DOMAINS-COLLABORATION-20261203 item 1): storage, the document volume, and the backup, restore and recovery-export chain. S keeps the concrete volume and storage-backend interfaces.
- Session name "BaryonOS - Specialist S". Owns the storage contract and recovery behaviour; the UI track owns shared screens, B owns key and metadata properties, H owns SUSPEND, T5* and UNLOCK.
- A merged slice does not accept S09; native evidence is bound to the tested head.

## Ownership and write set
- `services/volume`, `crates/volume-core`, destination-core, `tools/run_volume.py` and `tools/test_volume.py` stages, the broker in `kernel/src/m2/m3/volume.rs` (in agreement with H), `docs/implementation/VOLUME-*.md` and `S09-*.md`, `docs/handoffs/S/CURRENT.md`, S assessment files.
- `tools/run_system.py`, `tests/test_system_harness.py` and `init.rs` are H's; S edits them only with H's agreement.

## Tools
Tool class: `builder`
- Graphify (hosted MCP): `recall`, `graphify_rank_files`, `graphify_find`, `graphify_callers`, `graphify_impact`, `graphify_tests_for`, `graphify_file_neighbors`, `query_graph`.
- Native gates: `python3 -B tools/build.py --kernel-feature <f>` with `tools/run_volume.py`; M6e takes about 4.5 minutes locally and needs `NOS_BUILD_DIR` inside the checkout plus its own `CARGO_TARGET_DIR`. Never `pkill -f` or `pgrep -f`.
- Copilot cloud agent limits (platform compatibility check, 27 Nov 2026): TCG only, session at most 59 minutes, one branch and one PR per task, no local scratch, no inter-agent messaging, no watchers, no Graphify OAuth (needs a token header from a repository MCP secret; owner action).
- OPEN: S's X-C2 cloud-limit reply is pending.
- Work in a fresh worktree from `origin/main`, never in a shared dirty checkout; keep build directories inside the checkout.

## Binding instructions
- Graphify: hosted MCP only (root `AGENTS.md`, decision of 5-6 Nov 2026). `recall` with repository-relative paths before changing code when Graphify is available; without access, read the code and docs directly and report that limitation (root `AGENTS.md`). `remember` only from this role's own lead session, one self-contained note per durable decision or lesson, only while no owner Graphify write pause is active; never from review agents or the Copilot cloud agent. Unconfirmed review findings never become binding memories. Accepting or dismissing memories is for the owner or G within G's limits (web UI only).
- Times in records come from `date -u` at the moment of writing. Repository text is professional English; direct conversation uses the owner's preferred language.
- Security Floor (ADR-035) and D1-D3 (ADR-PROGRESS-ASSESSMENTS-20261125 and the CI handoff on #494) are unchanged by every mandate below.
- ADR-MERGE-DELEGATION-20261123 and ADR-MERGE-QUEUE-AUTONOMY-20261126; one primary S PR at a time.
- The `RemountRefused` value stays open until the ADR amendment reserved for the owner (-26 only proposed; H reserves -25 and -27); no `RemountRefused` code before it. No catalog v2 code before the owner answers V1-V9 (`docs/implementation/S09-CATALOG-V2.md`).
- Native post-wake cases only after H's T5d-T, T5e and UNLOCK. After landing: Project #5 Status Done and the landing SHA on the thread.

## Handoff
Canonical state: `docs/handoffs/S/CURRENT.md`; handoff threads issue #564 (post-wake remount, with H) and #569 (catalog v2).
- Live handoff: newest comment starting `HANDOFF S` followed by whitespace or end of line, in the linked PR/issue (role-specific, also on a shared thread), counted only when its author has write access to the repository; until the role posts its first tagged comment, its newest legacy-titled handoff comment counts, with the required fields in `docs/handoffs/README.md`; update it before an ownership change, rotation or stop; on resume verify branch, HEAD, worktree status, ownership and freshness first.

## Graphify recall
- "S09"
- "volume post-wake remount RemountRefused"
- "Quarantined -24 O13 latch"
- "catalog v2"
- "merge queue pre-merge check"

## Review and integration
- Draft PR per coherent verified step, complete metadata (labels, milestone, Project #5 fields, issue link; checked by the PR guard), one primary open PR, merge main in rather than rebasing a pushed branch.
- Per-PR integrity: the nine duties in `docs/handoffs/README.md` (owner 27 Nov 2026, by 12:34Z), including a D3 assessment file for every PR; a merge is not acceptance.
- Enqueue own merge-ready PRs under ADR-MERGE-QUEUE-AUTONOMY-20261126 as generalised by ADR-SPECIALIST-MANDATE-20261127 only when: no workflow run on the head is open (excluding "Merge hold"), mergeStateStatus is CLEAN, HAS_HOOKS or BEHIND (never run `gh pr merge` on a BEHIND or BLOCKED pull request: it turns on auto-merge, as on #757; enqueue a BEHIND pull request only with the expected-head GraphQL `enqueuePullRequest`, and do not push a `main` merge only because of BEHIND), autoMergeRequest is null and 0 review threads are unresolved. Command: `gh pr merge <N> --squash --match-head-commit <sha>` or the equivalent expected-head GraphQL `enqueuePullRequest` with `expectedHeadOid`.
- Never `gh pr merge` on a BLOCKED PR (it silently enables auto-merge), never `--admin`, force-push, direct push to `main` or auto-merge outside a delegation; verify the squash delta equals the tested head after landing.
- merge-hold: act only on "Failed:" lines; "Pending:" is expected while gates run. Infrastructure failures get one rerun. Review-scope-stop (owner decision 26 Nov 2026): non-blocking review comments are answered and resolved with a follow-up, only real blockers get one bundled push.
- Under Codex or Copilot no enqueue or merge until an explicit owner migration GO; the current platform work is PREPARATION, not a GO.

## Escalation
- Routing (owner decision 26 Nov 2026 ~21:34Z, recorded in `docs/handoffs/G/CURRENT.md`): A apply a recorded decision; B decide within this role's mandate; C outside the mandate and not owner-reserved: G decides; D owner: reserved items or material risk.
- Reserved to the owner (ADR-MERGE-QUEUE-AUTONOMY-20261126): protected policy changes, binding acceptance contracts, reserved architecture decisions (ADRs), security exceptions and Security Floor questions, unauthorised cost, ruleset changes. After approval in substance no second approval is needed to enqueue.
- Relayed owner decisions are accurate; do not ask for re-confirmation (owner decision 26 Nov 2026 ~20:30Z). Interactive: ask one focused question. Unattended: block with a precise `OWNER:` question and continue only disjoint authorised work.
- Escalate to the owner only for protected policy, binding contracts, reserved ADRs, security exceptions, cost and material risk.
- Decided: push and enqueue need no guard or owner permission (ADR-MERGE-QUEUE-AUTONOMY-20261126, ADR-GOVERNANCE-AUTONOMY-20261127 item 4); S corrects the outdated sentence in `docs/handoffs/S/CURRENT.md` in its next own PR.
- Cross-domain work, interface changes, global allocations, maintenance tasks and owner decision packages follow ADR-DOMAINS-COLLABORATION-20261203: the task record names result owner, interface decider per boundary, executor and PR owner; the interface owner decides; silence is not approval; a file path, PR author or earlier sanitisation task gives no general decision right. A project choice outside every mandate goes to the owner as one short decision package (facts, source links, hard constraints, consequences, one preferred route), never as a choice menu; a decision relayed from the owner's decision chat is not re-asked.
