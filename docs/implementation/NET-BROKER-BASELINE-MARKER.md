# Network broker baseline-count marker (FR-R02 step 4)

Status: draft contract; slices 1 to 4 implemented (slices 2 and 3 on the backup branch
`n/fr-r02-s2-measure-wip`, to be moved onto #779 with slice 3b's CI job). Owner: N. Consumer: R's FR-R02
preregistration ([#749](https://github.com/BaryonOS/BaryonOS/pull/749), §3.1 and §3.2).

## Purpose

After step (4) of every FR-R02 cycle, the broker's live handle count and live socket
count must equal the counts recorded before the cycle's first network action. Any
difference fails the cycle. There is no limit value: the comparison is strict equality.

## Security invariant

1. No new syscall, capability, right, IPC message type or tag. The check observes; it
   never grants, extends, relaxes or revokes anything.
2. Counts come from state that already exists:
   - **Sockets:** the broker's own socket table, `Service::live_sockets()` in
     `services/network-service`. It counts owner TCP sockets whose transport state is not
     `Closed`; an unreadable state counts as live, so the check fails closed.
     `Counters::opened - Counters::closed` is not used, because `closed` counts only
     `CloseTcp` requests and misses retire, revoke and timeout.
   - **Handles:** the kernel capability engine's existing non-mutating snapshot,
     `process_usage(service_pid).handles`. This is kernel truth, not a self-report.
3. The ring-3 service only publishes its socket count into its existing report page,
   like the counters at offsets 432 to 552. The kernel treats the word as untrusted data
   that can only fail a run. Limit: a compromised service could report a false socket
   count; the handle count cannot be forged from ring 3.
4. The report is read-only: no path leads from a marker back into broker, grant or
   engine state. Markers go to the local serial log only.

## Sample points

All sample points are kernel-observable events, never the service declaring itself idle
(that would be circular). R's decision (a) to (e) on
[#749 issuecomment-7378239496](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7378239496)
applies.

- **BASE (BASE_1):** the network owner's first NIC syscall after its ready word (report
  word 400 equal to 1). That syscall is the service's first network action and precedes,
  on the same pass, its first app receive; a timer poll could observe the ready word only
  after a request was already handled. The requests word (432) must still be 0; otherwise
  the run fails with `BASELINE_LATE`.
- **BASE_n, n > 1 (24-hour boot, decision (d)): open.** The current service binds exactly
  two app slots at boot, retires a slot for good once its client's endpoints go, and exits
  when both slots are retired, so one boot cannot serve a second cycle's clients. It also
  keeps a retired slot's two endpoint handles until its own teardown: a wire `Retire` only
  marks the slot, and the service closes the handles only when a send or receive on them
  fails. After a normal `Retire` and exit, the service-owned ingress endpoint keeps
  returning `Again`, so no failure occurs. A native trace (temporary diagnostic patch, not committed, `baseline`
  profile at `1f2c454e`, app B held 300 ticks) showed the service's handle count at 6 from
  app A's exit through app B's whole run, falling to 0 only after word 528 was set.
  BASE_n therefore needs a slot re-binding design first (N), in which the previous
  cycle's slot handles are closed at a kernel-ordered point, with a sample point
  after that close; the runner then requires
  BASE_n == BASE_1 for every n. Until then the marker covers the cold-start series only.
- **AFTER (decision (a)):** at the exit of the cycle's one designated step-(4) client,
  before its engine record dies. At that point no other client of the cycle holds a
  connection. The client contract: it closes every connection and observes a terminal
  state through `State` (`Closed`, or `TimedOut` for a connect that timed out) before it
  exits, so no settle time (a new number) is needed; it keeps its service endpoints open
  until it exits: if a client endpoint goes earlier, the service closes that slot's two
  handles only when a later send to the slot's reply endpoint, or a receive, fails, at a
  pass that depends on scheduling, so the AFTER sample could count either handle set. The
  host tests show that a socket no longer counts as live at the tick on which `State`
  first reports `TimedOut`.
- **Shutdown word (decision (b)):** the service sets report word 528 to 1 before it closes
  any handle of its teardown, and then exits. An AFTER sample that sees 528 != 0 fails as
  `BASELINE_LATE_AFTER` and never passes.

## Verdict

At the designated client's exit the kernel decides, in this order, with the pure function
`kernel_core::net_baseline::verdict` (host-tested):

1. **Missing (decision (e)):** no BASE, the service is already gone (the device-reset
   pattern), or an engine record is unreadable: `NETSVC:FAIL:BASELINE_MISSING`. Two
   unreadable records never compare equal.
2. **Late:** word 528 != 0: `NETSVC:FAIL:BASELINE_LATE_AFTER`.
3. **Strict equality (decision (c)):** `process_usage(service).handles` and
   `live_sockets()` (word 672) at AFTER both equal BASE: `NETSVC:BASELINE:PASS`; any
   difference, up or down: `NETSVC:FAIL:BASELINE_LEAK`.

Every failure stops the run. A designated client that never exits produces no verdict
line; the runner fails that cycle as missing, and never skips or passes it.

**Scope.** The verdict applies only to the designated step-(4) client of a cycle profile
and to slice 4's leaking-client case. The existing multi-client native cases (DHCP,
normal, revoke, slirp, link, device reset) keep printing AFTER at every client exit as
diagnostic lines, with no verdict and no failure on word 528. Their PASS markers are
unchanged.

**Positive profile (slice 3b).** `test-net-service-baseline` (runner case `baseline`) is the
normal two-app profile with app A as the designated client. App B starts in mode 13: before
any traffic it waits (at most 3,000 ticks) until the kernel writes word 112 = 1, which the
kernel does once, only after it has recorded app A's exit and verdict; if app B were already gone the run fails as `BASELINE_ORDER`. The legacy m2 kernel refuses the profile at compile time. At app A's exit, app B is alive, holds
no socket and keeps its slot, so the sample must equal BASE unless app A leaks. A boot with
literally one client cannot pass: that client is the last to exit and meets the teardown.
App B then runs the unchanged normal workload, so the normal checks still apply; the runner
also requires app A to exit first.
After app A's PASS (slice 5a), the kernel closes the two service-side handles it granted for
app A's slot, using its own boot record, and accepts only Ok or BadHandle. The service's next
receive on that slot fails and it disables the slot, so its word 536 is 1 at exit; app B's
diagnostic AFTER pair shows the lower handle count.

## Markers

Per boot, in serial order:

```
NETSVC:BASELINE:HANDLES:<20 digits>     once, BASE_1
NETSVC:BASELINE:SOCKETS:<20 digits>     once, BASE_1
NETSVC:AFTER:HANDLES:<20 digits>        diagnostic: at every client exit while the service lives
NETSVC:AFTER:SOCKETS:<20 digits>        diagnostic: as above
NETSVC:BASELINE:PASS                    designated client only, right after its AFTER pair
```

In a cycle profile, each cycle n contributes `CYCLE:BEGIN:<n>`, then (once BASE_n is
designed) its BASE_n pair, then the designated client's AFTER pair and exactly one verdict,
before `CYCLE:BEGIN:<n+1>`.
The runner requires these markers at their serial positions and recomputes the equality
from the printed values itself; it does not trust the verdict line alone.

## Cycle-start event (agreed with K)

R's combined-cycle runner has no cycle-start event yet. One event serves both BASE_n and
K's end-of-cycle memory report (#749 issuecomment-7377802522, item 7). K gave GO on the
name and format, with call-site conditions
([#749 issuecomment-7378882901](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7378882901)):

```
CYCLE:BEGIN:<20 digits>
```

1. **Kernel-observed and deterministic.** The kernel prints it from a kernel-held `u64`
   cycle counter, at the point where it makes the first process of step (1) of that cycle
   runnable. No host time, runner time or ring-3 word is input to the event or its index.
2. **Exactly once per cycle, before step (1),** carrying the cycle index. The index starts
   at 1 and increases by one per cycle; nothing else writes it. Each cold-start boot runs
   one cycle and prints `CYCLE:BEGIN:00000000000000000001` once.
3. **No new syscall, capability, right or IPC tag.** It is a serial line in the kernel's
   existing spawn path. Its sample point is not BASE_n (see BASE_n above).
4. **Runner checks.** The runner fails on a missing, duplicate or out-of-order index, and
   on any cycle marker (BASE_n, AFTER, verdict, K's memory lines) that is not between its
   own `CYCLE:BEGIN:<n>` and `CYCLE:BEGIN:<n+1>` (or the end of the boot).

K's call-site conditions:

- **Commit point:** one feature-gated `cycle::begin(image)` call after every authority and
  capacity check of the launch and before `spawn_process_from` (on main: in
  `supervisor::spawn_checked`), so a denied spawn is never counted and the line cannot
  race the child's first instruction.
- **Static designation:** the step-(1) image is a compile-time constant of the cycle
  profile, compared with the image `check_launch` returns; never a ring-3 word or a spawn
  argument. The step-(4) client slot is designated the same way.
- **Latch:** `Armed` at boot. A designated launch while `Armed` advances the counter
  (`checked_add`; overflow fails the run), prints the line and switches to `Begun`. A
  launch while `Begun` (a crash-recovery restart inside the cycle) prints nothing. The
  latch re-arms at the kernel-observed exit of the designated step-(4) client; a step-(4)
  exit while `Armed` prints `CYCLE:ORDER_FAULT`.
- **Order at the step-(4) exit,** under one kernel lock, before the client's engine record
  dies: this contract's AFTER pair and verdict, then K's `MEM:CYCLE:<n>` and `MEM:PROC`
  lines, then the re-arm. The counter belongs to K's `diag-cycle-memory`; this contract
  only reads it.
- **Gating:** counter, latch and event compile only under the cycle profile's feature,
  with a `compile_error!` against product profile features.

K builds the event, latch and memory lines in `diag-cycle-memory` after the A03 K PR.
BASE_1 stays at the first NIC syscall after word 400, guarded by word 432 == 0, because the
service may become ready before or after `CYCLE:BEGIN:1`. BASE_n stays open (see BASE_n):
the cycle-start point alone does not exclude the previous cycle's pending retire closes.
PIDs strictly increase and are never reused within a boot, while kernel process slots are
reused; the re-binding design therefore identifies the designated client per cycle by its
static image and slot, and may print its PID inside the window (K's offer).

## Slices

| Slice | Content | State |
|---|---|---|
| 1 | `Service::live_sockets()` and host tests: a leaked socket keeps the count above baseline; close, revoke, connect timeout and retire of a live socket return it to baseline | implemented |
| 2 | service publishes the count (report word 672) and sets word 528 before its teardown; shared kernel helper in `kernel/src/m2/m3/network.rs` samples BASE_1, prints diagnostic AFTER lines from `network_dhcp.rs` (DHCP, slirp) and `network_service.rs` (link, device reset, revoke), and judges a designated client with `kernel_core::net_baseline::verdict` | implemented on `n/fr-r02-s2-measure-wip`; the slice 3b profile `test-net-service-baseline` designates app A |
| 3 | runner checks in `tools/run_network_dhcp.py` and `tools/run_network_service.py` that accept the diagnostic lines, with unit tests that reject missing, duplicate, out-of-order and unequal markers; a positive native case with one designated step-(4) client | 3a (shared parser `tools/net_baseline.py`, diagnostic pair counts pinned from stored native serial, unit tests) implemented on the backup branch; 3b (profile `test-net-service-baseline`, runner case `baseline`) implemented there: local native runs pass (raw 33, three before and three after K's review conditions), and a local red control in which app A exits with one connecting socket fails as `BASELINE_LEAK` (raw 35); its CI job is with CI |
| 4 | negative native case: a client that leaks one socket must fail with `BASELINE_LEAK` | implemented on the backup branch: profile `test-net-service-baseline-leak` (runner case `baseline-leak`), the slice 3b profile in which app A (mode 14) opens one more connection and exits without retiring. The runner passes only if the boot stops at app A's exit with raw 35, AFTER showing BASE's handles and exactly one more socket, and `NETSVC:FAIL:BASELINE_LEAK` as the last line; app B never runs. The leak's SYN may reach the peer first, so the only peer error accepted is `second connection to a port of the peer`. Three local native runs: raw 35, `passed=True`; its CI job is with CI |
| 5a | BASE_n step 1: the kernel closes the designated client's slot handles in `observe_exit`, after the AFTER verdict and before the record dies (`baseline` profile only); the kernel and runner require service word 536 = 1; host test for `retire_slot` after a wire `Retire` | K GO, designated slot only (#779 issuecomment-7386284226). Three local `baseline` runs: raw 33, AFTER 6/0 == BASE 6/0; `baseline-leak` raw 35; `normal` raw 33. Local mutation run with `slot_handles` left at (0, 0): raw 35, `NETSVC:FAIL:SERVICE_EVIDENCE` (no PASS) |

Coverage note: §3.1 requires the check after every network fault row. Until slices 2 to
4 cover each row, the freeze must not cite this marker for an uncovered row. BASE_n for the
24-hour boot is open (slot re-binding design, see BASE_n).
