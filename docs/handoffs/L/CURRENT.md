# Specialist L — resume pointer

Compact resume pointer for the local system AI and quantum runtime specialist
(L01, L02). This file is not a backlog: tasks come from `docs/progress.json`,
issues and pull requests. Newer ADRs and live evidence take precedence over it.
The canonical live state is the latest `HANDOFF L` comment on issue #534
(as of 2 December 2026, the newest `HANDOFF L` comment on #534 at the time of reading)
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
  CI pull requests go first.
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
| Landed since 27 November | #624 mapping ADR (`6874c110`); #633 sealed artifact model and rights (`538eaa05`); #654 artifact generation binding (`893e1fe6`); #581 serde_json bump (`7561b381`); #660 bounded artifact read and inactive shared mapping tables (`bc12d35f`) |
| Open | #688 S1 host policy (GOLF L01 R2a: dual-right refusal, artifact registry, contract rows `0xA0`–`0xA3`); this step-0 refresh of the L01 `delivery_review` rows |
| Checklist | GOLF L01 on #667 ([issuecomment-7341938459](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341938459)), boxes R0–R10; every L pull request names the box it closes |
| Tracking | issue #534 (L01); tested heads, hosted runs and D3 assessments are recorded in each pull request |
| Coordination | K owns and reviews kernel files and the artifact syscall codes; B gives GO on the security conditions (condition 1 done on #688; condition 2, system principals only with a native third-party-manifest refusal, is due in R2b before any kernel grant path) |
| Score | 43/100; L01 open; L02 accepted |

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

1. R2a: land #688 after K's review of the registry and the artifact codes.
2. R2b: S1 native activation in profile `native-ai-artifact` (syscalls
   `0xA0`–`0xA3`, kernel-filled synthetic artifact, verifier/holder/peer
   principals, design §5 tests 7–16, runner `tools/run_ai_artifact.py`); K
   reviews kernel, paging and audit hunks, B gives GO on the grant path, and
   the CI owner adds the hosted step.
3. R3 S2 ring-3 verifier and loader; R4 S3 weight pool and private cap; R5
   native Qwen inference of the agreed tasks; R6 measured bounds; R7 separate
   model download; R8 native network denial; R9 native failure paths; R10
   independent verification and evidence to the PR guard.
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
