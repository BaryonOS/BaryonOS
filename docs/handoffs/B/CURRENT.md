# B workstream — current resume pointer

This file is the compact resume pointer for specialist B. It is not a backlog;
tasks live in `docs/roadmap-pipeline/ledger.json` and criteria in `docs/progress.json`.

## Scope and mandate (recorded once)

- Scope: finish B02 and B04–B06; guard B01/B03 (both accepted on main as of 1fc9b8ca).
- Mandate: specialist owner under ADR-MERGE-DELEGATION-20261123. May commit, push,
  open and repair PRs, resolve review threads with evidence and squash-merge
  (expected-head procedure). No direct main push, force-push, admin bypass,
  auto-merge without proven checks, or weakened tests. The old roadmap runner stays
  disabled; the merge queue is active (ADR-MERGE-QUEUE-AUTONOMY-20261126).
- At most one primary open PR (plus one managed child only when demonstrably needed).
- TEST keys/profiles grant no release signing, production anchors or new trust boundaries.
- Extra AI review is not external human audit (B05).

## Project metadata agreement (project owner, via the PR guardian, 24 Nov)

- Maintain project 5 membership, labels, Status, Subsystem, Work Type and milestone
  (B02: M6; B04–B06: M8). Priority/Start/Target are org issue fields; Start date only
  when proven, Target only for a real deadline. Effort (1/2/3/5/8) only on leaf issues.
- Record real issue–PR, parent/sub and blocked-by links; closing keywords only for the
  scoped issue a PR fully resolves. Merged = Done, other closure = Closed. A merge is not
  criterion acceptance. No schema/permission changes, no artificial issues.
- Owner decision of 2 December 2026, relayed by the PR guard (`docs/handoffs/README.md`, #705): B sets the
  labels, milestone, Project #5 Status, Subsystem and Work Type and the `Refs`/`Part of` link of its own PRs. The
  shared local gh login has the `project` scope; the PR guard only checks and signals. Never print a token.

## Current cycle — 2026-12-09T09:45Z

- Roadmap Golf (#667): B works one criterion at a time. Current criterion is
  B02 (2 points, wave 2); B04 follows. B05 is an owner lever (external
  reviewer). Every B PR closes at least one box of the `GOLF B02` checklist
  on #667; work that closes no box waits. Box 2 runs in TEST slices on
  domain 0: slice 1 (anchor read) landed as #862 `39b0b804`, slice 2
  (compare-and-extend) as #870 `15f3c502`, and slice 3 (fault-injected
  ambiguous `NV_Extend`) as #891 `35b2c3ca`. Slice 4 (TEST revocation
  after submission, with A's `anchor_wait` nits n1-n3) is the draft B PR from
  `b/b02-s7-anchor-revoke-20261209`, merged once with main `35b2c3ca`. Box 2 stays open until storage domain 1 is
  served.
- #665 (Golf step 0 B rows and the U13c TEST staging route) has landed.
- B is the protected-file reviewer for sanitisation (owner condition 2,
  ADR-SANITISATION-PROCEDURE-20261202 on #718). Route rulings are on #667.
  Under the owner decision of #667 issuecomment-7346119685, the public GitHub
  handle alone is not a finding.
- Live state is not kept here (`docs/handoffs/README.md`). That covers open
  and queued PRs with their heads, reviewed heads and pending reviews. It lives
  in the newest `HANDOFF B` comment on the active B thread (#711 while it is
  open, otherwise #564).
- B02 open items (numbering of the progress row and of `GOLF B02`): (1) native
  encrypted metadata records; (2) native S7 service for storage domain 1;
  (3) B02-T3 generation binding with relay cold restart and a stale-image
  replay case; (4) the seven native negative tests of
  ADR-B02-T3-ANCHOR-20261127; (5) remaining tamper cases; (6) KEY1 relay
  residuals; (7) hosted evidence to the PR guard.
- K confirmed on #529 that `kernel/src/m2/m3/tpm_fixture.rs` is free for B's
  scoped TEST S7 slice. Preserve K's live scheduler/return hunks in `m3.rs`.
  The native S7 TEST code is in `tpm_fixture.rs`, `wait_fixture.rs` and the
  SDK IPC-wait probe; storage domain 1 is not served yet.

## Prior cycle — 2026-11-27T22:17:32Z

- #649 landed at `7fceb5fd` (host-only S7 authority foundation, not REL-05
  or N04 acceptance). #665 opened with the U13c TEST route specification.
  Landed B PRs before it: #524, #573, #590, #608, #631.

## Standing owner rules for B (27 Nov, relayed by the PR guard)

- Project integrity: per own PR, B maintains labels, milestone, Project fields (Status, Subsystem, Work Type; B sets
  them itself, owner decision of 2 December 2026), `Part of`/`Refs`, source-bound evidence, a D3
  assessment in `docs/progress/assessments/` (also for docs or handoff PRs), this file and a Graphify `remember`
  note for durable knowledge. The PR body names the affected criteria and the evidence behind any progress claim. A
  merge is not acceptance.
- `docs/progress.json` `delivery_review`: B keeps the implementation and verification rows of B01–B06 current
  without asking per update: own rows only, current source-bound evidence, rubric, weights and acceptance text
  unchanged, the global snapshot `date`/`source_commit` untouched (date and SHA in the row text), then
  `tools/progress.py --write` and `--check`.
- Criterion acceptance (owner, 27 Nov 13:14:07Z, correcting 13:12:47Z): B is the technical owner of its criteria
  and delivers implementation, snapshot-row refreshes (score unchanged), verification and the acceptance evidence.
  When B believes every acceptance condition of a B criterion is met and the required independent verification is
  complete, B reports the criterion ID and evidence links to the PR guard. Formal acceptance and the score change are
  done by the PR guard, never by B; conditions requiring human acceptance or an owner decision keep that requirement.
  No B criterion qualifies on 27 Nov.
- B01 stays accepted (reassessment of 24 Nov). LOCK/UNLOCK (ADR-KEYRING-LOCK, issue #564) lies outside its
  acceptance text and counts towards H05; the earlier "B01 stays open" wording is rectified by
  `docs/progress/assessments/2026-11-27-b01-criterion-wording.json`.

## Evidence / NOT RUN (B03-REL05, landed via #524)

- Evidence: host model `crates/update-core/tests/anchor_chain_model.rs`, `drivers/tpm-crb` codec and transport
  tests, swtpm probes under `docs/verification/b03-rel05-*-20261125/`, native `tools/run_tpm.py` normal/absent and
  loader-probe (S6 step 1: firmware TCG2 works through the loader's own binding; `EFI_RNG_PROTOCOL` absent on the
  current TEST QEMU line), loader-rng (S6 step 4: present with an opt-in TEST virtio-rng device on OVMF 2025.11;
  `docs/verification/b03-rel05-loader-rng-20261125/`), U26 loader record `LREC` (`0x0100B305`, `NV_LREC` with
  frozen Names, swtpm probe `docs/verification/b03-rel05-lrec-probe-20261125/`), TEST loader M1-HAUTH BOUND provisioning
  (`tpm-hauth-provision-test`, `run_tpm.py --case loader-hauth`: provision, then verify on a second boot of the same swtpm
  state; PCR 13 `CLOSED` through `HashLogExtendEvent`, SHA-256 bank = `P_CLOSED`; policy read and empty-ownerAuth refused;
  no secret residue in the CRB buffer; `docs/verification/b03-rel05-hauth-bound-20261125/`, local commits 8f45c07e, 1a46fa21), DA lockout counter `0x20E` unchanged around the refused owner command, native halt case `loader-hauth-no-rng`
  (CLOSED extend, then `RNG_ABSENT`, raw 35, no kernel; `docs/verification/b03-rel05-hauth-halt-20261125/`, local commit 89d00679),
  pre-seeded cases via `tools/tpm_seed.py` (platform `HAUTH` squat `0x149`, foreign ownerAuth `0x18B`, owner `HAUTH`
  squat under a foreign ownerAuth halts `PUBLIC`, unbound `LREC` after a provisioning boot, power-cut leftovers repaired;
  `docs/verification/b03-rel05-hauth-seeded-20261125/`, local commits 4e2eda89, e1c749a3, 38453a5f), the owner squat
  under the empty ownerAuth (removed, boots identical to `loader-hauth`) and DA-counter sensitivity (seeded `0x20E` = 1,
  loader `DA:1:1`, all other provisioned boots 0; `docs/verification/b03-rel05-hauth-da-squat-20261125/`, local commit 06b7528a),
  PCR 13 read-back of every active bank (SHA-1/256/384/512 equal `H(0^n || H(CLOSED))` on OVMF 2025.11;
  thirteen native cases at source 16ff8409; `docs/verification/b03-rel05-pcr13-banks-20261125/`, local commit 2c9fdec9),
  the seeded cut between the ownerAuth and lockoutAuth changes (`loader-hauth-lockout-cut`: `MODE:EXISTING`, `BOUND`,
  `LOCKOUT:SET` at PERMANENT `0x401`, only lockoutAuthSet changes, boot 1 identical to `loader-hauth`; fourteen native
  cases at source 6817b4e7; `docs/verification/b03-rel05-hauth-lockout-cut-20261125/`, local commit 94acc222),
  the remaining cut points (`HAUTH` defined, `HAUTH` written, `LREC` written: each re-provisions with `loader-hauth`
  output, and `check_state` requires a fresh `LREC`; seventeen native cases at source 2816266d;
  `docs/verification/b03-rel05-hauth-cut-points-20261125/`, local commit fa2d7f58),
  the firmware event log check (the last entry of the crypto-agile log is the loader's PCR 13 `EV_IPL` `CLOSED`
  event with one `H(CLOSED)` digest per active bank, no earlier PCR 13 entry; seventeen native cases at source
  42e48d3c; `docs/verification/b03-rel05-hauth-eventlog-20261126/`, local commit 477674bf),
  the unenrolled halt (verify-only `tpm-hauth-verify-test` halts `TPM_UNENROLLED` + `RECOVERY:REQUIRED`, raw 35,
  state unchanged, on a never-provisioned and on a cleared TPM; nineteen native cases at source 5b392b72, repeated at aa95a441 after a main merge;
  `docs/verification/b03-rel05-hauth-unenrolled-20261127/`).
- NOT RUN: a fault-injected interruption of a real loader boot and a torn NV write (every provisioning step is
  covered by a host-seeded cut), the event log on halt paths, the SHA-1-format log and the final events table, S3b/genesis/ACCEPTED/UEFI copy, U22 write atomicity, native S5 and joint N04 tests, hosted CI for
  the loader-* cases (the noble OVMF 2024.02 image is not on the local host), physical hardware, human audit.
- Licensing register: `boot/loader/src/tpm_probe.rs`, `tpm_hauth.rs`, `tools/tpm_seed.py` and `drivers/tpm-crb/src/event_log.rs`,
  `tests/event_log.rs` are not listed in
  `MPL-2.0-FILES.txt` (no test enforces it); the register is an owner/lead decision, so it is reported, not changed.
- CI risks for the seeded slice: `TpmSeedTests` and the seeds use `--server`, `--ctrl ...,mode=0600` and
  `--flags not-need-init,startup-clear`, verified only on swtpm 0.10.1. `ci.yml#host-quality` installs no swtpm, so
  they skip there, but `native-system.yml` runs `tools.tests.test_tpm` with the pinned swtpm 0.7.3, so they run on
  the first lane push; the post-boot state checks
  are unit-tested through `run_tpm.check_state()`; ci-impact selects host-quality through the `tools/**` glob.
- Open, reported to the owner, not accepted: boot-path revival at PCR 13 = 0 before B04; S3/U27; U13c record
  staging and both-copies-lost revival (now a binding open condition of REL-05 §7.9); the §7.9 loader conditions
  (authenticated first provisioning via S3b: the TEST loader halts `TPM_UNENROLLED` after a clear since 27 Nov, but
  its enrollment stand-in is unauthenticated; recovery currency, recovery authority, user-visible recovery text;
  owner decided §7.9 fail closed on 26 Nov, host model done); the TEST loader does not check
  ownerAuth against `HAUTH[..32]` (a foreign owner planting a well-formed `HAUTH`/`LREC` would bind); U25 on the hosted OVMF image and real firmware.

## Merge procedure lesson (25 Nov)

- With `pull_request_wait_minutes = 0`, merge-hold fails at once while gates run. After the applicable gates finish
  (ignore `upload-coverage-*`, `copilot*`, Graphify), re-run the merge-hold job, then squash-merge with the expected
  head before `main` moves. #493 needed six update rounds; signalled on #503.

## Blockers (external)

- B02-T3 cold rollback anchor: owner ADR approved in #631; implementation and independent evidence remain open.
- B05 external human audit: not commissioned.
- B06 native local AI / model loader rows: missing L/P/A components.
- B04 hosted Secure Boot job: protected `.github/**` request
  (docs/implementation/B04-SECURE-BOOT-CI-INTEGRATION-REQUEST.md).

## Next executable task

1. Land S7 slice 3: exact-head hosted checks, K review of the kernel extend
   error arm, A carry-forward for the SDK probe. Enqueue only with open runs
   `[]`, zero unresolved threads, an allowed `mergeStateStatus` and a null
   `autoMergeRequest`; verify that the squash delta equals the tested head.
2. Next S7 TEST slices on domain 0: revocation after submission,
   `TPM_RC_NV_RATE`, four-write budget exhaustion; then B02 item 2 for
   storage domain 1 (K's #529 ABI) and the item 4 negatives. Then B04 and
   B06; B05 waits on the owner's external-reviewer decision. Keep REL-05
   section 7.9 fail closed and N04 option 5A.

## External dependencies and limits

- B02-T3 cold rollback anchor consumers require independent evidence;
  B05 external human audit is not commissioned; B06 depends on L/P/A
  native components. B04 hosted Secure Boot integration needs the
  protected CI workflow owner.
- B01 LOCK/UNLOCK order is #563, then #573, then SUSPEND/UNLOCK;
  O2/O5/O8 binding remains. The O5 mutation freeze exists in the host
  keyring core (`freeze_for_lock`, `lock_ready`); H05-T5d-P wires the
  production LOCK to refuse while `lock_ready` is false. Native evidence
  is open.
- B sets the labels, milestone and Project #5 fields of its own PRs
  (decision of 2 December 2026). B does not issue D1-D3 verdicts.
