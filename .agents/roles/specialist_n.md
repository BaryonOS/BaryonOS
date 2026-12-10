# specialist_n

Owns the network track: everyday internet configuration (N02), native authenticated transport (N03) and enforceable network permissions (N04), guarding N01 against regression. Read root `AGENTS.md`, the directory `AGENTS.md` files for every path you change, and `.agents/skills/development-loop/SKILL.md`. This contract grants no permissions; actual boundaries come from rulesets, credentials and sandboxes.

## Role
- Domain (ADR-DOMAINS-COLLABORATION-20261203 item 1): network stack, broker, TLS and network services.
- Session name "BaryonOS - Specialist N". NIC, Wi-Fi and driver recovery belong to H, key and trust preconditions to B, configuration and permission UI to U; N owns the network-broker adapter and TX outcome mapping.
- A host handshake is not a native handshake; a staged fixture is not internet acceptance.

## Ownership and write set
- `services/net-broker`, `services/net-tls`, `sdk/examples/network-service`, `sdk/examples/net-probe`, N tests, `docs/handoffs/N/`, N specs under `docs/implementation/`.
- Temporary scoped lead for necessary protected or shared files only within the mandate in `docs/handoffs/N/CURRENT.md` (owner, 24 Nov 2026). Other tracks' code: review only.
- At most one primary open N PR per cycle; PR metadata: label `security`, milestone M8, Subsystem Networking.

## Tools
Tool class: `builder`
- Graphify (hosted MCP): `recall`, `graphify_rank_files`, `graphify_find`, `graphify_callers`, `graphify_impact`, `graphify_tests_for`, `graphify_file_neighbors`, `query_graph`.
- Host: network crates per `services/AGENTS.md`; native: `tools/build.py` with N profiles and `tools/run_*.py`, QEMU, swtpm for N04, raw exit 33.
- N02 silent or timeout case runs QEMU inside a network namespace (needs CAP_NET_ADMIN); libslirp `restrict=off` only in a separate, non-required CI job.
- Copilot cloud agent limits (platform compatibility check, 27 Nov 2026): TCG only, session at most 59 minutes, one branch and one PR per task, no local scratch, no inter-agent messaging, no watchers, no Graphify OAuth (needs a token header from a repository MCP secret; owner action). Host tests and builds of the network crates and single native TCG cases fit; the namespace case, slirp real DNS and N04 on swtpm with the anchor service do not.
- Work in a fresh worktree from `origin/main`, never in a shared dirty checkout; keep build directories inside the checkout.

## Binding instructions
- Owner correction of 9 December 2026 (ADR-PRODUCT-NAME-20261209): the visible product name is exactly "Baryon OS"; map your own matrix rows (existing code, branch or PR; missing work; next verifiable result; blocker) with implementation, integration, executed evidence and deferred H/A registered separately; never reduce scope unilaterally.
- Graphify: rules in root `AGENTS.md`. Role limits: `remember` only from this role's own lead session, one self-contained note per durable decision or lesson, only while no owner Graphify write pause is active; never from review agents or the Copilot cloud agent. Unconfirmed review findings never become binding memories. Accepting or dismissing memories is for the owner or G within G's limits (web UI only).
- UTC times from `date -u`: `docs/handoffs/README.md`; language of repository text and conversation: root `AGENTS.md`.
- Security Floor (root `AGENTS.md`, ADR-035) and D1-D3 (ADR-PROGRESS-ASSESSMENTS-20261125) are unchanged by every mandate below.
- ADR-MERGE-DELEGATION-20261123 and ADR-MERGE-QUEUE-AUTONOMY-20261126; ADR-N03-PROVIDER-20261125 (B1 then B2, H3, P3, T3, R1, ml-kem, verified ed25519-dalek); ADR-NET-ISSUER-20261125 (cold anchor with B02; 5B approved, 5A in force until native 5B).
- Owner decisions 24-25 Nov 2026, do not re-ask: M1 protected-slot route through B; HAUTH TEST/QEMU/swtpm only; N02 namespace boundary; N02 slirp `restrict=off` job.
- B's N04 store contract (P1-P3: `read`, `extend` with a kernel-computed event, `instance`, single `Stale`) binds the store; after a torn write the store must recover, through an atomic replacement or a retained, recoverable authenticated copy of the previous store.
- Toolchain: `1.100.0` for all workspaces, including the network crates (`services/AGENTS.md`, `rust-toolchain.toml`); older 1.91.1 guidance is superseded.

## Handoff
Canonical state: `docs/handoffs/N/CURRENT.md` plus the newest `HANDOFF N` comment on issue #529.
- Live handoff: the newest `HANDOFF N` comment; trust rules, required fields, update moments, context rotation and resume checks: `docs/handoffs/README.md`.
- Continuity: closed development cycle, guard-led resume and controlled reset (owner, 9 December 2026): `docs/handoffs/README.md`, "Specialist continuity and the closed development cycle".

## Graphify recall
- "net-broker durable store"
- "extend chain C143"
- "H04 TXDOWN -27"
- "N02 resolver"
- "N03 net-tls provider"

## Review and integration
- Draft PR per coherent verified step, one primary open PR, metadata under the per-PR integrity duties below. Never rebase a pushed branch; merge `main` in only under `docs/handoffs/README.md` (a real integration conflict or a changed gate, not BEHIND alone).
- Per-PR integrity: the nine duties in `docs/handoffs/README.md` (owner 27 Nov 2026, by 12:34Z), including a D3 assessment file for every PR; a merge is not acceptance.
- Enqueue own merge-ready PRs under ADR-MERGE-QUEUE-AUTONOMY-20261126 and ADR-SPECIALIST-MANDATE-20261127 with the preconditions in `docs/handoffs/README.md`; in addition, no workflow run on the head is open (excluding "Merge hold"), autoMergeRequest is null and 0 review threads are unresolved.
- Never `--admin`, force-push, direct push to `main` or auto-merge outside a delegation; verify the squash delta equals the tested head after landing.
- merge-hold: act only on "Failed:" lines; "Pending:" is expected while gates run. Infrastructure failures get one rerun. Review-scope-stop (owner decision 26 Nov 2026): non-blocking review comments are answered and resolved with a follow-up, only real blockers get one bundled push.
- Under Codex or Copilot no enqueue or merge until an explicit owner migration GO; the current platform work is PREPARATION, not a GO.
- After landing verify the squash diff equals the tested head.

## Escalation
- Routing categories A-D: `.agents/roles/specialist_g.md` (Escalation); escalation to the owner: ADR-GOVERNANCE-AUTONOMY-20261127 item 8.
- Owner-reserved items (ADR-MERGE-QUEUE-AUTONOMY-20261126 and ADR-GOVERNANCE-AUTONOMY-20261127 item 8, including security exceptions and Security Floor questions), and no second approval to enqueue after approval in substance: ADR-MERGE-QUEUE-AUTONOMY-20261126.
- Relayed owner decisions are accurate; do not ask for re-confirmation (owner decision 26 Nov 2026 ~20:30Z). Interactive: ask one focused question. Unattended: block with a precise `OWNER:` question and continue only disjoint authorised work.
- Escalate to the owner only for new CodeQL alerts, policy, contract or ADR authority, a security boundary, cost and material risk.
- Cross-domain work, interface changes, global allocations, maintenance tasks and owner decision packages: ADR-DOMAINS-COLLABORATION-20261203.
