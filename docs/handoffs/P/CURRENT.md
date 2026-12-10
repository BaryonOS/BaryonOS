# Specialist P — resume pointer

Compact resume pointer for the personal-storage specialist (P01–P04). This
file is the canonical P state and stands on its own: a session with only the
repository and GitHub can resume from it. Local worktree paths are optional
conveniences and never the source of truth. Tasks come from
`docs/progress.json`, the roadmap ledger, issues and pull requests; newer ADRs
and live evidence take precedence.

State as of 2 Dec 2026 10:30Z (main 6d1cfe01).

**Live handoff:** the newest comment starting "HANDOFF P" on issue #592
(HEADs, commands and exit codes, not-run list, next safe action). Graphify is
optional context only; every fact here and in that comment can be reproduced
from the repository and GitHub. On resume, first verify branch, HEAD,
worktree status, ownership and freshness against that comment.

## Scope and working agreements

- Scope: P01 native end-to-end encrypted NAS storage, P02 automatic
  synchronisation and conflicts, P03 multiple devices and key lifecycle, P04
  offering, revoking and removing storage. Crypto choices are coordinated with
  B (keys, trust) and N (transport); P designs no cryptography.
- Keep host prototype, host simulation and native QEMU evidence separate.
- Write set: `services/nas/**`, `tools/test_nas.py` and its runner tests,
  this file, and new files under `docs/progress/assessments/`. Protected and
  lead-owned files stay out of P PRs (see `AGENTS.md`).
- Merge: `ADR-SPECIALIST-TEAM-20261125` extends
  `ADR-MERGE-DELEGATION-20261123` to P. Under the owner's autonomous merge
  queue decision (26 Nov ~20:10Z), P enqueues its own merge-ready PR. Before
  `gh pr merge <n> --squash --match-head-commit <sha>`:
  - the paginated open-run check prints nothing:
    `gh api --paginate "repos/BaryonOS/BaryonOS/actions/runs?head_sha=<sha>&per_page=100" --jq '.workflow_runs[] | select(.status != "completed" and .name != "Merge hold") | .id'`;
  - `mergeStateStatus` is CLEAN;
  - `autoMergeRequest` is null (`gh pr merge` on a BLOCKED PR silently enables
    auto-merge);
  - there are 0 unresolved review threads.

  Never use `--admin` or auto-merge. A merge-hold failure with only `Pending:`
  lines restarts itself; act only on `Failed:`. A queue squash does not
  auto-close `Closes #N` issues, so check them after landing.
- Project integrity (owner, 27 Nov 2026):
  - every P PR carries its own labels, milestone, Project #5 fields (Status,
    Subsystem, Work Type, final status), an issue or criterion link and a D3
    assessment in `docs/progress/assessments/` (also for docs and handoff
    PRs). The PR body names the affected criteria and the evidence behind
    any progress claim. A merge is not an acceptance;
  - P keeps its own `delivery_review` implementation and verification rows
    in `docs/progress.json` current without asking. The rows carry their own
    date and SHA; the global snapshot date and `source_commit`, the rubric,
    the weights and the acceptance conditions stay unchanged. Then run
    `python3 tools/progress.py --write` and `--check`;
  - formal criterion acceptance and any score increase are done by the PR
    guard. When all acceptance conditions of a P criterion are met and the
    required independent verification is complete, P reports the criterion
    ID and the evidence links to the guard.
- Review scope stop: a non-blocking review comment gets a reply, a resolve and
  a follow-up on the tracking issue, with no push. Only real blockers get one
  bundled push. Graphify feedback follows GR-12 (`@graphify wrong` with a
  one-line reason, or `@graphify good` once fixed).

## Gates

- `services/nas/*` crates (`nas-core.yml` nas-workspace) on Rust 1.100.0:
  - test, debug and release;
  - clippy `--all-targets` with `-D warnings`, debug and release;
  - `fmt --check`;
  - release build for `x86_64-unknown-none`;
  - for native-probe also
    `clippy --release --features native --bins --target x86_64-unknown-none`.
- Python unittests:
  - `test_disk_oracle.py` and `test_replay_handoff.py` (in
    `services/nas/native-probe/tests`);
  - `test_nas_build.py` and `test_nas_runner.py` (in `tests/`).
- Six-stage native gate. On a fresh Cargo cache, first fetch the locked
  dependencies:
  `cargo +1.100.0 fetch --locked`, then the same with
  `--manifest-path sdk/Cargo.toml` and with
  `--manifest-path services/nas/native-probe/Cargo.toml`
  (the native job's setup in `nas-core.yml`). Then run:
  `NOS_BUILD_DIR=$PWD/build/nas-native-ci CARGO_NET_OFFLINE=true python3 -B -u tools/test_nas.py`
  (stages: normal, recover, interrupt, repair, offline, resume).
  `NOS_BUILD_DIR` must lie inside the checkout. Only raw QEMU exit 33 per
  stage counts.
- Pitfall: `services/nas/native-probe/target/` is not ignored. Set
  `CARGO_TARGET_DIR` under `build/` for host cargo runs and never stage
  `services/nas` wholesale.

## Landed

- P04-T1 native LP-25 interrupted purge and repair: #533 → e68612f5.
  Stages `interrupt` and `repair`; contract "Interrupted purge and repair" in
  `services/nas/native-probe/CONTRACT.md`.
- P02-T3 slices 1, 2a and 2b: #577 → d5022f9b (issue #554).
  - NASP opcode 15 Head;
  - the `native-client` `Remote` trait and the `NaspRemote` adapter;
  - native stages `offline` and `resume` (cross-boot NAS cold restart,
    reconcile via Head).

  Native gate 6/6 raw 33; P02 stays open.
- P02-T3 follow-ups from the #577 review: #595 → be1fd9ac (issue #592,
  closed).
  - `NaspRemote` drops a late reply with an older correlation after a receive
    timeout. The drop is bounded by earlier `Unknown` outcomes and never
    resends.
  - The `native-client` README limits `Unknown` to a Commit that was sent.

  Verified IDENTICAL to the tested head 5a8f5263. `@graphify good` is posted
  on the #577 thread.
- Portable P resume pointer (this file): #607 → 10091f5b, IDENTICAL to the
  tested head e41e1d0b.

## Open and blocked

- P02-T3 host coordinator (#653, draft): implements B's option 1 for the
  stale-access boundary (#628 issuecomment-7342051686). Publication is
  decided by one independent compare-and-extend; every restore and access
  effect runs inside the authority's serialized section and checks both the
  independent value and the backend. The check is value-only (open question
  to B on #628 whether holder state is required); the model claims safety
  only. It does not implement native persistence,
  cryptography, an independent native anchor or a durable pre-send
  checkpoint; native integration stays blocked until B's exact-head GO.
- Owner decisions of 27 Nov 2026 (record:
  https://github.com/BaryonOS/BaryonOS/issues/592#issuecomment-7219530664).
  They grant GO for ADRs, implementation and verification within their
  limits; bounded technical choices need no further owner approval.
  - P01-T2 context mapping: an authenticated local manifest binds the full
    NAS namespace, the verified peer, the local volume, the user and the
    object. No truncated identifiers, no decryption authority or freshness
    floor for the NAS provider, encrypted names and indexes, B02
    seal/unseal, publication only after a durable ciphertext commit. Bounded
    chunking is allowed for the first native fixture only.
  - P02-T3 slice 3 (#628): GO for a separate, minimally privileged,
    encrypted local store so the guest offline queue survives a guest
    restart and reconciles via Head. No implicit replay of `Unknown`, no
    silent loss or overwrite, checkpoints bound to user, namespace, object,
    revision and authorization, revocation with the grant or identity.
  - P03 device authority and key lifecycle: fingerprint-verified first
    pairing, enrollment only by an authorized device with user intent,
    device-bound wrapping, sessions revoked before cleanup, rotation,
    recovery only via a device or an offline high-entropy secret, no
    escrow. The key hierarchy and freshness binding are agreed with B and N.
- Owner decision of 9 Dec 2026, NAS anchor (#667 comment 7550151239,
  item 5; owners P, B, K, S): the user holds and administers their own NAS
  anchor; no key escrow and no user keys for NAS administrators, external
  providers or Baryon OS; TPM-bound protection where supported; secure
  device migration, revocation, recovery after device loss and several own
  devices; recovery never revalidates revoked rights or older
  authorizations; B, P, K and S agree the contracts directly; no home-made
  cryptography and no Security Floor relaxation. Applied in
  ADR-P02-GUEST-VOLUME-20261209 item 4 (user-side recovery principal).
- In-boot NAS restart: parked by G (27 Nov, routing C). Restart stays across
  boots; in-boot recovery follows with the process-supervision track. Raise
  it again only if a P02 or P04 acceptance condition requires it.
- P02-T3 slice 3 status: ADR proposed (ADR-P02-GUEST-VOLUME-20261209, #958),
  waiting on a B review of the permission boundary. It answers B's three
  #628 questions (67 sealed 128-byte records plus an encrypted manifest;
  export secret only with a user-side recovery principal; full identities in
  the manifest, mapped local values in `RecordContext`). The implementing PR
  changes `nas.rs`, `CONTRACT.md` and the disk oracle together.
- Waiting on dependencies:
  - B02-T3 cold rollback anchor (ADR on #631): the NAS lineage/epoch anchor
    gets its own anchor domain with separate authority (confirmed by P);
    B proposes the domain id in the B02-T3 implementation PR.
  - P01-T3: B02-T1/T3 and N03-T3 (TLS peer to NAS principal).
  - P03-T2: implementation follows the P03 decision, with B and N.
    S constraints (#958, 9 Dec): recovery restores the same S09 owner ID
    through B's route and never mints a new one; a tombstoned ID stays
    tombstoned; consent revoked in the S09 consent store stays revoked,
    because recovery starts from the anchored state.
- Not implemented: a native late-reply stage (host test only), client
  persistence, a real transport, identity, power loss.

## Durable pitfalls

- The nas-core `stage()` reserves copy-on-write space for the old object too:
  a 96-byte revision under quota 128 allows at most a 32-byte replacement.
- After a kernel `process_died(NAS)`, a guest send on its NAS ingress fails
  with a non-again error, so `NaspRemote` maps it to `Delivery::NotSent(Io)`,
  never `Unknown`.
- A new `tools/test_nas.py` stage or failure label must extend the
  `safe_serial_evidence` allowlists.

## Roadmap Golf (#667)

- Focus: one criterion at a time, P04 first, then P01. The P04 checklist is
  the "GOLF P04" comment on #667; every P PR closes at least one box on it,
  and work that closes no box waits.
- Step 0 (this refresh): the P01-P04 `delivery_review` rows carry
  `updated 2026-12-02 @6d1cfe01` and a numbered list of open items with
  owners. Score and status are unchanged.
- #653 (P02-T3 host checkpoint recovery) stays draft and closes no P04 box,
  so it waits. B ruled on 2 Dec 2026 that the fail-closed boundary is inside
  the existing #628 host contract (issuecomment-7342051686), with five binding
  conditions, variant-1/variant-2 negative tests with a lost response and a
  replacement coordinator, and a mutation control; the remaining work is P's
  implementation. The host part of the OWNER question of 27 Nov 22:21Z on #592
  is withdrawn; a native NAS anchor domain, holder or custodian stays an owner
  decision. The uncommitted local WIP for that fix was
  recorded as abandoned in its current form on 2 Dec; it was never pushed,
  reviewed or fully tested, and a later fix starts again from the published
  head and B's ruling.

## Next

1. P04 item 4: a native stage that interrupts the NAS between revoke WRITE
   and revoke PURGE, then repairs; disk oracle and runner allowlists extended.
   The stage word and exit observation live in the kernel fixture
   `kernel/src/m2/m3/nas.rs`, outside the P write set: agree that part with K.
2. P04 item 5: the volume-error path during revoke/evict fails closed (fault
   injection agreed with K or S).
3. Remaining P04 items wait on A/B (administrator identity), U (LP-21) and
   N (authenticated transport); then P01.

Handoff threads: #592 (live HANDOFF), #554 (P02-T3). Update
the live handoff before an ownership change or a stop.
