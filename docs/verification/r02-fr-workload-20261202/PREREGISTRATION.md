# FR-R02 combined workload preregistration (draft, 2 December 2026)

**Status: DRAFT, not frozen.** Nothing in this file is binding until a freeze
commit names its UTC date and source commit. Inputs were requested from S, N and U
on [#530 issuecomment-7351454099](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351454099).
Checklist: GOLF R02 row 2 boxes 1, 2 and 4
([#667 issuecomment-7341984541](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7341984541)).

This file amends §6 of `docs/verification/r02-physical-protocol-20261202/PROTOCOL.md`
(#685, landed `bb763ff1`) by reference. The landed protocol is not edited.

## 1. Scope

The FR-R02 row of `docs/FULL-TEST-RELEASE.md` requires the following on a stable
final image:

- 100 cold starts and 24 hours of combined product use;
- exposure to memory growth, CPU and IPC pressure, full storage and network failures;
- data integrity preserved throughout;
- limits fixed in advance and never relaxed afterwards.

The profiles are VM-FR for the rehearsal, which is a regression guard, and HW-FR for
acceptance (ADR-R02-L1-BUDGETS-20261127 tier 2).

## 2. Limits (tier 1, unchanged)

No new number is introduced here. A value that is not in ADR-R02-L1-BUDGETS-20261127
stays an owner decision (section 5) until the project owner decides it.

| Cell | Tier 1 target | Operational rule |
|---|---|---|
| Endurance | 100 cold starts and 24 hours of combined product use | PROTOCOL.md §6 |
| Memory | no persistent growth after warm-up during a stable, repeated workload | PROTOCOL.md §5 (1-hour warm-up, high-water mark from the first 5 cycles) |
| Idle CPU | at most 1 % of one core, physical reference hardware only | PROTOCOL.md §5 |
| Latency and frame pacing | the tier 1 targets | PROTOCOL.md §7, classes (a) to (d) |
| Data integrity | preserved (FR-R02) | every hash check passes (PROTOCOL.md §6); the check set is open (S2) |

## 3. Cycle modules

| Module | State | Owner | Input or source |
|---|---|---|---|
| Interaction | frozen | U with R | PROTOCOL.md §7 |
| Storage: create, edit, save, reopen and hash-check one document | frozen | S with R | PROTOCOL.md §6 |
| Full storage: fill, refusal, recovery after freeing space | open; proposal in section 3.3. Open per S: refusal copy on the final image, reproducible filling of the final image, physical evidence | S | S1, [#530 issuecomment-7351557925](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351557925) |
| Integrity observer: check set and check points, consistency across cold starts | open; proposal in section 3.3. Open per S: real power-cut evidence | S | S2, S3, [#530 issuecomment-7351557925](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351557925) |
| Network action per cycle | open; proposal in section 3.1 | N | N1, [#530 issuecomment-7351496068](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351496068) |
| Network failure set and injection, VM-FR and HW-FR | open; proposal in section 3.1. Open per N: native TCP reset, user-visible copy (N with U), physical injection (N with H) | N | N2, N3, [#530 issuecomment-7351496068](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351496068) |
| CPU and IPC pressure on the native window session; order within one cycle | open; proposal in section 3.2 | U | U1, U2, [#530 issuecomment-7351740230](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351740230) |
| Browser and download, media, app management, NAS, AI | open; later amendment | owning specialist | PROTOCOL.md §6 |

### 3.1 Network module (proposal from N's input, not frozen)

Source: N's answer on #530 (main `341b732f`). It is bounded by the owner decision of
2 December, 10:13Z, in [#529 issuecomment-7342146552](https://github.com/BaryonOS/BaryonOS/issues/529#issuecomment-7342146552).
Updated with N's cycle input on the owner decision of 17:01Z (sent to R on 2 December,
about 17:05Z; N's delta check on this PR confirms it).

- **Per-cycle action (VM-FR).** A DHCP lease, a DNS A resolution of the fixture name,
  and one HTTP request through the broker to a host-loopback oracle under libslirp
  (`tools/run_network_dhcp.py --case slirp`), with slirp `restrict=on` and local resolver
  fixtures. No cycle traffic leaves the QEMU or host loopback.
- **External request (owner decision of 2 December 2026, 17:01Z, [#667 issuecomment-7352792950](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950) item 1).**
  Each cycle uses the local host-loopback oracle only. At most one external request per
  run, and only inside the authorised, isolated GitHub-hosted CI environment under its
  existing network conditions. No external test connection is made from the owner's
  private infrastructure. It runs only in the existing hosted `restrict=off` job, to the
  single fixed HTTP host already approved for N02 (#692, `99ebae84`): no new destination
  and no retry to another host. A failed external request is recorded as an environment
  observation, not as a cycle failure.
- **Fault injections** are reproducible and seeded. N02 and N04 budgets and acceptance
  criteria are not lowered; the cycle reuses the existing oracles only.

| Failure | Expected outcome | Recovery check | VM injection | Artefact |
|---|---|---|---|---|
| DNS timeout | timeout, no cache mutation | next resolution succeeds | namespace resolver fixture | mode 8, #662 |
| Truncated or malformed DNS reply | ServerFailure, no cache mutation | next resolution succeeds | namespace resolver fixture | mode 9, #662 |
| Late or superseded DNS reply | never accepted | — | namespace resolver fixture | mode 10, #662 |
| NXDOMAIN | not-found, nothing cached as an address | — | fixture name | `--case slirp`, `--case dhcp` |
| Link down and up | withdrawal, offline state | re-lease and re-resolution | QMP `set_link` | `--case link`; libslirp uplink mode 12 (#701, draft) |
| DHCP NAK | lease refused | reacquire | synthetic peer | `--case dhcp` |
| Device reset | quarantine, no stale TX | service restored | runner case | `run_network_service.py --case device-reset` |
| TCP reset, loss or backpressure | bounded error, no hang | next request succeeds | `tools/test_tcp_system.py --scenario baseline` (reset, refused, blackhole, retransmit) and `--scenario loss-backpressure` | `docs/verification/tcp-loss-backpressure-20261103` |
| Revoke of a live network grant | access denied | grant stays denied after reconnect | `tools/run_network_service.py --case revoke` (kernel feature `test-net-service-revoke`) | `docs/verification/n04-native-revoke-20261105` |

Integrity checks after each network fault, around every cold start and at shutdown (N):
the broker handle and socket count is back to baseline (no leak; [#779](https://github.com/BaryonOS/BaryonOS/pull/779), landed as `bb33325e`, provides the native baseline marker and positive and negative checks for one designated client per boot; see [the scoped evidence](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7387027902)). Per-cycle re-grant and comparable baseline sampling for the 24-hour boot remain open; the freeze cites the marker for a §3.1 fault row or the 24-hour run only after the slice covering that use has landed. A revoked grant stays
denied after reconnect; the DHCP lease is re-acquired; no unauthorised frame reaches the
peer.

Open items, from N:

- The user-visible copy and state for each failure (N with U). The artefacts above prove broker and stack outcomes only.
- Physical injection on reference hardware (N with H).

### 3.2 Window-session pressure and cycle order (proposal from U's input, not frozen)

Source: U's answer on #530 ([issuecomment-7351740230](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351740230), pointers at main `341b732f`).
R proposes the following under the owner decision of 17:01Z (item 1). It needs U's GO
before the freeze.

- **Pressure source (U1).** The existing eight-process native window probe,
  `tools/run_window_session.py`, as `.github/workflows/native-window-session.yml` runs it
  (steps "Actual input, unmasked pixels, isolation, crash recovery and disk" and
  "Native window-switcher partial gate at 100% or 200%"). It covers real input, repaint
  after input, the switcher at both scales and crash recovery. The window count is the
  probe's fixed eight processes. No synthetic repaint load is added: there is no
  repaint-load generator with a tunable window count or frame rate yet (open item, U).
- **Blocking defects (U1).** In addition to the PROTOCOL.md §6 lost-input rule, each of
  these fails the cycle:
  1. a client input wait that passes `wait_start + 150` ticks, or a compositor stage that
     reaches `begin + 200` (both already decided by U on #589,
     [issuecomment-7213649852](https://github.com/BaryonOS/BaryonOS/issues/589#issuecomment-7213649852); no new value);
  2. a focus or input loss without the InputLost banner (#596 behaviour);
  3. a window-session process crash that the existing crash-recovery path does not recover;
  4. a save that reports success while the reopened document hash differs (already covered
     by the frozen storage module; listed for completeness).
- **Order within one cycle (U2).** (1) the frozen interaction module (PROTOCOL.md §7);
  (2) the window-probe pressure phase; (3) the frozen storage module; (4) the network
  action of section 3.1. N's condition for step (4)
  ([#749 issuecomment-7375312647](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7375312647)): the §3.1 recovery check for any
  fault injected in step (4), and the broker handle and socket baseline check, complete
  inside step (4), before the cycle ends. A cold start must not stand in for, or hide, a
  missed recovery or a leak; after a cold start the same checks are repeated under §3.1.
  Fault injections (sections 3.1 and 3.3) follow the seeded schedule, which is still
  open (section 3.4).
- **Cold starts and the 24-hour run (K,
  [#749 issuecomment-7375336408](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7375336408)).** These are separate parts,
  as in PROTOCOL.md §6. In the cold-start series, each start runs one cycle and then goes
  down as in §3.3 (S3); the integrity check points of §3.1 and §3.3 around cold starts
  apply there. The 24-hour run is one uninterrupted boot: its cycles end without a cold
  start, so that the memory rule of PROTOCOL.md §5 applies within that boot. A crash or
  restart in the 24-hour run is recorded as an event and is never a planned step.
  Recording it does not change its outcome: under section 3.2 a window-session crash that
  the existing crash-recovery path does not recover still fails that cycle (U,
  [#749 issuecomment-7375374060](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7375374060)).
- **Cycle length (U2).** No number is set here. The length of the pressure phase and of
  the whole cycle comes from one measured calibration cycle on the VM-FR profile and is
  then frozen under section 6. The calibration cycle is a measurement, not a section 6
  rehearsal run: it accepts nothing and does not count toward the 100 cold starts or the
  24 hours. A provisional per-module timing from existing gate artefacts, labelled
  "per-module, separate boots; not a cycle length; freezes nothing", is planning input
  only ([#749 issuecomment-7377665973](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7377665973), U's limits in
  [#530 issuecomment-7376480471](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7376480471)).

### 3.3 Full storage, integrity check points and shutdown (proposal from S's input, not frozen)

Source: S's answer on #530 ([issuecomment-7351557925](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7351557925), pointers at main `341b732f`).
R proposes the following under the owner decision of 17:01Z (item 1). It needs S's GO
before the freeze. S answered R's questions (a) and (b) of
[#530 issuecomment-7352860933](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7352860933) in
[#530 issuecomment-7376052690](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7376052690) (pointers at main `53f26b44`); both answers are used below.

- **Full storage (S1), VM-FR.** A fixed-size disposable volume image per run, as the M6e
  fixtures use (`docs/implementation/M6E-SCALABLE-VOLUME.md`), filled by the frozen
  storage module until the volume refuses. The expected refusals are `Full` or `Quota`
  before any I/O (M6e, gate `volume-acceptance.yml`) and `ENOSPC` with no I/O followed by
  a cold read-only recovery with the last generation intact (S08 case `full`,
  `tools/test_storage_resilience.py`, gate `storage-resilience.yml`). Open: the behaviour
  after space is freed on the final image, the user-visible refusal copy (S with U) and a
  reproducible fill of the final image, which does not exist yet.
- **Integrity check points (S2).** The document hash check at the end of every cycle
  (frozen storage module). Before every cold start (with the guest stopped) and at the
  end of the run, the host oracle runs over the image. Its digest set is compared with
  the digests the guest reports after the following cold start, and at the end of the
  run with the last digests the guest reported (M6e method,
  `docs/verification/M6E-ACCEPTANCE.md`; S,
  [#749 issuecomment-7376081925](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376081925)); the
  guest's cold read-only recover result is recorded with it. On a real workload the
  oracle's expected digest set comes from the frozen storage module's document hash. The
  M6e recovery chain (each recovery step's before-hash equals the previous step's
  after-hash) after every injected cut. An in-OS read-only verify of a user volume on the
  final image does not exist (cold recover and verify exist only in test kernel profiles);
  it is an open S item, may be added later as an extra check point and is not assumed
  here (answer (a)).
- **Going down between cold starts (S3).** Either an orderly shutdown through ACPI S5
  (gate "Native ACPI S5 poweroff (H05 step)") or a host kill of the live guest under
  `cache=writeback`. On VM-FR such a cut claims only "process kill without cache loss";
  it makes no power-cut or physical-disk claim. The mix over the 100 cold starts follows
  the seeded schedule (open). Real power-cut evidence belongs to HW-FR and does not exist
  yet.
- **Seeded storage fault injections (S1, answer (b)).** Usable now: a host kill of the
  live guest at a seeded time (the mechanism behind `cut-data`, `cut-table` and
  `cut-txn`), with the S3 claim boundary. On the combined image it lands at an arbitrary
  point, not at the test profiles' marker-precise cut points. A host kill ends the boot,
  so it is used only in the cold-start series; the 24-hour run stays one boot (see
  section 3.2). Full storage is reached by filling (S1), not by the `test-m6c-full`
  kernel feature. The S08 device-error cases (`write-error`, `flush-error`, the three
  timeouts, `corrupt`) need a runtime fault-injection hook on the combined image, which
  does not exist (open, S). Until then they stay their own gates (`storage-resilience.yml`)
  and are cited as evidence, not run as per-cycle injections.

### 3.4 A seeded host kill inside a cycle (N, S and U GO, not frozen)

Section 3.3 (S, answer (b)) lets a seeded host kill land at an arbitrary point of a
cycle in the cold-start series. Before this section, only the memory report was defined
for that case (section 4). The rules below have the named specialist's GO at `3683bc13`:
N ([#749 issuecomment-7376476878](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376476878)),
S ([#749 issuecomment-7376477347](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376477347)) and
U ([#749 issuecomment-7376480471](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376480471)), with the
texts of S and U applied verbatim. None introduces a number.

- **Recording.** A killed cycle is recorded with the step it was in and the kill offset
  from the cycle start. Every step completed before the kill is evaluated as usual. The
  following start counts toward the 100 cold starts like any other (section 3.3, S3).
- **Network step (N).** Section 3.2 requires the step-(4) recovery and baseline checks
  to complete inside step (4) and does not let a cold start stand in for them. A kill
  inside step (4) would break that rule. N chose option (N-a): the seeded kill offset
  never falls inside step (4). A kill after step (4) and its checks is the ordinary
  going-down mode of section 3.3 (S3). Every step-(4) recovery and baseline check is
  therefore observed in full in every cycle that reaches step (4). A kill in steps (1)
  to (3) ends the cycle before step (4) runs: that cycle has no step-(4) action, fault or
  check, and records them as not reached, never as passed or failed. So that this does
  not thin out the network fault coverage, the seeded schedule assigns a section 3.1
  fault only to a cycle that reaches step (4), or otherwise ensures that every fault row
  of section 3.1 is observed in cycles that reach step (4). Which of the two applies is
  frozen with the seeded schedule (N,
  [#749 issuecomment-7376930363](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376930363)).
- **Storage check of a killed cycle (S).** The killed cycle has no end-of-cycle hash. The
  host oracle runs over the stopped image before the following cold start, as in section
  3.3 (S2). Proposed expected digest set when a save was in flight at the kill: if the
  guest reported the save as successful on the serial log before the kill, the oracle
  finds the saved generation; otherwise it finds either the last generation before that
  save or the saved generation, and nothing else. The M6e recovery chain applies as
  after an injected cut. Every object that was not in flight at the kill matches its
  last generation before the kill. A save that the guest refused before the kill
  (`Full`, `Quota` or `ENOSPC`) counts as not saved: the oracle finds the previous
  generation only. After the following cold start the guest's cold read-only recover
  succeeds and the digests it reports equal the oracle's digest set. This rule rests on
  "process kill without cache loss" (section 3.3, S3); it does not carry over to a real
  power cut on HW-FR unless the save path is shown to flush before it reports success
  (open, S).
- **Window-session defect rules (U).** Rules 1 to 3 of section 3.2 and the PROTOCOL.md
  §6 lost-input rule apply to events before the kill. The rig stops injecting input at
  the kill. A process that the kill ends is not a crash under rule 3. A window is cut
  short only if the kill comes before its deadline: `wait_start + 150` or `begin + 200`
  for rule 1, and 5 s after the input for the lost-input rule. A deadline that passed
  before the kill is a defect, even if its error or report had not appeared yet. A focus
  or input loss before the kill is a rule-2 defect if a compositor pass completed after
  the loss and before the kill without presenting the InputLost banner; otherwise it is
  cut short. A crash before the kill whose recovery had not completed at the kill is
  recorded as recovery not observed, never as recovered. Anything cut short is recorded
  as cut short, not as a defect, not as lost input and not as passed. Rule 4 is checked
  by the storage oracle above.
- **Seeded schedule (open).** One seed per run, recorded in the freeze commit. For each
  of the 100 starts the seed draws the going-down mode (ACPI S5 or host kill) and, for a
  kill, the offset within the permitted kill window. The S5-to-kill mix and the window
  are frozen with the cycle length after the calibration cycle (section 3.2).

## 4. Observer and records

These records follow PROTOCOL.md §5 and §6:

- end-of-cycle committed memory, per process and for the kernel frame allocator; [#802](https://github.com/BaryonOS/BaryonOS/pull/802), landed as `6fd4c5d4`, provides a TEST-only single-CPU supervisor cycle-memory slice. Reporting on the combined workload profile, including stable unique roles and per-cycle integration, remains open ([dependency status](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7393543139)). The end-of-cycle memory report is taken after step (4), before any shutdown, host kill or injected cut. In the cold-start series, a cycle that a seeded host kill ends before step (4) has no end-of-cycle memory report; this is expected, not a missing record, because the memory rule of PROTOCOL.md §5 is evaluated on the 24-hour run only. In the 24-hour run, an unplanned guest restart does not start a new warm-up or a new high-water mark; it is recorded under section 3.2 (K, [#749 issuecomment-7376091561](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7376091561));
- lost-input events, crashes and restarts;
- power, on HW-FR only;
- a hash check at the end of every cycle and at the end of the run.

All logs are local. Nothing is logged over a network.

## 5. Decisions and remaining owner questions

The owner decided on 2 December 2026, 17:01Z ([#667 issuecomment-7352792950](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7352792950) item 1):

- **External traffic (N1): decided.** See section 3.1.
- **Delegated to R, decided with N, S, U and K (not frozen yet):** cycle length and module
  order (U2); integrity checks per cycle, after relevant fault injections, around cold
  starts and at shutdown (S2); the fault-injection schedule (N2, S1); reproducible
  workloads and measurement methods. They are frozen under section 6 before execution.
- **Budget authority:** ADR-R02-L1-BUDGETS-20261127 sets the tier-1 product targets and delegates profile-bound technical budgets to R with the specified consultations. Owner-reserved changes remain owner decisions; existing performance budgets and acceptance criteria are not lowered.

## 6. Freeze rule

A module is frozen in one commit before the first VM-FR rehearsal run that uses it.
A frozen module or limit is never changed after a failed run.

## 7. Not covered here

- The stable combined final image, the second half of row 2 box 1. It does not exist yet, so this preregistration closes that box only partly.
- The physical run (row 2 box 3), which is an owner lever.
- Acceptance of any criterion: a preregistration accepts nothing.
