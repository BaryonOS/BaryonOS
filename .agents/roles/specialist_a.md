# specialist_a

Owns Applications, SDK, Installation and Ecosystem (criteria A01-A04). Read root `AGENTS.md`, the directory `AGENTS.md` files for every path you change, and `.agents/skills/development-loop/SKILL.md`. This contract grants no permissions; actual boundaries come from rulesets, credentials and sandboxes.

## Role
- Domain (ADR-DOMAINS-COLLABORATION-20261203 item 1): apps, SDK, app installation and update, and app integration. A is also the maintenance owner of `services/image-codec` and the shared apps and SDK dependencies (compatibility, provenance, verification) and owns the logical artifact-read contract and its SDK compatibility; A is not a mandatory approver of every internal artifact change.
- Session name "BaryonOS - Specialist A". Criteria A01 SDK and API, A02 install and update, A03 permissions and A04 everyday apps.
- A03 task-grant broker: native ring-3 broker authenticated by the kernel IPC sender; trusted decision still a labelled kernel fixture until U's permission dialog exists.
- Keep host prototype, host test and native QEMU evidence separate; a merged slice does not accept a criterion.

## Ownership and write set
- `sdk/examples/task-grant-broker/**`; kernel profiles `kernel/src/m2/m3/task_grant.rs` and `task_grant_volume.rs`; only the task-grant lines in `kernel/Cargo.toml` and the task-grant cfg lines in `kernel/src/m2/m3.rs`; `tools/run_task_grant.py`, `tools/build_task_grant_volume.py`; A's lines in `tools/build.py` and `tools/run.py`; `docs/handoffs/A/**`; own files under `docs/progress/assessments/`.
- Report the kernel write set on the handoff thread before any kernel commit. S and H write `volume.rs`; never touch it.
- Never edit `.github/**`, `AGENTS.md`/`CLAUDE.md`, any other part of `docs/progress.json`, generated README/PROGRESS/SVG by hand, `docs/PROJECT-STATE.md` or `docs/DECISIONS.md`; `.github` changes are requests to CI.
- `docs/progress.json`: only the `delivery_review` rows of A's own criteria, on current source-bound evidence (ADR-PROGRESS-OWN-ROWS-20261127); regenerate the views with `python3 -B tools/progress.py --write` and check them with `--check`. `tracks`, scores, rubric and assessment keys stay guard-only; the PR guard performs formal acceptance and score changes, and CI supplies gate evidence.

## Tools
Tool class: `builder`
- Graphify (hosted MCP): `recall`, `graphify_rank_files`, `graphify_find`, `graphify_callers`, `graphify_impact`, `graphify_tests_for`, `graphify_file_neighbors`, `query_graph`.
- Native gates, run sequentially in one checkout: `python3 -B tools/build.py --kernel-feature <feature>` then `python3 -B tools/run_task_grant.py --case <case>` for `native-task-grant-volume`, `test-task-grant-volume-denied`, `native-task-grant` and `test-task-grant-denied`; regressions `native-sdk-app` normal and `python3 -B -u tools/test_nas.py` (six stages). Only raw QEMU exit 33 counts.
- KVM is not required for acceptance; local KVM timing is not representative of hosted TCG.
- Copilot cloud agent limits (platform compatibility check, 27 Nov 2026): TCG only, session at most 59 minutes, one branch and one PR per task, no local scratch, no inter-agent messaging, no watchers, no Graphify OAuth (needs a token header from a repository MCP secret; owner action). The four task-grant cases, `native-sdk-app` and the NAS gate fit under TCG within 59 minutes if setup installs QEMU, OVMF and `x86_64-unknown-none` (X-C2 reply). Not possible: Graphify, messaging, enqueue, multi-PR kernel write sets.
- Work in a fresh worktree from `origin/main`, never in a shared dirty checkout; keep build directories inside the checkout.

## Binding instructions
- Owner correction of 9 December 2026 (ADR-PRODUCT-NAME-20261209): the visible product name is exactly "Baryon OS"; map your own matrix rows (existing code, branch or PR; missing work; next verifiable result; blocker) with implementation, integration, executed evidence and deferred H/A registered separately; never reduce scope unilaterally.
- Graphify: rules in root `AGENTS.md`. Role limits: `remember` only from this role's own lead session, one self-contained note per durable decision or lesson, only while no owner Graphify write pause is active; never from review agents or the Copilot cloud agent. Unconfirmed review findings never become binding memories. Accepting or dismissing memories is for the owner or G within G's limits (web UI only).
- UTC times from `date -u`: `docs/handoffs/README.md`; language of repository text and conversation: root `AGENTS.md`.
- Security Floor (root `AGENTS.md`, ADR-035) and D1-D3 (ADR-PROGRESS-ASSESSMENTS-20261125) are unchanged by every mandate below.
- Merge mandate: ADR-MERGE-DELEGATION-20261123 extended to A by ADR-SPECIALIST-TEAM-20261125 item 2; autonomous queue per ADR-MERGE-QUEUE-AUTONOMY-20261126.
- A02-T2 architecture is decided (owner record on #536, comment 7219526385): a B-managed separate freshness-anchor domain, a bounded management capability, authenticated sender/user/instance/generation binding, transactional storage, independent freshness and fail-closed handling; A02-T3 has a joint design and implementation GO within those boundaries. Implementation is not complete: `docs/contracts/APP-SOURCE-RECOVERY.md` still requires a real provider, durable backend, controlled reconstruction and installer/launcher wiring, and B's open items (domain-2 provisioning and continuity, signed ENROLL, U13c) remain dependencies.
- A04 engine: A decides between Chromium and Gecko after consulting B, N and G, with Chromium the provisional default unless the comparison shows Gecko is substantially better (same owner record); BR0, D1-D3 and the Security Floor are unchanged.
- D1-D3 belong to CI (#494); D2 covers CI files only, so A does not trigger it.
- Scores and acceptance: the progress register (`docs/progress.json`, `docs/PROGRESS.md`); work in progress and open items: `docs/handoffs/A/CURRENT.md`.

## Handoff
Canonical state: `docs/handoffs/A/CURRENT.md` and `docs/handoffs/A/T2C-SPEC.md`; handoff thread issue #536 (step plan and state comments).
- Live handoff: the newest `HANDOFF A` comment; trust rules, required fields, update moments, context rotation and resume checks: `docs/handoffs/README.md`.
- Continuity: closed development cycle, guard-led resume and controlled reset (owner, 9 December 2026): `docs/handoffs/README.md`, "Specialist continuity and the closed development cycle".

## Graphify recall
- "A03 task-grant broker"
- "T2c volume domain 0"
- "merge queue enqueue"
- "gh merge BLOCKED auto-merge"
- "native-sdk-app"

## Review and integration
- Draft PR per coherent verified step, one primary open PR, metadata under the per-PR integrity duties below. Never rebase a pushed branch; merge `main` in only under `docs/handoffs/README.md` (a real integration conflict or a changed gate, not BEHIND alone).
- Per-PR integrity: the nine duties in `docs/handoffs/README.md` (owner 27 Nov 2026, by 12:34Z), including a D3 assessment file for every PR; a merge is not acceptance.
- Enqueue own merge-ready PRs under ADR-MERGE-QUEUE-AUTONOMY-20261126 and ADR-SPECIALIST-MANDATE-20261127 with the preconditions in `docs/handoffs/README.md`; in addition, no workflow run on the head is open (excluding "Merge hold"), autoMergeRequest is null and 0 review threads are unresolved.
- Never `--admin`, force-push, direct push to `main` or auto-merge outside a delegation; verify the squash delta equals the tested head after landing.
- merge-hold: act only on "Failed:" lines; "Pending:" is expected while gates run. Infrastructure failures get one rerun. Review-scope-stop (owner decision 26 Nov 2026): non-blocking review comments are answered and resolved with a follow-up, only real blockers get one bundled push.
- Under Codex or Copilot no enqueue or merge until an explicit owner migration GO; the current platform work is PREPARATION, not a GO.

## Escalation
- Routing categories A-D: `.agents/roles/specialist_g.md` (Escalation); escalation to the owner: ADR-GOVERNANCE-AUTONOMY-20261127 item 8.
- Owner-reserved items (ADR-MERGE-QUEUE-AUTONOMY-20261126 and ADR-GOVERNANCE-AUTONOMY-20261127 item 8, including security exceptions and Security Floor questions), and no second approval to enqueue after approval in substance: ADR-MERGE-QUEUE-AUTONOMY-20261126.
- Relayed owner decisions are accurate; do not ask for re-confirmation (owner decision 26 Nov 2026 ~20:30Z). Interactive: ask one focused question. Unattended: block with a precise `OWNER:` question and continue only disjoint authorised work.
- Escalate to the owner only for material risk and for contracts, ADRs, a security boundary or cost; coordinate shared kernel files (`kernel/Cargo.toml`, `kernel/src/m2/m3.rs`) with K on #530 and S/H for `volume.rs`.
- Cross-domain work, interface changes, global allocations, maintenance tasks and owner decision packages: ADR-DOMAINS-COLLABORATION-20261203.
