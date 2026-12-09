# FR-R02 combined workload preregistration (draft, 2 December 2026)

**Status: DRAFT. Only section 3.1.1 is frozen (2026-12-09 UTC, source commit
`769eed7a5b2ac10c29877e140e33e4c9f5be9e9e`).** Every other section is not binding
until a freeze commit names its UTC date and source commit. Inputs were requested from S, N and U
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
the broker handle and socket count is back to baseline (no leak; [#779](https://github.com/BaryonOS/BaryonOS/pull/779), landed as `bb33325e`, provides the native baseline marker and positive and negative checks for one designated client per boot; see [the scoped evidence](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7387027902)). The rules for per-cycle re-grant and comparable baseline sampling are frozen in section 3.1.1; their implementation for the 24-hour boot remains open, and the freeze cites the marker for a §3.1 fault row or the 24-hour run only after the slice covering that use has landed. A revoked grant stays
denied after reconnect; the DHCP lease is re-acquired; no unauthorised frame reaches the
peer.

### 3.1.1 Per-cycle broker baseline (BASE_n): frozen 2026-12-09

Frozen on 2026-12-09 (UTC) against main `769eed7a5b2ac10c29877e140e33e4c9f5be9e9e`.
Sources: N's 5b contract at
[`c48a1376`](https://github.com/BaryonOS/BaryonOS/commit/c48a1376aa81f00c58ea9bf2f290e3835367f23c)
(`docs/implementation/NET-BROKER-BASEN-DESIGN.md`, sections "Proposed broker mailbox" and
"Comparable sampling and runner proof"); R's two-slot rule
([c7385183094](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7385183094));
K's sample point P1 ([#779 c7385518374](https://github.com/BaryonOS/BaryonOS/pull/779#issuecomment-7385518374));
R's window rules ([c7544646109](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7544646109));
K's GO with pins ([c7547128843](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7547128843),
nit n1 in [c7547667015](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7547667015));
and N's deltas d1–d3 ([c7548070769](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7548070769)).
This freezes the rules that the cycle runner applies. It does not claim that the
implementation exists. A VM-FR run that uses these rules waits until N's broker intake
and K's kernel cycle path have landed and K has reviewed them.

**Kernel and service order (K's pins; the service side is N's).** No step waits for a
service mailbox acknowledgement.

1. **Profile.** Words 704 (slot A) and 712 (slot B) of the network service's startup
   page hold the slot generation. Both are zero at boot, and 0 means "no tuple".
   Generations start at 1 and advance by a checked +1. The cycle TEST feature is
   compile-time exclusive with `test-volume-dest-format-closed`, with every product
   profile and with `native-smp`.
2. **Teardown.** The kernel closes A's two service-side handles after A's AFTER verdict
   and B's two handles at B's kernel-observed exit. Only `Ok` or `BadHandle` is accepted.
3. **Re-grant precondition.** Both close records exist, and `resolve(service, old)`
   returns `BadHandle` for all four old values. Word 536 (the disabled mask) is
   diagnostic: it may fail a run, but it never gates or triggers a grant.
4. **One kernel pass** under the existing serialisation boundary: grant A' and write
   56/64/72; grant B' and write 80/88/96; then write generation 704, then 712. Both new
   clients stay unrunnable. A grant error ends the TEST with `NETSVC:FAIL:BASELINE_REBIND`,
   and no partial pair runs.
5. **P1 before every client marker.** A' and B' stay parked until the kernel takes the
   cycle's P1 sample at the service's first NIC syscall with word 400 = 1, both grants in
   kernel records and word 432 equal to its cycle-start value. The kernel then enqueues
   A', then B'. No eligible syscall within K's fixed tick budget fails the TEST; the run
   record states the budget value.
6. **Service side (N).** At the loop boundary, before reading 704/712, the service retires
   every slot whose old handles return `BadHandle` (pending reply first, then sockets). A
   repeated generation is a no-op. A new generation for a slot that is still live, or a
   skipped, rolled-back, invalid or overflowing generation, terminates the probe before any
   owner change is published. After the rebind, requests are authenticated only through the
   kernel-reported sender and the new slot binding (56/64/72 or 80/88/96). The old PID and
   handles never admit a request.
7. **Bounded end.** The cycle count N is a compile-time constant. There is no re-grant
   after cycle N; the service takes its ordinary shutdown path (both slots retired,
   word 528 = 1).

**Runner rules (R).**

1. **Window bounds.** Window n opens at `CYCLE:BEGIN:<n>` and closes at
   `CYCLE:BEGIN:<n+1>`; the last window closes at the bounded cycle-end marker of the TEST
   teardown. n starts at 1 and increases by exactly 1. A gap, a repeat or a missing end
   marker fails the run.
2. **Late BASE.** A BASE pair after the first client marker of either role (A or B) in
   the same window fails the run.
3. **BASE_1 in the cycle profile** is the cycle-1 P1 sample, taken under the same
   invariant as every BASE_n. The existing single-cycle BASE_1 behaviour applies only to
   the existing single-cycle profile.
4. **Counts per window.** Exactly one BASE pair, exactly one A AFTER pair and exactly one
   A verdict. Zero or two of any of them fails the run. B's markers are diagnostic and are
   never part of a pass.
5. **Pass and fail.** `BASE_n == BASE_1` and `AFTER_A,n == BASE_n` are judged on the
   engine handle count. The socket
   counter (word 672) can only fail a run, never pass it. Any `NETSVC:FAIL:*` line,
   including `BASELINE_REBIND`, fails its window. A pass needs raw QEMU exit 33. The
   registered omitted-retire mutation expects raw exit 35 together with its named FAIL line.

Not frozen here: the cycle length N and the module order (section 3.2), which follow the
calibration cycle, and the use of BASE_n for a section 3.1 fault row.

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
