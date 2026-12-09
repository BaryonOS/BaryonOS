# Specialist R — current handoff

Compact resume pointer for the R workstream (Reliability, Performance and
Release). It is not a backlog: criteria live in `docs/progress.json` (R01–R03),
`docs/FULL-TEST-RELEASE.md` (FR-R02) and GitHub.

## Scope and mandate

- **Scope:** R01 installation and accessible recovery, R02 long-term stability
  and performance budgets, R03 reproducible release and maintenance; system-wide
  performance methodology. R does not own compositor (U), drivers (H),
  storage (S), network (N), security (B) or SDK/apps (A) source: R delivers
  measured bottleneck analyses and agrees one writer with the owner.
- **Merge:** R owns its pull requests up to a protected squash merge with the
  expected head and verification on `main` (`ADR-SPECIALIST-TEAM-20261125`
  item 2, merged with #527). Merge order is coordinated with the PR guard. No
  force-push, admin bypass, direct `main` push or weakened test.
- **Budgets:** tier 1 targets are binding since `ADR-R02-L1-BUDGETS-20261127`
  (project owner). Profile cells are frozen before each measurement and are never
  relaxed after a failed measurement.

## Current checkpoint (9 December 2026)

This section supersedes every section below where they conflict; the live
resume pointer is the latest `HANDOFF R` comment on
[#530](https://github.com/BaryonOS/BaryonOS/issues/530). Score 46/100; no
criterion is claimed.

- **Queued:** [#749](https://github.com/BaryonOS/BaryonOS/pull/749) FR-R02
  preregistration, [#929](https://github.com/BaryonOS/BaryonOS/pull/929)
  FR-R01/FR-R04 inputs and VM-FR probe,
  [#940](https://github.com/BaryonOS/BaryonOS/pull/940) R03 item 1 SBOM
  generator.
- **Stacked branches (no PR yet):** `r/r03-crate-licences-20261209` (R03
  item 2 part 1: hash-verified registry crate licences and the two font
  atlases), `r/r03-bundle-sbom-20261209` (R03 item 3: `--bundle` SBOM of the
  Windows QEMU test bundle) and `r/r03-tools-fonts-20261209` (R03 item 2 rest:
  build tools as the exact versions the repository pins, the hash-pinned
  Python packages, a fail-closed check that no tracked `package.json`
  declares Node packages, and every tracked font file bound by SHA-256 to
  `ui/design/fonts/FONTS.md` with its OFL 1.1 notice) and
  `r/r03-quantum-licences-20261209` (R03 item 2, last part: the
  `experiments/quantum/third-party/` licence texts bound offline to
  `docs/legal/quantum-third-party.json`). Draft PRs open in that order after
  #940 lands.
- **Next:** after #929, the VM-FR `--memory-mib {2048,8192}` option as a draft
  PR; R03 item 3 rest after J's repair spec. #825 stays NO-GO until option A.
- **J review gate for R03 item 3** (agreed with J, 9 December 12:06Z): J's
  election record cites the registry licence record by its SHA-256 on main
  after landing (signal J if it differs from `76d2cd3f…`). For the reissued
  OVMF-only bundle R delivers the exact file list with SHA-256, the strace
  open-set as a raw log (basis for "no SeaBIOS access"), and the OVMF version
  that actually ships; a version other than 2024.02-2ubuntu0.10 makes J redo
  the J-20 module and licence reconciliation for that binary. The Linux-host
  OVMF-only run used the host's OVMF 2025.11, not the bundled build.
- **Budgets:** tier-1 targets are binding (`ADR-R02-L1-BUDGETS-20261127`);
  profile-bound technical budgets are delegated to R with the recorded
  consultations, frozen before each measurement and never relaxed after a
  failed one. VM evidence is not physical evidence.
- **R02-L1/U02 with U:** first frozen cell agreed on #530
  ([c7550164843](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7550164843)):
  KVM regression guard, five interactions, p95 ≤ frozen baseline p95 × 1.10,
  n ≥ 30, baseline from the same host class and workload and never re-recorded
  after a failure. Numbers wait for K's ≤ 1 ms guest clock.
- **Owner decisions of 9 December** ([#667 c7550151239](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7550151239)):
  item 3 (owners J and R): the distribution pause stays; J and R prepare
  licence texts, notices, the exact Corresponding Source and source access,
  check existing distributions and repair any shortfall, and investigate an
  OVMF-only bundle; no new distribution before J has reviewed the bundle.
  Item 4 (owner J): Apache-2.0 is elected for genuinely dual-licensed crates
  where allowed, verified per component by J; R's registry licence record is
  input to that review, not the election itself. Netherlands establishment
  jurisdiction; project licence unchanged.

## Roadmap golf checkpoint (2 December 2026; historical)

This section supersedes the state sections below where they conflict. Main is
`6d1cfe01`; score 43/100. Plan: #667 (one criterion at a time; every PR closes a
box; formal acceptance only by the PR guard).

- **Active criterion:** U02 with U (wave 1), then R02. R owns U02-3 (frozen KVM
  protocol, #681) and U02-3b (KVM diagnostic measurement and gap analysis).
- **Checklists:** GOLF R02 #667 issuecomment-7341984541; GOLF U02
  issuecomment-7341992417 (U); K's timestamp is GOLF K-KERNEL box K5
  (issuecomment-7342017252: 1 ms quantum, compositor-only consumer, explicit
  error instead of a 10 ms fallback).
- **Finding:** per `ADR-R02-L1-BUDGETS-20261127` only physical input-to-display
  measurement is product evidence, so U02's budget clause shares the reference-PC
  owner lever with R02 and H02–H06. Exact needs went to G (#667 owner package).
- **Open R PRs:** #675 (step 0 rows R01–R03 and this pointer); #681 (U02-3
  protocol, U review requested); #661 parked as draft, Project Blocked, one
  valid open P2 thread (title-bar controls on retired windows), native leaf
  fixture missing.
- **Abandoned WIP:** detached worktree `r02-leaf-fixture` at `0766cfde`; its diff
  equals `<scratch>/r02-589-fixture.patch` (SHA-256
  `3f57573a…c5f`). Rebuild on the then-current head if R02 row 3 resumes.
- **Next:** land #675 and #681; then the runner repeat mode (protocol section 6)
  once K5 and U02-2 are scheduled.

## Output-path follow-up (27 November 2026, 20:26Z UTC)

#632 landed as `3009755b`; the landed tree matched the merge of its parent and
reviewed head. A late Graphify finding identified a relative output-directory
failure in the diagnostic rerun script. This branch resolves the new directory
before changing worktrees and adds a stubbed path regression. The original
reports and hashes are not altered; this does not accept R02.

## Review checkpoint (27 November 2026, 19:44Z UTC; historical)

The following corrects the 15:42Z #530 handoff and supersedes conflicting
measurement interpretations below. The authoritative live handoff remains
[#530 issuecomment-7222389965](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7222389965);
the bundled #632 update carries this checkpoint.

- R02-L1 was decided by the project owner in #530 issuecomment-7219541052.
  The 13:14:07Z acceptance rule assigns formal acceptance and score increases
  to the PR guard. The 13:37Z standing mandate covers continuous runtime
  optimisation. Re-baselining solely after #602 is dropped; candidate-specific
  measurement remains required. Score 43/100 is unchanged.
- The diagnostic REPLY share is instrumented only; its uninstrumented value
  and the compositor attribution are unknown. D3 started with two other QEMU
  processes and is not an exclusive performance comparison. Five phase proxies
  are tabulated in the #632 diagnostic README. Local review changes also make
  absent reports visible and prevent a rerun overwriting original evidence.
- #642 landed as `c5867e45`. This branch incorporates main `73fa43d9`, moves
  the R02 ADR to slot 632 and carries the review corrections. Hosted checks,
  review-thread resolution and the pre-merge check remain required on the
  pushed head; no enqueue on DIRTY or BLOCKED.
- K's #602 remains at `bb1f48df`; K's 16:20:56Z #614 checkpoint reports
  local fix `ef42cb18`, with network and L4 validation in progress. KVM A/C
  for #602 awaits the final pushed K head and the shared QEMU slot. K-10
  concerns finer guest timestamps; K-11 concerns IPC message/tile transfer.
- Next diagnostic: after coordination with K and a clear slot, prepare and
  pre-register a client-only probe using a separate disposable checkout, with
  no R changes to kernel-owned source, and verify KVM access before A/B.
  Local KVM, 10 ms guest ticks and host observation proxies are not hosted,
  physical or tier 1 acceptance evidence.

## Current state (27 November 2026, 11:41Z UTC; historical baseline)

Live state is the newest comment titled "HANDOFF — Specialist R" on
[#530](https://github.com/BaryonOS/BaryonOS/issues/530); this section is the
durable baseline. Every fact below can be checked in the repository or on
GitHub. Local scratch paths are optional additions and are not needed to
resume.

- **Task and outcome:** R02 performance work on the native window session.
  Candidate (1), the SUR1 reply wait with `ipc_wait`
  ([#603](https://github.com/BaryonOS/BaryonOS/pull/603), `ae0fbd5a`), and
  candidate (2), the compositor clock once per pass
  ([#578](https://github.com/BaryonOS/BaryonOS/pull/578), `8033e2dd`), have
  landed. Candidate (3) belongs to Specialist K
  ([#602](https://github.com/BaryonOS/BaryonOS/pull/602)). R02 stays open on
  #530; no criterion is accepted (43/100 unchanged).
- **Invariants and boundaries:** R writes no `kernel/` path. Compositor,
  `ui/native/` and `docs/handoffs/UI-U/*` belong to U. Budgets are candidate
  values until R02-L1 has a project-owner decision *(superseded: that decision
  exists, see `ADR-R02-L1-BUDGETS-20261127` and the current checkpoint above)*
  and are never relaxed after a failed measurement. A native pass is `raw_qemu_exit` 33 plus `passed` true
  in the report; local KVM or TCG runs are not hosted acceptance. No
  force-push, admin bypass, direct `main` push or weakened test.
- **Owner and write set:** Specialist R. `ui/surface-protocol/`,
  `sdk/runtime/` (transport and reply wait), the performance paths of
  `sdk/examples/{materiaal,window-session,calculator}` with U as reviewer,
  new `docs/verification/r02-*-<date>/` directories,
  `docs/progress/assessments/<date>-r02-*.json`, R02 notes in
  `docs/implementation/VM-HARDWARE-AND-PERFORMANCE.md` and this file.
  Lead-owned files (`docs/DECISIONS.md`, `docs/PROJECT-STATE.md`,
  `docs/progress.json`, generated views) change only with the owner-decision
  source in the pull-request body.
- **Repository state:** `BaryonOS/BaryonOS`, `main` at `4c83f304` (#615).
  This file changes on branch `claude/r02-progress-rows-20261127`; no other R
  branch carries unmerged or uncommitted work.
- **Project rules (project owner, 27 November 2026):** every R pull request,
  documentation and handoff pull requests included, carries its labels,
  milestone, Project #5 fields, a `Refs #530` link, a D3 assessment in
  `docs/progress/assessments/<date>-<slug>.json` and, in its body, the
  criteria it touches and the evidence behind any progress claim; a merge is
  not acceptance. As criterion owner, R keeps the `delivery_review` rows of
  R01–R03 in `docs/progress.json` current without separate permission: own
  rows only, rubric, weights and acceptance unchanged, date and commit in the
  row text, the global snapshot `date` and `source_commit` untouched, then
  `python3 tools/progress.py --write` and `--check`. Evidence files that are
  absent at that `source_commit` are cited as GitHub blob URLs pinned to a
  `main` commit that contains them; relative paths would render as broken
  links. Formal criterion acceptance and every score increase belong to the
  PR guard (project owner, 27 November 2026, 13:14:07Z). Once all acceptance
  conditions of an R criterion are met and the required independent
  verification is complete, R reports the criterion ID and evidence links to
  the guard; R never changes the score itself.
- **Decisions and sources:**
  - Materiaal RX code budget 176 KiB (`0x2C000`): project owner, 26 November
    2026, recorded in #530 issuecomment-7204938267 and reconfirmed in #603
    issuecomment-7216389420. Whether ADR-MATERIAL-LIBRARY-20261102 keeps the
    in-place edit or receives a dated amendment is the lead's decision.
  - SUR1 reply deadline of 150 PIT ticks with three clock relations (client
    waits until `wait_start + 150`; compositor expires a staged tile at
    `now >= begin + 200` and an undeliverable reply at `now - start > 200`):
    U, #589 issuecomment-7213649852.
  - Condition (c) is "no new frozen end state compared with `main`";
    live-compositor recovery is U's follow-up #589.
  - Merges: R enqueues its own merge-ready pull requests in the merge queue
    (`ADR-MERGE-DELEGATION-20261123`, `ADR-SPECIALIST-TEAM-20261125`) after
    the pre-merge check: merge state CLEAN or BEHIND, no auto-merge request,
    no unresolved thread, no queued or running workflow on the head. Never
    `gh pr merge` on BLOCKED. Non-blocking review comments are answered and
    resolved without a push and logged as follow-ups on #530.
- **Last actions and evidence:** #603 landed on 27 November 2026, 11:39:25Z;
  the tree of `ae0fbd5a` equals `git merge-tree --write-tree 8d079547
  259de38b` (`9c63aff4`), so the landed content is the reviewed head
  `259de38b`. Hosted CI on that head: 59 passed, 0 failed; U's GO is #603
  issuecomment-7216249763. Local evidence with commands, exit status and
  report hashes: `docs/verification/r02-sur1-ipc-wait-20261127/`. A Graphify
  note on the clock relations and the recover build-directory pitfall was
  submitted on 27 November 2026 and awaits review (no record id yet);
  Graphify is optional context.
- **Not run:** hosted runs beyond the pull-request CI, WHPX, SMP profiles,
  physical hardware, guest-side or scanout timestamps; no R02-L1 budget
  evaluation.
- **Risks and questions:** the 50-tick deadline margin assumes that the
  Begin-to-wait gap and the compositor pass skew stay below 50 ticks; the
  hosted worst reply latency is an estimate (about 20 ticks). #545 (U): probe
  observation gap behind rare `calculator-restored` timeouts. Owner question:
  R02-L1 budget values. Lead question: ADR in-place edit or amendment.
- **Next safe action:** #602 is on hold (#602 issuecomment-7218963989), so
  the re-baseline waits. When #602 lands or is withdrawn and K has released
  the shared QEMU slot (K posts on #530 or #602), announce R's slot on #530,
  re-baseline five KVM window sessions on the new `main` in a new
  `docs/verification/r02-*-<date>/` directory and rank the next bottleneck.
- **Acceptance commands and evidence limits:** the `host-checks` and
  `native-window-session` jobs in `.github/workflows/native-window-session.yml`;
  `python3 -B tools/run_window_session.py --clipboard --workspace --timeout
  1800` (scale 1 and 2; `NOS_QEMU_ACCEL=kvm` only for local A/B);
  `python3 -B tools/run_materiaal_probe.py --case normal|keyboard|recover`
  (always TCG; recover only in the same `NOS_BUILD_DIR` as its passing normal
  parent, and build directories inside the checkout). Host phase times sit on
  the runner's 0.2 s screendump grid; local runs on a shared host are not
  hosted or physical evidence.
- **Resume check:** verify branch, HEAD, `git status --short`, open R pull
  requests and the newest #530 HANDOFF comment before writing; never redo
  work whose evidence is bound to a landed head. Before any A/B, no other
  QEMU process may run and K must be informed.
- **Optional local additions:** raw reports, logs and scripts of the last
  cycle (`ab7.sh`, the `native-20261127/` runs) stay in R's local scratch
  directory; their SHA-256 values are in the evidence directory.

## History (closed cycles)

The sections below record completed cycles. Local paths in them point to
optional raw data on R's host; their conclusions are repeated in the linked
evidence directories and pull requests.


## Verified findings (source inspection, 25 Nov 2026, `5846e1fb`)

- `docs/implementation/VM-HARDWARE-AND-PERFORMANCE.md` is stale on rendering:
  the bounded SUR1 batch it calls "only a proposal" exists since `380111b6`
  (2 Nov): `sdk/examples/compositor/src/main.rs` drains up to 8 messages per
  turn; `Operation::Retain` (retained tiles) exists in `ui/surface-protocol`;
  the kernel has SMP (`kernel/src/m2/smp.rs`, `tools/run_smp.py`).
- Still open on the rendering path (to be ranked by measurement): one tile
  per client `paint_step`, one acknowledgement per tile, unconditional
  `yield_now` at the end of every compositor turn.
- `run_window_session.py` phase times are host/QMP/screendump intervals with
  0.2 s polling, not guest or scanout latency; pair them with the guest
  counters the compositor exports.
- SMP deadlines: ADR-082 is a proposal; do not change any SMP deadline
  without an explicit owner decision.

## Baseline result

Five KVM runs passed; evidence in
`docs/verification/r02-window-baseline-20261125/`. Dominant cost: 14–15
full app-body repaints (~1785 SUR1 tiles each) per run; the matching phases were observed at 0.84–0.92 s
(input to first matching screendump) on `-smp 1`. QEMU host CPU time is
0.88–0.91 of wall time (host-process accounting; guest utilisation and idle
behaviour were not measured). The runner's 0.2 s
screendump retry quantises latency; exact timing needs per-attempt
timestamps (local diagnostic patch only, not committed).

## Writer agreement with U (25 Nov 2026)

R is the single writer for changed-region repaint in the Materiaal client
paint path, in its own PR. Write set: `sdk/examples/materiaal/src/*` and new
R-owned test files under `sdk/examples/materiaal/tests/`. Until #523 merges,
do not touch `sdk/examples/materiaal/tests/chain.rs`,
`ui/native/src/controller.rs` or `docs/handoffs/UI-U/*`; after #523 lands,
merge `main` once before pushing. U acceptance: (1) full repaint remains the
fallback on layout/size/theme change, focus/selection-ring change and the
read-only/error banner (U03 refusal stays visible); (2) negative test with a
mutation control: one changed region, all other tiles byte-identical, the
changed tile correct; (3) materiaal host suite, clippy, fmt green; native
materiaal-probe normal and recover with raw exit 33 (readonly phase still
ERRORS 1, SAVE_ACKS 0); (4) A/B on the same host in a new verification
directory. Request U review (UI/a11y); U does not merge. R updates
`docs/implementation/VM-HARDWARE-AND-PERFORMANCE.md`.

## Fix in progress (25 Nov 2026, checkpoint 12:30Z)

- Branch `claude/r02-dirty-repaint-20261125` (worktree
  `<worktrees>/r-dirty`), head `cceeb461`, not pushed.
  Base `3b9a94c5` (identical Materiaal `lib.rs` to `origin/main`).
- Change: in retained mode the existing sparse scan RETAINs runs of tiles
  whose rendered bytes match the digest cache (render every tile, RETAIN on
  match; no separate full-repaint trigger). Gates: complete frame
  (`damage_valid`), retained base present, never the last tile; a
  superseded partial frame disables it until the next complete frame. Blits
  are acknowledged within the same step, so no in-flight tile escapes that
  check. Native `.text` stays under the 0x28000 assertion; do not add a
  separate probe renderer (it overflowed by 99 bytes).
- Host: suite, clippy, fmt green; `tests/retained_digest.rs` fails on the
  base `lib.rs` (1608 tiles for a one-character edit) and passes on the fix.
- Local KVM A/B (`<scratch>/ab2/`, head `5cd55d1c`,
  load average 3.3–9.3, host-side latencies on the 0.2 s retry grid):
  10/10 window sessions pass raw 33; duration A 26.55–28.16 s (median 26.83),
  B 21.83–22.99 s (median 22.74). Many phases drop from ~0.85 s to ~0.25 s
  (summary in `r/ab2/summary.txt`). No QEMU CPU figure in these reports.
- Materiaal probe normal: raw 33 on the fix.

## Update 25 Nov 2026, 13:30Z

- Fix head `a155749c` (local): superseded-frame fallback narrowed to
  `stale_below` (tiles a superseded partial frame may have blitted); new test
  `input_lost_banner_sends_exactly_the_changed_tiles` (exact changed-tile
  count, banner on screen); both new tests fail on base `lib.rs`.
- Acceptance items (1) and (2) above are superseded: on 25 Nov 2026 U
  accepted retain-by-exact-digest in their place (cache updated only after
  the blit acknowledgement; `stale_below` until the next complete frame;
  `surface_failed` and per-epoch geometry; the banner test). Focus or
  selection-ring, theme, layout, size and banner changes take no separate
  full-repaint trigger: every tile in the scan is rendered from the current
  view, and any tile whose bytes differ from the cached on-screen digest is
  blitted, so such a change is never retained. A scale or theme change that
  alters most tiles therefore re-sends most tiles; a resize means a new
  surface epoch with an empty cache. Covered by `tests/retained_digest.rs`
  (layout change with a superseded partial frame; input-lost banner with an
  exact changed-tile count). U reviews the code in the fix PR.
- Recover: fails on `main` until #523 (C7, #449). After #523 lands, merge
  `main` once and run U's sequence: build `native-system-materiaal-probe`,
  `run_materiaal_probe.py --case normal --qmp-transport pipe --timeout 240`,
  then build `test-system-materiaal-recover` and `--case recover --parent
  <normal run dir>`. Normal-only is not acceptable for merge; draft with
  recover Not run is fine.
- `document-menu-cancelled` (A ≈0.03 s, B ≈0.5 s at `5cd55d1c`): the phase
  injects Shift+F10 then Esc. A never finishes the menu frame before Esc
  supersedes it; B presents the menu and then fell back to a full repaint.
  Must appear as a finding in the PR. Rerun on `a155749c` in
  `<scratch>/ab3/`.
- Side finding (pre-existing on `main`, U's code path): input loss on an idle
  view triggers no repaint, so the InputLost banner appears only on the next
  view change.

## Update 25 Nov 2026, 14:10Z

- Fix head `c3721894` (local): the superseded-frame exclusion now covers only
  the hull of tiles that frame actually blitted. New test
  `superseded_partial_frame_tiles_are_resent_even_when_unchanged` fails with
  the exclusion removed (receiver refuses the RETAIN: `Err(Grid)`); the older
  supersede test did not cover this.
- `document-menu-cancelled` explained by guest counters: on the fix the
  menu-open generation is superseded by Esc after its menu tiles were already
  blitted (GEN 24→26, one completed frame); the base never reached those tiles,
  so its ≈0.05 s only shows that the expected image equals the pre-input one.
- `ab3` at `a155749c`: B2 timed out in `calculator-restored`. Corrected 26 Nov:
  the serial log shows the Calculator in its expected state (focus 1,
  EVALUATIONS 2) and the compositor at its final commit count; suspected cause
  is a probe observation gap, tracked in #545 (see the 26 Nov update). The log
  alone does not exclude a guest stall after the final commit. Base: 20/20
  passes over three batches; fix: 11/12. Treat as an open regression signal
  until the final 10+10 batch (`r/ab4`, `--timeout 240`) is read.
- #526 is green at `b59c1294`; update it from `main` once, after #527, then
  merge. Do not push #526 before then (each push restarts its CI).

## Update 25 Nov 2026, 15:00Z

- Draft PR #540 (`claude/r02-dirty-repaint-20261125`), pushed head
  `44ec9722`: metadata verified by the PR guard (M11, enhancement, Refs #530,
  Project In Progress/UI/Feature). U review posted (issuecomment-7163393499):
  no UI blocker; merge condition remains recover after #523.
- Local commits `ddd7de58`, `6bdd50c1`, `2609e752` (not pushed) address U's
  non-blocking points and two CodeRabbit doc findings (final-tile claim
  scoped to the digest scan; one transaction per `paint_step`, up to four per
  `step_interactive`):
  reset `blitted`/`stale` in `rebind_presentation`; FNV-1a collision limit
  named as an evidence limit in the A/B README. Host suite (40 chain + 4
  retained_digest), clippy and fmt green.

- 16:40Z: hosted native-scale1 failed at `workspace-selected` on `44ec9722`:
  a harness paint race (base never presented Material's focus-lost banner).
  With U's approval, the gate fix `0797f42d` (wait for latest Material GEN,
  exact match against new oracle `initial-focus-lost`; interim until #541)
  was pushed with the review commits. Local `--workspace` scale 1/2, fix and
  base: raw 33. U review of `0797f42d` requested.

## Update 26 Nov 2026

- Session "BaryonOS - Specialist R" resumed the R workstream after a
  context clear and is registered with the PR guard.
- #526 merged 25 Nov 14:36:38Z as `af0c6f72` (squash of `c02dbded`).
- #540 merged 26 Nov 19:49:56Z as `ffea3883` through the merge queue (squash of
  `588a4ba3`; all 13 PR files identical).
- #540: one `main` merge (`55eeccc7`, includes #523) at `e55e71ac`.
  materiaal-app `.text` 0x27eb3 (< 0x28000). Materiaal host suite green
  (3 unit, 41 chain, 4 retained_digest, 2 semantic_actions); clippy (host
  and native `x86_64-unknown-none`) and fmt green; ui/native 139 passed
  (2 ignored), clippy and fmt green. Native materiaal-probe normal and recover
  raw 33 under the runner's fixed QEMU TCG profile (recover readonly phase:
  ERRORS 1, SAVE_ACKS 0; end: DISK_WRITES 0, DISK_FLUSHES 0). Use the repo
  toolchain 1.100.0: `+1.90.0` fails on kernel-core (`atomic_try_update`).
- `sdk/examples/materiaal/verify.py` is stale on `main` (expects 20 host
  scenarios, 50 run) and no workflow calls it; run its cargo commands directly.
- `calculator-restored` timeout: suspected probe observation gap (#545, owner
  U). `kernel/src/m2/m3/window_session.rs::snapshots` omits the completed-frame
  words 464/480 from `activity`, and window-session answers RETAIN without
  counting a commit, so a frame completing on RETAIN after the last sampled
  commit is not reported. The log is consistent with this but does not exclude
  a guest stall after the final commit. Pre-existing on `main`.

## Re-baseline after #540 (26 Nov 2026, `ffea3883`)

- Five local KVM window sessions: 5/5 raw 33, median 19.50 s (26.93 s before
  #540); slowest phases are whole-screen changes (`reopened` 0.70 s, `editor`
  0.68 s, `list` 0.65 s). Evidence: `docs/verification/r02-window-baseline-20261126/`.
- The window-session profile runs `window-compositor`
  (`sdk/examples/window-session`), not `sdk/examples/compositor`; earlier
  notes in this file about the latter's 8-message batch and per-turn
  `yield_now` do not describe this profile.
- Verified in source: the SUR1 client keeps one tile in flight and spins
  receive/`yield_now` for each reply (`ui/surface-protocol/src/client.rs`
  `receive_reply`); on the single-CPU path every kernel entry ends in a
  round-robin `select()` that never continues the caller
  (`kernel/src/m2/m3.rs`). Estimate only: about 40–50 kernel entries per full
  tile, about 0.35–0.39 ms per tile host-side.
- Candidate changes and owners: (1) client blocks with `ipc_wait` for the reply
  (`ui/surface-protocol`, runtime transport; U); (2) window compositor reads
  the clock once per turn (`sdk/examples/window-session`; U); (3) single-CPU
  scheduler continues the caller after ordinary system calls
  (`kernel/src/m2/m3.rs`; kernel owner, needs an explicit decision).

## Candidate (2) in draft PR #578 (26 Nov 2026)

- `5aedee77` makes the window compositor read the clock once per pass instead
  of once per message and per reply flush (`sdk/examples/window-session`
  only; activity/commit counting and reporter words 464/480, which belong to
  U's #545, are unchanged). U reviewed it without blockers; the comment-only
  review fix leaves the kernel ELF byte-identical.
- Local KVM A/B against `ffea3883` (5+5 runs, not hosted): all runs raw 33 and
  passed; `reopened` 0.72 → 0.43 s, `list` 0.67 → 0.42 s, `editor`
  0.65 → 0.40 s (medians); run duration 19.25 → 17.21 s. High-contrast frames
  are identical; the frames that differ are focus-switch captures that also
  vary on `main`. Materiaal normal, keyboard and recover pass on B. Evidence:
  `docs/verification/r02-compositor-turn-ab-20261126/`.

- #578 landed as `8033e2dd` through the merge queue (26 Nov 2026, 21:54Z);
  all 17 files are identical to the reviewed head `60dcad68`.

## Candidate (1) record (26–27 November 2026, landed in #603)

1. Candidate (1) as a separate PR (branch `claude/r02-sur1-ipc-wait-20261126`,
   cut from `8033e2dd`): the SUR1 client waits with `ipc_wait` for the reply
   (`ui/surface-protocol/src/client.rs` plus a default method on the runtime
   `Transport` trait). Materiaal uses a poll budget of 100 000, so one 1-tick
   wait per budget step would raise the worst case to about 1000 s. U agreed
   (26 Nov 2026, 21:57Z) to one absolute reply deadline per `receive_reply`
   of 100 ticks (1 s, half the 200-tick stage deadline, so the client error
   comes first), the iteration budget as the second bound and the existing
   `yield_now` path below ABI 1.10. U's review conditions: (a) record today's
   worst reply latency in ticks in the native `calculator-restored`,
   `recovered` and `workspace-selected` runs; if it exceeds 10 ticks, use
   200 ticks and justify it; (b) a negative test where a never-answering
   reply endpoint gives Delivery within the deadline plus one pass, without a
   hang; (c) after a Delivery error the window does not freeze and the app
   follows the existing recovery or InputLost path (serial marker until the
   banner in #541).
   Status (26 Nov 2026, 22:27Z): implemented locally with host tests for (b).
   The candidate links Materiaal `.text` at 164355 bytes, above the 160 KiB
   linker budget (main: 163507 bytes). That budget is Materiaal's own
   (ADR-MATERIAL-LIBRARY-20261102), not a kernel quota (kernel `user::parse`
   allows 2016 image pages; Materiaal uses 164). On the project owner's
   decision the budget is 176 KiB (`0x2C000`); the native
   `native-window-session-probe` build and the ELF policy test pass locally.
   Calculator (84118 of 131072 bytes) and window-session stay within budget.
   Open: (a), (c), native runs and A/B with K; U is informed of the budget change.
   U decisions (27 Nov 2026, 08:24Z and 08:30Z): (c) is relaxed to "no new
   frozen end state compared with `main`"; live-compositor recovery moves to
   U follow-up #589. (a): measured worst replies were KVM 3, local TCG 8
   (scale 1) and 7 (scale 2) ticks; hosted is estimated at ~20 and ~12. The
   deadline is therefore 150 ticks, not 100, and not 200: the compositor
   expires a staged tile at `begin + 200` and an undeliverable reply after
   `start + 200` on its pass clock, so 150 keeps the client's Delivery error
   50 ticks ahead, assuming the Begin-to-wait gap and pass skew stay below 50
   ticks. A Materiaal host test covers a blocking surface that never replies.
   Status (27 Nov 2026, 10:33Z): on `16071bdc` the local native runs (TCG
   scale 1 and 2, Materiaal normal, keyboard and recover) are raw 33 and
   passed, and a local KVM A/B against `main` `20d9089f` (5+5, CI flags)
   gave a run median of 36.86 s against 37.60 s with an unchanged recovery
   path (`docs/verification/r02-sur1-ipc-wait-20261127/`). Next: the project
   owner's approval for the first push, then a draft PR (Limits: #589).
   Landed on 27 November 2026, 11:39:25Z, as `ae0fbd5a` (#603).
2. Candidate (3) (single-CPU scheduler continuation) belongs to Specialist K
   (project-owner decision, 26 Nov 2026, 21:25Z). R does not write `kernel/`
   and supplies window-session A/B measurements on request.
