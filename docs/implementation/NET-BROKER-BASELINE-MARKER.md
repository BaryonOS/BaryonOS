# Network broker baseline-count marker (FR-R02 step 4)

Status: draft contract, slice 1 implemented. Owner: N. Consumer: R's FR-R02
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

Both points are kernel-observable events, never the service declaring itself idle
(that would be circular).

- **BASE:** when the kernel first observes the service ready (report word 400 equal to
  1). The requests word (432) must still be 0; otherwise the baseline was taken after a
  network action and the run fails (`BASELINE_LATE`).
- **AFTER:** when the kernel observes the exit of the step-(4) client. The client
  contract: it closes every connection and observes a terminal state through `State`
  (`Closed`, or `TimedOut` for a connect that timed out) before it exits, so no settle
  time (a new number) is needed. The host tests show that a socket no longer counts as
  live at the tick on which `State` first reports `TimedOut`.

## Markers

In serial order, each exactly once:

```
NETSVC:BASELINE:HANDLES:<20 digits>
NETSVC:BASELINE:SOCKETS:<20 digits>
NETSVC:AFTER:HANDLES:<20 digits>
NETSVC:AFTER:SOCKETS:<20 digits>
NETSVC:BASELINE:PASS
```

On a difference the kernel prints `NETSVC:FAIL:BASELINE_LEAK` and stops. The runner
requires the five markers at their serial positions and recomputes the equality from the
four values itself; it does not trust the verdict line alone.

## Slices

| Slice | Content | State |
|---|---|---|
| 1 | `Service::live_sockets()` and host tests: a leaked socket keeps the count above baseline; close, revoke, connect timeout and retire of a live socket return it to baseline | implemented |
| 2 | service publishes the count (append-only report word); shared kernel helper in `kernel/src/m2/m3/network.rs` samples, compares and prints; used by `network_dhcp.rs` (DHCP, slirp) and `network_service.rs` (link, device reset, revoke) | not implemented |
| 3 | runner checks in `tools/run_network_dhcp.py` and `tools/run_network_service.py`, with unit tests that reject missing, duplicate, out-of-order and unequal markers | not implemented |
| 4 | negative native case: a client that leaks one socket must fail with `BASELINE_LEAK` | not implemented |

Coverage note: §3.1 requires the check after every network fault row. Until slices 2 to
4 cover each row, the freeze must not cite this marker for an uncovered row. The sample
points above cover one cycle per boot (the cold-start series). A per-cycle BASE for the
persistent 24-hour boot is not specified yet (open question on
[#749](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7377422980)); that
profile belongs to R's combined runner.
