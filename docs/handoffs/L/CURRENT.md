# Specialist L — resume pointer

Compact resume pointer for the local system AI and quantum runtime specialist
(L01, L02). This file is not a backlog: tasks come from `docs/progress.json`,
issues and pull requests. Newer ADRs and live evidence take precedence over it.
The canonical live state is the latest `HANDOFF L` comment on issue #534
and the open L pull requests; this file is sufficient to resume from the repository and
GitHub alone; a local session needs nothing beyond them.

## Scope, mandate and working agreements (recorded once)

- Scope: L01 useful local system AI; L02 local quantum execution (accepted,
  `docs/verification/L02-ACCEPTANCE.md`; keep the native simulator and its
  evidence); future hybrid/physical QPU research, which never blocks the
  consumer release. Post-quantum cryptography belongs to B with N.
- Mandate (project owner, 25 November 2026): ADR-MERGE-DELEGATION-20261123 is
  extended to L (ADR-SPECIALIST-TEAM-20261125, #527). Since 26 November L
  enqueues its own merge-ready pull requests in the merge queue; "BaryonOS - PR
  Bewaker" coordinates and verifies landings. Never `--admin`, never auto-merge;
  CI pull requests do not jump the queue (#667 issuecomment-7376817595, which
  supersedes the earlier CI-first order).
- Shared allocations (capability bits, syscall numbers): before assigning one,
  compare `main` with the open reservations in pull requests and issues; K
  assigns kernel bits and codes.
- Owner directive, 3 December 2026 (relayed by the PR guard): A owns the logical
  artifact-read contract and its SDK compatibility; L keeps the AI/model-store
  consumer and the mapping/fill implementation. L involves A only when a change
  alters the contract meaning or the SDK interface.
- Pre-enqueue checks: `mergeStateStatus` CLEAN, `autoMergeRequest` null, no
  unresolved review threads, no queued or in-progress run on the head; check
  `autoMergeRequest` again after enqueueing. A red `merge-hold` that reports only
  `Pending:` means wait; a base-tip failure means merge `main` once (no rebase)
  and push; `Failed:` means repair.
- Owner decision, 25 November 2026: the L01 proposal is approved for the first
  experiment (summarize/clarify tasks, Qwen2.5-0.5B-Instruct pin, Candle route,
  2 GiB VM). SSE2 in the native ring-3 AI process is approved (same day) under
  the existing eager FXSAVE64 context; no AVX/FMA, no kernel FP, SMP and
  sleep/wake only after their own verification. CI coverage is coordinated with
  specialist CI.
- Owner decision, 27 November 2026 (relayed by the PR guard): every criterion
  owner keeps the implementation and verification snapshot rows of its own
  criteria (L01, L02) in `docs/progress.json` (`delivery_review`) current without
  asking per update. Only own rows, with current source-bound evidence; rubric,
  weights and acceptance conditions unchanged; the score rises only on full
  acceptance plus completed independent verification; the global snapshot date and
  `source_commit` stay untouched (date and SHA go in the row text); regenerate with
  `python3 tools/progress.py --write` and `--check`; use D3 assessment files. The
  PR guard checks this at every relevant landing.
- Owner decision, 27 November 2026 13:14Z (relayed by the PR guard; see #622):
  L is the technical owner of L01 and L02 (implementation, own snapshot rows with
  the formal score unchanged, verification, and delivering acceptance evidence).
  Formal criterion acceptance and the score increase are done by the PR guard, not
  by L: when L judges that every acceptance condition is met and the required
  independent verification is complete, L reports the criterion ID and evidence
  links to the guard, which processes it without extra owner approval unless the
  conditions require human acceptance or an owner decision. L never changes the
  score itself. Rubric, weights, acceptance conditions, D1–D3 and the Security
  Floor are unchanged.

## Current cycle

| Field | Value |
|---|---|
| cycle_id | `L-20261202-golf-l01` |
| Landed | R0–R2b; R3a #775; R3b #777; R3c slices 1–2b; R8 #905 (`7ee7d42f`); R9 slices 1–3 (#758, #785 and the slice 3 PR). The R3c hosted step (`run_ai_artifact.py --load`) is on `main` in `native-foundation.yml` |
| Open | R3c slice 3 #893 and R7a/R7b #918 (merge queue); R8b #955; R4a #957 (S3 budget and weight-pool plan, K and B review); R7c after C1 option (a), #938 and #893; K n3 (kernel counter for refused IPC sends) after #893 lands and H's `m3.rs` window closes |
| Checklist | GOLF L01 on #667 ([issuecomment-7341938459](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341938459)), boxes R0–R10; every L pull request names the box it closes |
| Tracking | issue #534 (L01); tested heads, hosted runs and D3 assessments are recorded in each pull request |
| Coordination | K owns and reviews kernel files, capability bits and the artifact syscall codes; B gives GO on the security conditions (B's conditions 6 and 7 from the #777 GO bind R3c); A decides the artifact-read contract and SDK interface |
| Score | 46/100; L01 open; L02 accepted |

## Resuming

A resuming agent, whatever its client, first verifies branch, exact HEAD,
`git status --short`, ownership and the freshness of the latest `HANDOFF L`
comment against GitHub, and never redoes completed work. Graphify is optional
context; client-specific notes are adapters and hold no state.

## Model data and oracle

The model is not committed. The pin is public: Qwen2.5-0.5B-Instruct at
revision `7ae557604adf67be50417f59c2c2f167def9a775`; file sizes and SHA-256
values are in `experiments/ai/reference-forward/README.md`. The opt-in oracle
test (`experiments/ai/reference-forward/tests/qwen_oracle.rs`) and the tokenizer
sweep read the downloaded files through `NOS_QWEN_DIR` (and the sweep corpus
through `NOS_TOKENIZER_SWEEP`); without them only the committed fixtures run.

## Next action

The single next safe action is stated in the latest `HANDOFF L` comment; the
longer-term order follows the GOLF L01 checklist:

1. R3c: land #893; then release the `m3.rs` writer window to H on #534.
2. R4: S3 weight pool and private cap in slices R4a (plan, #957) to R4d
   (native negative cases); R5 native Qwen inference of the agreed tasks; R6
   measured bounds; R7c the downloader role; R8b follow-ups (#955, K n3); R9
   the remaining paths (missing model, wrong digest, out of memory); R10
   independent verification and evidence to the PR guard.
3. CI owns every hosted workflow step; L sends the exact runner, case, raw exit
   and report path in the pull request body.
4. L02: no reopen without a concrete technical trigger.

## Cloud agent limits (GitHub Copilot cloud agent)

Suitable: host-side Rust and Python work in `experiments/ai/` and
`tools/tests/` (unit tests, clippy, fmt), documentation, and answering review
comments. Not suitable: the `native-ai-job` QEMU gate needs a full kernel build
plus several QEMU runs; under TCG only and a 59-minute limit it is not a
reliable gate, and its timer-IRQ ranges are calibrated for hosted CI runners.
The real-model oracle and tokenizer sweep need the ~1 GB model files, which
the cloud agent cannot fetch from a local store; they stay local or hosted.
Graphify is not available to the cloud agent (OAuth).

## Local additions (optional)

A local session may keep a private handoff and the oracle's model directory
outside the checkout (pointed to by `NOS_QWEN_DIR`). Their locations stay in
the private handoff; public text names only the repository, branch, HEAD and
GitHub links (ADR-HW-PRIVACY-ISOLATION-20261202, part B).
