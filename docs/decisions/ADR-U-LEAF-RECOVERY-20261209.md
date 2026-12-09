# ADR-U-LEAF-RECOVERY-20261209 — Per-leaf presentation recovery in the window session (#589 option C)

**Status:** proposed. Drafted by Specialist U on 9 December 2026 under the
project owner's decision on #589 (issuecomment-7551034046), which selects option
C as the final architecture and rejects option A. K owns the kernel side and B
the security review; both confirmed their roles (K: #614 issuecomment-7551061206
and issuecomment-7551066562; B: #564 issuecomment-7551228435). No code may
implement this ADR before K and B co-sign an exact head. Option B (fallback
banner, `WINDOW:COMPOSITOR:RETIRED:<mask>` marker, negative native case, #973)
stays the shipped behaviour until then and does not wait for this ADR.

**Context:** on main, a leaf whose surface reply never arrives is retired inside
the compositor only. The compositor records it in private word 536
(`retirement::MASK_OFFSET`); the word is observational and grants nothing.
`window_retirement::authorize` refuses both `Restart` and `Retire` while the
compositor is `PROCESS_RUNNING` (-9), so window-init cannot restore one leaf
while the compositor lives. The only recovery is the group restart, which
pauses and rebinds every healthy peer. The owner's requirements for C:

- R1. Restore only the affected app's presentation; the compositor and healthy
  peers keep running.
- R2. Revoke the old reply handles: no replay, no stale handle and no
  unauthorised re-issue.
- R3. Bound recovery attempts per affected app.
- R4. Grant no capability wider than strictly needed and reuse existing kernel
  mechanisms.
- R5. Keep the group restart only for a real compositor failure.

**Decision (proposed):**

1. **One new phase, same syscall.** `window_retirement::Phase` gains
   `Leaf(i)` (args[2] = 2, args[3] = leaf index 0 or 1; every other argument
   word stays zero). No new syscall number, capability right or handle type
   (R4).
2. **Caller and preconditions.** Only window-init may call it, with the same
   launch, image and compositor-process checks as today. Unlike `Restart` and
   `Retire`, `Leaf(i)` requires the compositor to be `PROCESS_RUNNING` and
   app `i` to be registered and not `Dead` or `Dying`. A dead compositor keeps
   the existing `Retire` then `Restart` path only (R5).
3. **Trigger needs kernel-verifiable evidence.** Init alone is not enough:
   `app_graphics[i]` always belongs to the current epoch, so it cannot show
   that a leaf is retired. Recovery requires kernel-held evidence that leaf `i`
   is retired, for example a prior compositor-initiated per-leaf retirement call
   recorded by the kernel, or a kernel-side reply timeout. The compositor's
   word 536 stays observational and is never read as authority.
4. **Revoke, then re-issue, for one app only (R1, R2).** The kernel closes
   the four handles of app `i` recorded in `app_graphics[i]` (surface send and
   reply, input send and reply) and bumps both `surface_epoch` and
   `input_epoch` for that leaf (checked; overflow returns -7). Old reply
   channels are destroyed, not reused. Requests from leaf `i` already queued on
   the shared ingress are purged or rejected by epoch. The peer's handles,
   epochs and document state are not touched. Two mechanisms do not exist yet
   and are K's design, under B's review:
   - kernel-owned records of the compositor-side per-leaf handles (reply TX,
     leaf routing), because today only the app side is recorded and the
     compositor's copies live in compositor-writable memory;
   - delivery of the new handles and epochs to a running app and compositor
     (a kernel-written page or a typed message), including the read race.
     `construct_group` writes only into the startup pages of freshly spawned
     processes, so it cannot be reused unchanged.
5. **Bounded attempts (R3).** A kernel counter per app permits at most two
   `Leaf(i)` recoveries per group generation. A third request returns -9 and the
   leaf stays retired with the option B banner. A group restart, which happens
   only after a real compositor failure, resets the counters.
   The attempt is counted before the commit and refunded only when nothing was
   closed. B may change the cap of two.
6. **Atomicity.** Before the first close, the kernel checks the app and
   compositor slot counts and the node and endpoint quotas for leaf `i`. The
   check, close and mint run under one kernel lock hold, with `Dead`/`Dying`
   re-checked at commit. `app_graphics[i]`, the compositor-side records, the
   epochs and the counter are committed together, so a later group `Retire` or
   `Restart` closes the current handles, not stale ones. An app blocked on a
   closed reply channel gets a defined error. If a precheck fails, nothing is
   closed and the leaf stays retired.
7. **Observable result.** The kernel prints
   `WINDOW:LEAF_RECOVERED:<leaf>:<epoch>`. The compositor clears the leaf's bit
   in word 536 only after it receives a first frame on the new epoch.

**Simplification analysis (Ponytail Ultra):** not built: automatic recovery
inside the kernel (init asks; the kernel only checks and executes), a separate
recovery syscall, a new right bit, an app-facing API, recovery of the
compositor itself (the group restart covers it), and support for more than two
leaves (the group is fixed at two apps). Reused: `authorize`, the
`Engine::close` loop and the existing surface and input epochs. New and
unavoidable: compositor-side handle records and delivery of new handles to a
running process (item 4).

**Security review questions for B (to answer before acceptance):**
- S1. Can a misbehaving app force repeated recoveries to starve the peer? Item 5
  bounds this; B to confirm that two attempts per generation is the right limit.
- S2. Can a reply minted before the epoch bump be delivered after it? Item 4
  claims not; B to verify against the IPC reply path.
- S3. `Leaf(i)` is a new authority, not a subset of the group restart: the
  restart needs a dead compositor, while `Leaf(i)` acts on a live one. Without
  item 3, a compromised window-init could cut off a healthy app's presentation.
  B to confirm that item 3 and the attempt bound are sufficient.
- S4. The phase decoding allows `args[3]` only for `Leaf`, with index 0 or 1,
  and keeps -1 for every other nonzero word. The `PROCESS_RUNNING` refusal and
  the adapter's dead-compositor test become conditional on the phase.

The constraints in items 3, 4 and 6 and in S3 and S4 come from an ECC security
review of the first draft. That review was by an AI and is not B's review.

**Questions for K:**
- K1. Which handle-delivery mechanism for a running process (item 4) is the
  smallest change, and can it share code with `construct_group`?
- K2. Do per-leaf epochs live next to `surface_epoch` and `input_epoch` in the
  window runtime, and how does the shared ingress reject a request carrying an
  old epoch?

**Acceptance evidence required:** host tests for every refusal (-5, -1, -9,
-7) and for the attempt bound; a native case extending `--leaf-loss` in which
the leaf is restored while the peer receives input throughout, the document
state is unchanged and lock then unlock still works; and a native negative case
showing that an old reply handle fails after recovery.

**Rollback:** remove `Phase::Leaf` and its counters; option B (a retired leaf
with the fallback banner) remains the behaviour.
