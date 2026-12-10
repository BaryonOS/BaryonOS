# Specialist S — current handoff

Compact resume pointer for the S workstream. It is not a backlog: tasks live
in `docs/progress.json`, the S09 specifications and GitHub.

## Scope and mandate (recorded once)

- **Scope:** finish S09 (backup, recovery and data export) and guard the
  accepted S01–S08. S owns the storage contract and recovery behaviour; the
  UI track owns the shared screens; the B track owns key and metadata
  properties.
- **Mandate:** the project owner's specialist assignment of 24 November 2026
  under `ADR-MERGE-DELEGATION-20261123`: S commits, reviews, repairs and
  squash-merges its own PRs with the expected-head procedure. No force-push, admin bypass, direct `main` push or
  weakened test.
- **Working rules:** a new cycle starts on a fresh branch from `origin/main`;
  native evidence is bound to the tested head; a merged slice does not accept
  the criterion.

## Current cycle

- **cycle_id:** S-20261209-1 (refreshed 9 December 2026). The catalog v2
  host pieces are landing: the v2 codec and validator, the v2 mount rule
  (PR #908, `a5df4edf`) and the transition check are on `main`; the
  pre-write check (#911), the bounded region write (#916), the SEAL
  backup-time rule (#919), the META encoder (#927) and the DELETE and
  RECORD-VERIFY field rules (#930) are queued or ready. The service wiring
  plan W1–W6 with B's binding conditions is
  `docs/implementation/S09-CATALOG-V2-WIRING.md` (PR #950, B GO). Earlier
  cycle S-20261126-3 (N38, `seeded-read`, catalog v2 specification,
  post-wake remount design, K5 fixtures) is complete on `main`. None of
  these accepts S09.
- **Owner:** the S session ("BaryonOS - Specialist S"). Merge order is
  coordinated by the PR guard; S enqueues its own merge-ready PRs.
  Immediately before enqueueing (PR guard, 26 November 2026):
  `gh run list -R BaryonOS/BaryonOS --commit <full head SHA> --limit 200
  --json databaseId,workflowName,status --jq '[.[] | select(.status !=
  "completed" and .workflowName != "Merge hold")]'` must print exactly `[]`;
  any other output, including empty output on an API error, means wait.
- **Open PRs:** their numbers, heads and states are in the live handoff. S
  pushes its own PRs and enqueues a merge-ready one without a per-PR owner
  permission (`ADR-MERGE-QUEUE-AUTONOMY-20261126`,
  `ADR-GOVERNANCE-AUTONOMY-20261127` item 4), but only after the PR guard
  reports green on the exact head and the pre-enqueue checks under "Merge
  procedure" pass. Only the PR guard polls GitHub, CI and the merge queue
  (owner steering of 3 December 2026); S runs no pollers and does one live
  check right before an enqueue or a repair. A change to the lead-owned
  `docs/DECISIONS.md` still follows its own review rule. Codex review quota
  is exhausted; use an independent subagent review.
- **Roadmap sprint (#667):** S works on S09 only. Its remaining items are the
  `remaining` fields of the S09 `delivery_review` rows in `docs/progress.json`
  and the `GOLF S09` checklist comment on #667, one box per item with its
  owner. Every S PR names the box it closes; work that closes no box waits.
  When the last box closes and the evidence is stored, S sends the criterion
  ID and evidence links to the PR guard, which performs formal acceptance.
- **Live handoff:** the newest comment starting with `HANDOFF S` on the
  coordination issue #610; currently
  https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7549726171 (verify
  that no newer one exists)
  (task, invariants, write set, branch and HEAD, decisions, commands with
  exit codes, not run, risks, next safe action). This file plus that comment
  are the canonical S state; no chat history, memory or specific tool is
  needed. A resuming agent first verifies branch, HEAD, `git status`,
  ownership and freshness against both.
- **Per-PR integrity (owner, 27 November 2026, relayed by the PR guard):**
  every S PR carries its own labels, milestone, Project #5 fields and final
  status, an issue or criterion link (`Refs`/`Part of #N`), source-bound
  evidence, a D3 assessment file (also for documentation and handoff PRs)
  and names the affected functionality, acceptance criteria and the evidence
  behind any progress claim; a merge is not acceptance. S also keeps the
  `delivery_review` implementation and verification rows of its own
  criterion in `docs/progress.json` current without asking per update: own
  rows only, source-bound evidence with date and SHA in the row text, rubric,
  weights and acceptance unchanged, the global snapshot date and
  `source_commit` untouched, then `tools/progress.py --write` and `--check`;
  the score rises only on full acceptance after independent verification.
  Formal acceptance and every score change are done by the PR guard (owner,
  27 November 2026, 13:14Z): S delivers the criterion ID and the evidence
  links and never changes the score itself.
- **Communication:** #610 (handoff), #564 (post-wake remount, with the H
  track), #569 (catalog v2) and the open S PR.

### Local work

W1 of the wiring plan (v2 mount, INFO level 2, B-W1-1) is prepared on a
local branch from `main`; it is opened as a draft from `main` only after all
host pieces have landed.

### Owner decisions of 27 November 2026

- Catalog v2 V1–V9 (#569, issuecomment-7219366565): every proposal of
  `S09-CATALOG-V2.md` section 9 was accepted, recorded in the amendment of
  `ADR-S09-DESTINATION-20261119`. V1 puts the O12 owner binding into the one
  v2 migration, so the v2 codec waits for the owner-field meaning agreed with
  B and U (proposal on #564, issuecomment-7219584216); allocation and the
  transitions may proceed with a zero owner field.
- Post-wake remount (#564, issuecomment-7219366917): `RemountRefused` -26
  (if still unused at integration), terminal until a cold reboot; R1 and R2
  binding. Recorded in the amendment "H05-T5c Q2, S side" of
  `ADR-H05-S3-SYSTEM-20261123`. S drafts the ADR amendments under this
  mandate.
- B01-LOCK (#564, issuecomment-7219397369, recorded by B in #631): O8 fixes
  authentication → T5f-1 → UNLOCK → T5f-2; O7 starts a joint B+S design of
  authenticated volume metadata (S's format facts and constraints:
  issuecomment-7219627534). -28 NOT_AUTHENTICATED is H's kernel value for
  "authentication absent" (proposed by S, recorded in #631).

### Agreements and debts

- A03-T2c (Specialist A): the read-only volume path is the existing
  whole-volume read-only mount plus a BLOCK_READ-only grant; A grants
  object 1 of `seeded-read`. A per-ingress read-only right is a possible
  later S task with its own design; it is not planned.
- With H: the -24 mapping landed with #587, in `services/volume` and
  its clients only (no kernel, SUSPEND or T5d file). The post-wake remount
  check is specified in `VOLUME-POST-WAKE-REMOUNT.md` revision 3 (one
  read-only grant to the same instance, R1; `RemountRefused` -26 as its own
  service status, R2; binding by the owner decision of 27 November 2026;
  the check runs after authentication under O8). `RemountRefused` is built
  service-side once the amendment has landed; the native PW cases need H's
  T5d-T, T5e and UNLOCK, a kernel-checkable authentication signal, and H's
  agreement for `tools/run_system.py`, `tests/test_system_harness.py` and
  `init.rs`.
- Landing order with H05-T5c (agreed with H, 26 November 2026; both change
  `kernel/Cargo.toml`, `tools/build.py` and `kernel/src/m2/m3/volume.rs`):
  the first branch with a green local gate and the lane lands first; the
  second merges `main` (no rebase or force-push) and reruns its native gates.
  N38 registers latches only in the `test-volume-o13-latch*` profiles, never
  combined with `test-system-s3-blk-reinit`.

## Lessons

1. `tools/test_volume.py` requires `NOS_BUILD_DIR` inside the checkout
   (`run_volume.py` takes a path relative to the repository root); use an
   ignored `build/<name>` directory.
2. Never match `pkill`/`pgrep -f` on a pattern that also appears in the
   invoking shell command; it kills the caller.
3. `App::meta` reports `step` and `step + 1`, and `App::write` reports
   `step` to `step + 3`; leave a gap after every such step id.
4. Since K5 (PR #509) the broker serves at most one block request at a time
   per disk; requests on different disks progress independently. Before K5
   one request was served across both disks, and a portal had to reach a
   READY service before its first archive read or the service's recovery
   read could fail with `Protocol`. The M6e stage `k5` shows the per-disk
   admission natively (F1, F2); the earlier flows keep their order.
5. A native gate failure in one stage can be reproduced alone: copy the
   parent's `volume-image-*` directory and run `tools/run_volume.py --case
   <stage> --volume <copy>`. The parent check binds the source fingerprint,
   so a diagnostic kernel build needs the copied `last-stage.json` updated.

6. The L2 restore order on a fresh image is: the format marker sector, then
   34 table sectors per commit (collections 1–3, then objects 1–5 in slot
   order). A cut is placed by counting lane-0 table-sector writes.
7. After a merged slice, record its independent review in a new
   `docs/verification/` child directory; merged evidence directories are
   historical and protected.

8. `destination-core` tests that need real v1 archives build them in-process
   with `volume_core` (`Service`, `Client`, `archive::export`) over an
   in-memory `Disk`; the harness switches verifiers with `AnyVerifier`.

10. `tests/test_system_harness.py` (PostWakeLatchStructure) pins the source
   shape of the volume broker: every device call must follow the S3 latch
   in the same function and be counted by `device_access()`, and a
   rustfmt-split `.request()` line reads as a device call. Run it locally
   after any change to `kernel/src/m2/m3/volume.rs`.

11. `tools/run_volume.py --case <c>` needs `tools/build.py --kernel-feature
   test-volume-<c>` with the same `NOS_BUILD_DIR` first; it checks the
   manifest's feature and source hash.

9. The reverse differential is two-step: the Python test writes the corpus
   (`DEST_REVERSE_OUT=build/<dir>`), then the Rust test reads it
   (`DEST_REVERSE_IN`, absolute path). Without the variable the Rust test
   passes vacuously; the Python corpus checks always run.

## Next executable task

Landing checks of the queued catalog v2 host pieces on the PR guard's
signal; then the wiring slices W1–W6 of
`docs/implementation/S09-CATALOG-V2-WIRING.md` in order, one draft PR from
`main` each, with B's exact-head review. The remaining open boxes of the
`GOLF S09` checklist on #667 follow: R4, R5, R6, O1 remembered-VERIFY store,
R7 with U, R8 review and the owner's activation decision. The post-wake
remount code and its native PW cases follow H's T5d-T, T5e and UNLOCK.

Merge procedure (owner decision of 26 November 2026, confirmed in the S
session, amended on 2 and 3 December 2026): S enqueues its own merge-ready
PRs in the merge queue without a per-PR lane grant, after the PR guard's green
on the exact head. Immediately before the enqueue, one live check requires
mergeStateStatus `CLEAN`, `autoMergeRequest` null, no unresolved thread and
the open-run check above printing exactly `[]`. Then
`python3 -B tools/privacy_diff_scan.py --base "$(git merge-base origin/main
HEAD)"` must exit 0 on a local detached merge of the head with current
`origin/main`; that merge is pushed only for a real integration conflict or a
changed gate, not because the PR is behind. The enqueue itself is the GraphQL
`enqueuePullRequest` mutation with `expectedHeadOid`; `gh pr merge` on a
`BLOCKED` PR silently enables auto-merge. The PR guard coordinates order and
dependencies. Non-blocking review comments on a pushed
PR are answered, resolved and recorded on the tracking issue, not pushed.

Primary sources for this procedure, checked on 27 November 2026:
`gh pr merge --help` of GitHub CLI 2.106.0 (GitHub, 25 November 2026; also
https://cli.github.com/manual/gh_pr_merge) states that on a branch with a
merge queue the command enables auto-merge when required checks have not yet
passed and enqueues otherwise; the `enqueuePullRequest` mutation and its
`expectedHeadOid` input are in the GitHub GraphQL API reference (GitHub,
https://docs.github.com/en/graphql/reference/mutations#enqueuepullrequest)
and were confirmed on that date by schema introspection of
`EnqueuePullRequestInput`. The authority is `ADR-MERGE-QUEUE-AUTONOMY-20261126`
in `docs/DECISIONS.md`.

Owner decisions D1–D5 and a human audit remain outside S's authority.
