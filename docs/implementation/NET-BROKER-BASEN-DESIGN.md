# FR-R02 BASE_n: slot re-binding design (draft for review)

Status: proposal (N, 3 December 2026), not implemented. **K: GO for option A with conditions** ([#779 issuecomment-7385518374](https://github.com/BaryonOS/BaryonOS/pull/779#issuecomment-7385518374)); B review of the post-boot grant pending. Originally for review by K (kernel grant point), B (changed trust boundary), and R (24-hour runner, decision (d)). Not implemented. Amends the BASE_n bullet of
docs/implementation/NET-BROKER-BASELINE-MARKER.md once agreed.

## Facts (code reading at 1f2c454e; the Retire point is confirmed by a native trace)

- The kernel binds the service's clients only at boot: `channel()` per app,
  service words `56+24i`/`+8`/`+16`, app slots 1 and 2 fixed (`network_service.rs`).
  No path grants a running process a new endpoint pair:
  - spawn delegates only to a new child;
  - RECV is not transferable over IPC;
  - the service refuses received caps;
  - ring 3 cannot create endpoints.
- Retire does not close the slot's handles. **Confirmed by a native trace** (temporary, uncommitted diagnostic, `baseline` profile at `1f2c454e`, app B held 300 ticks after app A's exit). The service's handle count stays 6 from app A's exit (tick 466) through app B's whole run. It falls 6 → 0 only at tick 1225–1226, after word 528 = 1, i.e. in teardown.
  - A client's wire `Retire` (lib.rs `Operation::Retire`) only sets `retired`.
  - The two handles are closed only when `send(reply)` or `receive(ingress)` fails (service.rs).
  - After a normal Retire and exit, the ingress endpoint is service-owned and keeps returning `Again`, so the handles stay until teardown.
  - **Contract correction (separate change, not on #779):** "closes a retired slot's endpoint handles on a later pass than the client's exit" is inaccurate. On the wire-Retire path they are never closed before teardown.
- Single-cycle latches in the kernel:
  - `snapshots[slot]` once (`EXIT_SLOT`);
  - `runtime().baseline` once;
  - the app-B release once;
  - `poll` finishes when every snapshot is set.

## Options

| | Design | Verdict |
|---|---|---|
| A | Kernel re-grants a fresh endpoint pair to a free service slot at the cycle start; the service picks it up from its own words | **Proposed** |
| B | Restart the service per cycle (new owner, BASE_n = its first NIC syscall) | Rejected: exit cleans up everything, so a leak that accumulates across cycles in one broker becomes invisible. That cross-cycle leak is what the 24-hour boot must detect |
| C | Pre-bind a pool of N×2 slots at boot | Rejected: cycle count is unbounded over 24 h; handle capacity; BASE_n would fall by construction instead of staying equal |

## Option A

1. **The kernel closes the slot's handles, ordered after the AFTER sample (K).**
   - This is not done on wire Retire. The normal client calls `session.retire()` and then exits (client.rs), and AFTER is sampled at that exit with strict equality.
   - A service-side close on Retire would make AFTER read BASE-2 or BASE depending on scheduling, and would break the `baseline` PASS on #779.
   - Instead, `observe_exit` closes the two handles the kernel granted for that slot in the service's table, after `network::baseline::after` and before `process_died`.
   - The service then sees -4/-9/-10 on its next receive or send and takes its existing tolerant retire path (`disabled[slot]`).
   - This only removes authority, so no service-side change is needed for the close.
2. **The free-slot condition is kernel truth, not a service claim.**
   - The kernel remembers the two handle indices it granted per slot.
   - Because of step 1 a slot is free at the latest from the designated client's exit onward, so a re-grant cannot race an asynchronous close.
   - The kernel still checks that both indices are unoccupied before granting. A still-occupied slot → `NETSVC:FAIL:BASELINE_REBIND` (exit 0x11, raw 35), with no wait or retry.
3. **The re-grant point is NOT `cycle::begin`.**
   - K's agreed text keeps `CYCLE:BEGIN` a serial line whose sample point is not BASE_n, and its commit point lies before `spawn_process_from`.
   - The grant needs the client process to exist: the app owns the reply endpoint, and its PID goes into the service word.
   - So the re-grant happens after the cycle-n network client has been created and before it is runnable.
   - It uses the boot `channel()` sequence with the same rights as at boot and no new right: create_endpoint, derive RECV, bootstrap_delegate SEND.
   - The kernel writes the new handles and client PID into the slot's service words, then increments a per-slot generation word (new report word, kernel-written).
   - Open: which harness spawns the cycle-n clients. The fixed-slot manifest (later slots Dead, `image_elf` = None) does not fit `spawn_checked` taking the first Dead slot; R's combined-cycle runner decides this.
4. **Service intake (N).**
   - At the loop top the service compares each slot's generation word with its cached value.
   - On change, it reloads the handles and PID from its own words and resets the owner (`retired=false`, new PID in `Configuration.pids`).
   - It accepts this only for a disabled slot; a change on a live slot → service fail.
5. **BASE_n sample:** in the kernel, right after the re-grant and before the client is runnable.
   - Handles come from `process_usage(service).handles`; sockets from word 672.
   - Printed as `NETSVC:BASELINE:HANDLES|SOCKETS` after `CYCLE:BEGIN:<n>` and before the cycle's first client marker.
6. **What BASE_n == BASE_1 still catches.**
   - The slot's own two handles are equal by construction: they were freed and re-granted.
   - The check therefore detects service handles outside the slots (for example received caps not closed, or other per-cycle handles) and live sockets that outlast the cycle (word 672).
   - The runner requires strict equality for every n and fails on a missing BASE_n.
7. **Kernel latches become per cycle:**
   - `snapshots[slot]` and the app-B release are reset by the re-grant for that slot only;
   - `poll` finishes on the last cycle.

## Security invariant (to confirm with K and B)

- No new syscall, capability type, right or IPC tag.
- The re-grant reuses the boot delegation and gives the service exactly the rights it had at boot, only for a slot the kernel itself observes as empty.
- The new trust-boundary aspect is that a kernel grant now happens *after* boot into a running process. That needs B's review.
- Report words stay untrusted data that can only fail a run.

## Slices (after review)

| Slice | Content | Owner / review |
|---|---|---|
| 5a | Kernel closes the slot's two recorded handles in `observe_exit` after `baseline::after`, before `process_died` (Ok or BadHandle only); native case: AFTER unchanged (6/0 PASS), the service reaches its tolerant retire path; contract sentence corrected | K review |
| 5b | Kernel re-grant in the same pass as `spawn_process_from` (not at `cycle::begin`); names the generation-word offset; `BASELINE_REBIND` and quota/invalid negative cases | K review, B review |
| 5c | Service generation intake, plus a negative test (change on a live slot) | N |
| 5d | Two-cycle native profile: BASE_2 == BASE_1, PASS per cycle; leak in cycle 2 → LEAK | K; CI job |

## K's conditions (GO for option A)

1. **Close (5a):**
   - `Engine::close(pid, handle)` is pid-scoped, and handles carry a generation, so a stale value only yields BadHandle.
   - The kernel records the two handle values per slot and closes them in `observe_exit`, after `network::baseline::after` and before `process_died`.
   - It accepts only Ok or BadHandle; anything else fails the run.
2. **Re-grant (5b):**
   - Done in the same kernel pass as `spawn_process_from`, using the boot `channel()` sequence and its rights, with no helper alias.
   - Free check: `resolve(service, old) == BadHandle` for both recorded handles, together with the kernel record. Otherwise `NETSVC:FAIL:BASELINE_REBIND`.
   - Quota or Invalid during the grant gets its own fail marker, never a panic.
   - Publishing order: handles and PID first, the generation word last.
   - Single-CPU only: `native-smp` together with the cycle profile is a `compile_error!` until release/acquire publishing exists.
3. **BASE sample point (P1 kept; BASE_1 does not move).** One invariant for every n:
   - ready word 400 is set;
   - all cycle-n grants are in place;
   - no cycle-n request has been handled (word 432 at its cycle-start value).
   - Today's BASE_1 point meets it. The kernel asserts the invariant at both BASE_1 and BASE_n.
   - This fixes R's runner rule to P1 for every BASE sample.
4. Word 672 (sockets) stays untrusted data that can only fail a run.

## R's answers ([#749 issuecomment-7385183094](https://github.com/BaryonOS/BaryonOS/pull/749#issuecomment-7385183094))

- Every cycle repeats cycle 1's client set. Both slots, A and B, are re-granted per cycle.
- One BASE_n is sampled after the last re-grant and before any cycle-n client runs.
- A (slot 1) stays the declared step-(4) verdict client; B stays diagnostic.
- K's guest-side cycle path (#802) spawns the cycle-n clients: `CYCLE:BEGIN` commit, then `spawn_process_from`, with the re-grant between create and runnable. The host runner never spawns.
- **BASE_1 alignment, open:** today BASE_1 is the service's first NIC syscall after ready word 400, with requests word 432 = 0. That is "before the service handled any request", not "before either client runs".
  - The counts are the same: clients cannot change the service's handle count, and received caps are closed in the same pass. Sockets are 0 before the first request.
  - The sample point is not identical, though. Whether BASE_1 must move to "after both boot grants, before either client is runnable" is part of the K review.
- **Two sample points, and why their counts must agree.**
  - Point P1 (today's BASE_1): the service's first NIC syscall after ready word 400, with requests word 432 = 0.
  - Point P2 (R's point): after both client grants, before either client is runnable.
  - Handles: between P2 and P1 the service's handle count cannot change.
    - Clients hold only SEND rights to the service's ingress. No client action can add a handle to, or remove one from, the service's table.
    - Caps a client sends along are closed by the service in the same pass in which it receives them.
    - The service handles no request before P1 (word 432 = 0 is checked there).
  - Sockets: 0 at both points, because a socket exists only as the result of a handled request.
  - If any of these premises fails, the counts may differ, and the runner compares like with like.
- **R's runner condition (accepted by R):** if K keeps P1 for BASE_1, then BASE_n is sampled at the analogous point in cycle n. That point is the service's first NIC syscall after the cycle-n re-grant, before it handles any cycle-n request, checked with a per-cycle requests count.
  - Otherwise both BASE_1 and BASE_n use P2.
  - Mixing P1 for BASE_1 with P2 for BASE_n is not allowed.

## Open questions

- K: does the capability engine support a kernel-side close of a handle in another process's table (step 1), and is "after client creation, before runnable" an acceptable re-grant point (step 3)?
- B/G: does a post-boot kernel grant into a running process need an ADR before any 5b code?
- B: is a post-boot grant into the designated network owner acceptable under the Security Floor if it is limited to kernel-observed free slots?
