# Workstream A handoff (Applications, SDK, Installation and Ecosystem)

Durable, tool-neutral handoff for criteria A01–A04. Any agent can resume from
this file plus the live HANDOFF comment it links to. It does not depend on chat
history, private memory or a specific MCP; Graphify is optional context. Local
paths are optional convenience only.

- **Live state:** the newest comment beginning with `HANDOFF A` on issue #536.
  The current one is
  https://github.com/BaryonOS/BaryonOS/issues/536#issuecomment-7544734780.
- **Last updated:** 2026-12-09 (UTC), main 0c1a0375 (see "State 2026-12-09"
  below; the live HANDOFF comment wins over this file).
- **Role contract:** `.agents/roles/specialist_a.md` on main is current. The
  G-owned correction (C1) landed as #836 `6c052f17`: A writes only the
  `delivery_review` rows of A01–A04 (ADR-PROGRESS-OWN-ROWS-20261127), and the
  A04 engine choice is settled by owner decision D below. C1 is resolved.

## Resume procedure

1. Verify `git fetch`, the branch, HEAD, `git status --short`, any open A PRs
   and the merge queue. Search widely, because a PR may say `Part of`, `Refs`
   or only name a criterion: `gh pr list --state open --search "536 in:body"`
   plus `gh pr list --state open --search "A03 OR A02 OR A04 in:title"`.
2. Compare them with the live HANDOFF comment. Never redo work that has a
   landed SHA.
3. Read the root `AGENTS.md`, the `AGENTS.md` files of the directories you
   change, `docs/handoffs/A/T2C-SPEC.md` and `docs/FULL-TEST-RELEASE.md`.

## Ownership and write set

- **Owner role:** Specialist A. Coordination goes through the PR guard role;
  `.github` changes go to the CI owner (#494).
- **A writes:**
  - `sdk/examples/task-grant-broker/**`;
  - the A03 kernel profiles `kernel/src/m2/m3/task_grant.rs` and
    `kernel/src/m2/m3/task_grant_volume.rs`;
  - in `kernel/Cargo.toml`, only the task-grant feature lines;
  - in `kernel/src/m2/m3.rs`, only the task-grant `cfg` lines;
  - `tools/run_task_grant.py` and `tools/build_task_grant_volume.py`;
  - the A lines in `tools/build.py` and `tools/run.py`;
  - `docs/handoffs/A/**`;
  - `sdk/app-management/**` for the A02-T2 host model (owner extension,
    claimed files in #536 issuecomment-7227073471);
  - A assessment files under `docs/progress/assessments/`.
- Report the kernel write set on #536 before committing under `kernel/`. S and H
  own `volume.rs`.
- **A also writes** its own A01–A04 `delivery_review` rows in
  `docs/progress.json` and the views `progress.py --write` regenerates (owner
  decision 27 Nov ~12:50Z, below).
- **Never edit:** `.github/**`, any `AGENTS.md` or `CLAUDE.md`, other
  criteria's rows, the `delivery_review` header date and source_commit, scores,
  `docs/PROJECT-STATE.md` or `docs/DECISIONS.md`.

## Mandates and decisions (with source)

- **Merge delegation:** A squash-merges its own PRs. Sources:
  ADR-MERGE-DELEGATION-20261123, extended to A by ADR-SPECIALIST-TEAM-20261125
  clause 2 (#527, 9cc1b86f).
- **Autonomous merge queue** (project owner, 26 Nov; ADR in #576): A enqueues its
  own merge-ready PR through GraphQL `enqueuePullRequest` with
  `expectedHeadOid`, and only when all of the following hold:
  - mergeStateStatus is CLEAN;
  - autoMergeRequest is null;
  - there are 0 unresolved review threads;
  - no run is in progress or queued on the head.
- **Merge prohibitions:** never `gh pr merge` on BLOCKED (it silently enables
  auto-merge); never `--admin`; never auto-merge.
- **Review scope stop:** a non-blocking review point is answered, resolved and
  recorded on #536 without a push. Real blockers get one bundled push.
  Infrastructure failures get one rerun only.
- **T2c-3 exit notification:** the project owner chose option A
  (reply-endpoint closure) on 25 Nov 2026 and confirmed it on 27 Nov as final
  (never re-ask). It is recorded in `docs/handoffs/A/T2C-SPEC.md`. The
  capability-core pin landed as #579 (95553a22). The product path is built with
  K on the existing capability lifecycle; no general kernel event channel.
- **Own progress rows** (owner, 27 Nov ~12:50Z, via the PR guard; #536
  issuecomment-7218586123): A keeps its own `delivery_review` implementation
  and verification rows current without per-update permission. Conditions:
  current source-bound evidence, rubric and weights unchanged, header date and
  source_commit unchanged (date and sha go in the row text), `progress.py
  --write` then `--check`, a D3 assessment. Evidence paths render at the header
  commit, so link files that are newer as blob URLs pinned to a commit.
- **Criterion acceptance** (owner, clarified 27 Nov 13:14Z, guard log): A
  delivers the evidence. When all acceptance conditions and the required
  independent verification are met, A reports the criterion ID and evidence
  links to the PR guard. The guard does the formal acceptance and the score
  change. A never changes a score.
- **A02–A04 decisions** (owner, 27 Nov ~13:30Z; #536
  issuecomment-7219526385). These are binding; do not re-ask.
  - A02-T2: durable authenticated source registry.
    - Uses a B-managed freshness-anchor domain on TPM, separate from release,
      TLS and user keys.
    - A bounded add, rotate and revoke capability.
    - Transactional, fail closed.
    - Revoking a source blocks only new installs and updates.
  - A02-T3: GO with K and B. Uses a one-shot `AuthorizedImage` capability.
  - A03: build with K; coordinate the trusted dialog with U.
  - A04-T2: BR0 comparison of Chromium and Gecko. Chromium by default; the
    final choice is A's, in consultation with B, N and G.

## Per-PR progress duties (owner, 27 Nov)

Every A PR carries its own:
- labels, milestone and Project #5 fields (Status, Subsystem, Work Type), plus
  the final status;
- `Part of #N` or `Refs #N`;
- a D3 assessment in `docs/progress/assessments/<date>-<slug>.json`, also for
  docs and handoff PRs;
- source-bound evidence;
- an update of this file.

The PR body names the functionality and acceptance criteria it touches, and the
evidence that carries any progress claim. The score rises only for a fully
accepted criterion; a merge is not acceptance. A missing assessment is repaired
in the next own PR.

## Criteria status

| Criterion | Status | Ledger |
|---|---|---|
| A01 SDK and API | accepted | — |
| A02 install/update | open | A02-T1 verified (host); A02-T2 host fixture: single-source anchor model #650 `2178486c`, multi-source revocation fence #867 `8b2b48e2` (B bounded GO issuecomment-7407496805 on #867); native domain-2 anchor not available (B issuecomment-7405673396: only TEST domain-0 `0xB0` read landed as #862 `39b0b804`; `0xB1` extend in B's #870); A02-T3 GO with K and B (owner 27 Nov), no ADR yet |
| A03 permissions | open | T1 host core verified; T2a #531 aa6d1c70; T2b #535 a004e3dc; T2c-1 #583 28e7ee1a; T2c-3 pin #579 95553a22; T2c-2 #593 7ee91d92; T2c-3 exit/fault retirement #635 2f9df421; trusted dialog: interface draft issuecomment-7219926332 with U, B and K design GO; session-principal binding specification `A03-SESSION-PRINCIPAL-SPEC.md` (GOLF A03 box 1, #667 issuecomment-7341956645) landed as #680 `9c9db341` with K, U and B GO (box 2); dialog-route freeze `A03-DIALOG-ROUTE-SPEC.md` (part of box 6): U and K delta reviews folded in (verdict 2 = explicit user deny; K native-step dependency in §9); U, K and B delta reviews folded in (D20, D21 added); slice 1 (dialog route, session-bound grants, TEST) #841 `d4c61496`; GOLF-3 box 3 receipt #846 `6c4e2ac6`; n5 commit predicate #854 `caa6d416`; uncounted cool-down pin #855 `a577f9a0` (closes B's n-a from the #854 review). Open: K's KS stack #853 (draft), U's box 4 #844 (draft, I4c/I7/I8 open per U issuecomment-7544558904), H box 9 (manifest issuecomment-7391111633 at `d4c61496`) |
| A04 everyday apps | open | BR0 desk comparison `docs/handoffs/A/BR0-DESK-COMPARISON.md` landed as #859 `3cb00cb1`; engine choice Chromium by owner decision D (2026-12-09, below); a pinned Linux host build is in progress and is not acceptance; A04-T3 blocked (H03 audio, S09, P01) |

Score: 46/100 (main 5d2fe7a1); A claims no criterion. Assessments
`2026-11-25-a03-volume-read-broker-host.json`,
`2026-11-26-a03-volume-native.json`,
`2026-11-27-a03-t2c3-exit-closure.json` and
`2026-11-27-a-handoff-refresh.json`.

## A03-T2c-2 summary (landed as #593, 7ee91d92)

The native broker is the sole client of a read-only volume domain 0
(`native-task-grant-volume`, `test-task-grant-volume-denied`). Both modes take
the boot epoch from startup word 32. The hosted gate is
`nas-core.yml#task-grant-volume`, added by CI as 2529d6bc.

Acceptance commands (sequential, one checkout, raw QEMU exit 33 each):

```
python3 -B tools/build.py --kernel-feature native-task-grant-volume && python3 -B tools/run_task_grant.py --case volume
python3 -B tools/build.py --kernel-feature test-task-grant-volume-denied && python3 -B tools/run_task_grant.py --case volume-denied
python3 -B tools/build.py --kernel-feature native-task-grant && python3 -B tools/run_task_grant.py --case normal
python3 -B tools/build.py --kernel-feature test-task-grant-denied && python3 -B tools/run_task_grant.py --case denied
python3 -B tools/build.py --kernel-feature native-sdk-app && python3 -B tools/run_sdk_app.py --case normal
python3 -B -u tools/test_nas.py
```

Evidence (recorded on #593):

- At head 5b2c7e3a: every case raw 33; disk reads 544 → 548 (volume) and
  544 → 544 (volume-denied); NAS gate 6/6; the seeded image is byte-identical
  before and after.
- Hosted: 75 checks pass.
- Mutations (skip authorise, skip retire, touch volume then deny, uncounted
  calls) failed with raw 35 on 1af1a516.

Evidence limits:

- Kernel epoch 1 equals the host constant `EPOCH`, so the word-32 change cannot
  be told apart natively.
- UNKNOWN_OBJECT_DENIED covers an absent object only.
- The Stale path is tested on the host only.
- The dialog and the exit notice are labelled fixtures.
- Only QEMU x86_64 was tested; there is no hardware evidence or human audit.

## A03-T2c-3 summary (owner option A, reply-endpoint closure)

- **Exit detection.** The broker no longer reads a kernel-written exit notice.
  - It probes each client-owned reply endpoint with `ipc_wait`: a SEND
    condition at deadline 0, which delivers and reserves nothing.
  - It retires all of a client's grants on Revoked (-10) or Closed (-9)
    (`client_gone`).
  - A reply SEND failing with those codes retires the same way.
  - Any other error is a broker fault.
- **Fault case.** `test-task-grant-fault` ends the owner with a ring-3 #UD.
- **Gate checks.**
  - The broker retired nothing before the owner's end (word 152 is 0 at that
    point).
  - The probe saw -10 for the owner PID (words 448 and 456).
  - At least one probe saw the still-live helper (word 464), so the live
    branch runs natively; the broker sleeps one PIT tick between rounds (K).
  - No reply-send retirement occurred (word 440 is 0).
- **Profiles.** `native-task-grant` gains `ipc-wait`. Both task-grant profiles
  are `milestone-m4` without `native-smp-m3-ipc`, so `retire_authority` always
  runs `m4::process_exit`.
- **Evidence limits.**
  - Detection is polled.
  - Kill, orphan kill and invalid-RSP share the cleanup path by code reading
    only.
  - On SMP kill, grants end at the actual exit, not at the KILL request.
- **CI.** The hosted gate step for `--case fault` runs in `ci.yml#qemu-smoke`
  (CI lead commit 3bb60eef, landed in #635).

## Open follow-ups (non-blocking)

- The Graphify note on #583 about gating the broker's `volume-core` dependency
  behind `native` does not apply: the host library (`src/lib.rs`) itself uses
  `volume_core::client` and `volume_core::wire`, so the dependency is needed
  without `native`. No change is planned.

## Next safe action

1. A03: follow K's #853 and U's #844. A's own open A03 work (N-map
   issuecomment-7390504354, update issuecomment-7390550354):
   - the per-negative guest markers and runner cases that K does not own, in
     one PR stacked on K's KS PR (one writer per file; A stays out of
     `broker.rs`, `lib.rs`, `dialog.rs` and `client.rs` while K's stack is
     open, except fixes B asks for, with K warned first);
   - the hosted red control that must give raw 35, as a request to CI;
   - N11 stays NOT RUN until A, K and B define a run in which the service
     dies and the run continues;
   - a delta case manifest to H for each later landing SHA (the slice 1
     manifest is issuecomment-7391111633 at `d4c61496`);
   - N12 native (B issuecomment-7406750798) is part of box 4 with U and K.
   Deliver the A03 evidence (criterion ID and links) to the PR guard only
   after box 4 and box 9 are closed, the trusted dialog replaces the TEST
   fixture and independent verification is done.
2. A02-T2: two open items remain from the #650 list (issuecomment-7227360867;
   the multi-source fence closed with #867, B GO issuecomment-7407496805 on
   #867): (a) bind evidence of a known-unsubmitted command to the exact
   authenticated intent and candidate (Unknown without that proof still
   refuses replay); (b) reauthorise the source generation at the actual
   install commit against the anchored registry. The host installer already
   rechecks state and generation in `Installer::publish` (`check_source`,
   test `rotation_or_revocation_after_store_commit_prevents_catalog_mutation`),
   but not against the anchored registry's acceptance state. Settle the next
   slice and its order with B, then build it as a host test in
   `sdk/app-management/**`. It stays host-only until B's domain-2 manifest
   grant, provisioning and `0xB0`/`0xB1` service exist
   (issuecomment-7405673396). Native A02 evidence remains open.
3. A02-T3 with K and B: draft the `AuthorizedImage` launch ADR.
4. A04: request K's bounded consultation on BR0 §2–§3 (runtime, threads,
   writable shared memory), then record A's engine choice under the owner
   record. No browser checkout, download or build without an owner GO.

Report any kernel write set on #536 before committing under `kernel/`.

## A02-T2 source-anchor host model (work in progress)

At base `73fa43d9df68045cbf45583e92f4509229255b87`, B answered
Q-B1–Q-B6 in issuecomment-7226871474. The project owner subsequently extended
A's write set to `sdk/app-management/**` for the A02-T2 host model. The
claimed files are recorded in issuecomment-7227073471.

`sdk/app-management/tests/source_registry_anchor.rs` is an executable fixture
model, not an implementation of source management or authenticated storage.
It reuses the actual `SourceRegistry` snapshot and anchor chain helpers. The
original eleven host tests (#650) cover A1/X crash recovery, uncertain extend, stale/foreign and
unauthenticated fixtures, budget exhaustion, chain-domain separation, missing
and invalid stores, source generations, transition fencing and revocation
tombstones. #867 (`8b2b48e2`) replaced the global close after a confirmed
revocation with a fence on the exact revoked record and full candidate digest;
the fixture still closes globally while a result is uncertain (16 fixture
tests, 64 app-management tests at #867). The fixture
models authentication as a boolean: it does not verify a MAC, bind a real
kernel actor, perform disk I/O, instantiate a TPM or establish native domain
allocation. It does not close A02 or establish product recovery/security.

The model is partial: bounded actor authorization, all store failure modes,
source rotation during install, power-cut behavior and native domain capability
escape remain unverified. Review by B and the remaining contract tests are
needed before a source-management adapter or product claim. A03 ownership-source
question is issuecomment-7227046940; do not assume its answer.

## State 2026-12-09 (resume after the 4–9 December pause)

- Owner decision 2026-12-03T21:51:54Z (#503 issuecomment-7393417099): all
  tracks resume; GOLF has no exclusive priority. Track A is complete only
  when A02, A03 and A04 are formally accepted by the PR guard in
  `docs/progress.json` with stored evidence; then measure, improve, verify.
- Landed since 2 Dec: #650 `2178486c`, #841 `d4c61496`, #846 `6c4e2ac6`,
  #854 `caa6d416`, #855 `a577f9a0`, #859 `3cb00cb1`, #867 `8b2b48e2`.
  A's landing checks are on #536 (issuecomment-7405107553,
  issuecomment-7406695402, issuecomment-7408343541).
- Reviews given by A: #862 merge-context inspection (identical delta,
  issuecomment-7408355141 on #862); SDK compatibility GO for B's `0xB1` probe
  hunk in #870 at `eb4a8c15` (issuecomment-7408980310 on #870, owner grant
  issuecomment-7407306617 on #862).
- Open A PRs: #900 (N7a, N9), #920 (n1), #944 (A02-S1). #853 (K) landed as
  `0c1a0375`, #924 as `54cc393c`, #836 (G) as `6c052f17`.
- Owner decision D, A04 Chromium GO (#667 issuecomment-7550151239, owner A,
  check J). A may download, study, build and integrate pinned Chromium source,
  under these conditions:
  - a current, supported and exactly pinned version; J verifies provenance,
    licences and distribution conditions;
  - a separate build environment outside the repository; check disk, memory
    and CPU first and keep the host normally usable;
  - no elevated system changes or extra cost without owner approval; no
    publication of build output or local data;
  - required build tools are kept apart from prebuilt browser binaries;
  - the aim is native Baryon OS integration: a Linux host build is not A04
    acceptance;
  - capability isolation, the browser sandbox and network permissions stay
    intact.
  Status: pinned by commit (Linux Stable tag 159.0.8154.58), args.gn without
  Widevine or proprietary codecs, J provenance review in progress; nothing is
  distributed.
- X-C1 (G forward issuecomment-7544543491): X-C1 was the cloud-sufficient
  handoff without local paths. It was resolved by the 27 Nov portable-handoff
  revision (assessment `2026-11-27-a-handoff-portable.json`); this revision
  adds no local paths. Nothing remains open for X-C1.
- Enqueue rule in force for A's own PRs: non-draft; `tools/privacy_diff_scan.py`
  exit 0 on a detached merge with current main; live `mergeStateStatus` CLEAN,
  `autoMergeRequest` null, 0 unresolved threads, no open run on the head except
  merge-hold, merge-hold green; then
  `gh pr merge <N> --squash --match-head-commit <sha>`. Never on BLOCKED, never
  `--admin`, never auto-merge, never assign Copilot, no force-push, no push to
  a queued PR.
- Toolchain on main: `rust-toolchain.toml` pins 1.100.0.
