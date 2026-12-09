# ADR-U-LEAF-RECOVERY-20261209 — Per-leaf presentation recovery in the window session (#589 option C)

**Status:** proposed. Drafted by Specialist U on 9 December 2026 under the
project owner's decision on #589 (issuecomment-7551034046), which selects option
C as the final architecture and rejects option A. K reviewed the first draft
(`3c80fcb8`) with direction GO and amendments A1–A5 (#589
issuecomment-7551588877, code facts on main `9a4896f0`). B reviewed it with
direction GO and conditions B-LR-1..8 (#589 issuecomment-7551488187). This
revision writes both into the text. No code may implement this ADR before K and
B co-sign an exact head. Option B (fallback banner,
`WINDOW:COMPOSITOR:RETIRED:<mask>` marker and negative native case, #973) stays
the shipped behaviour until then and does not wait for this ADR.

**Context:** on main, a leaf whose surface reply never arrives is retired inside
the compositor only. The compositor records this in its private word 536
(`retirement::MASK_OFFSET`). The word is observational, grants nothing and is
never read by the kernel. `window_retirement::authorize` refuses both `Restart`
and `Retire` while the compositor is `PROCESS_RUNNING` (-9). The only recovery
is the group restart, which pauses and rebinds every healthy peer. Relevant
kernel facts (K):
- `app_graphics[i]` records only the app's four handles (surface send and
  reply, input send and reply).
- The compositor's reply TX handles for leaf `i` exist only in its own page
  (160+64i), and its ingress only at word 56.
- `surface_epoch` and `input_epoch` are each one value for the whole group. The
  kernel never checks them.
- Handles are `gen<<32|slot`. `detach` bumps the slot generation, so a stale
  value fails.
- The kernel stamps `sender_pid` on every message.

The owner's requirements for C:
- R1. Restore only the affected app's presentation; the compositor and healthy
  peers keep running.
- R2. Revoke the old reply handles: no replay, no stale handle and no
  unauthorised re-issue.
- R3. Bound recovery attempts per affected app.
- R4. Grant no capability wider than strictly needed, and reuse existing kernel
  mechanisms.
- R5. Keep the group restart only for a real compositor failure.

**Decision (proposed):**

1. **One new phase on the same syscall.** `window_retirement::Phase` gains
   `Leaf(i)`, encoded as args[2] = 2 and args[3] = leaf index. There is no new
   syscall number, capability right or handle type (R4). Phase decoding allows
   `args[3]` only for `Leaf`, with index 0 or 1. Any other nonzero word, or any
   other index, returns -1 (B-LR-8).
2. **Caller and preconditions.** Only window-init may call it, with today's
   launch, image and compositor-process checks. The `PROCESS_RUNNING` condition
   is an exhaustive match on `Phase`:
   - `Restart` and `Retire` still refuse a running compositor (-9).
   - `Leaf(i)` refuses a dead one, and app `i` must be registered and not
     `Dead` or `Dying`.
   - A dead compositor keeps only the existing `Retire` then `Restart` path
     (R5, B-LR-8).
3. **Evidence is kernel-held, epoch-bound and one-shot (A1, B-LR-1).** The
   kernel accepts `Leaf(i)` only if both recorded compositor reply TX handles of
   leaf `i` (item 4) no longer resolve, because their slot generation has moved.
   - The compositor's own leaf-retire path already closes them, so no new
     compositor call and no reply timeout are needed.
   - Window-init cannot produce this evidence.
   - After a recovery, the records hold the new, resolving handles. Evidence
     from an earlier epoch therefore cannot authorise cutting off a healthy,
     already recovered leaf, and each piece of evidence is used once.
   - A compromised compositor could produce the evidence, but it could already
     stop serving the leaf, and init must still ask.
   - The word 536 is never read as authority.
4. **Records, close set and delivery for leaf `i` only (A2, A3, R1, R2).**
   - **Records.** The kernel keeps per leaf a compositor-side record next to
     `app_graphics`: the reply TX IDs for surface and input, plus the leaf
     routing data. It never reads handles from compositor memory.
   - **Close set.** `Leaf(i)` closes the four handles in `app_graphics[i]`. It
     also closes the compositor's recorded reply TX handles for leaf `i` if they
     still resolve. The old surface and input reply endpoints are destroyed as
     objects: every remaining handle to them fails, and messages queued in them
     are discarded (B-LR-3). Nothing of leaf `1−i` is touched, and none of app
     `i`'s other handles (document, storage, network, keyring) are touched
     (B-LR-2).
   - **Mint.** The kernel mints new SEND leaves from the existing ingress root,
     plus new reply endpoints, from the same templates and with the same rights
     as `construct_group`; there is no widening (B-LR-2). Generation-checked
     slots ensure a stale value never resolves to a new object (B-LR-4).
   - **Delivery** follows the group-restart pattern for one leaf (K1). The
     kernel delegates the handles and writes app `i`'s page and the
     compositor's record `i` under the KERNEL lock before the syscall returns.
     Init then sends a notify message; IPC takes the same lock, so the writes
     are ordered before the re-read on SMP too. The peer's page is not written
     (B-LR-6). The per-leaf writers of `construct_group` (app record and
     compositor record `i`) become one helper used by both callers. Its group
     parts (new ingress, display and input objects, the startup pages of
     header, source, policy and init) stay out.
   - **Consumer changes.** Two are needed. U owns the compositor's runtime
     re-read of record `i` on init's notify (today it reads only at `_start`).
     A owns the SDK app's leaf-recovery control variant, which accepts an
     unchanged compositor PID (today `fail(15)`) and still requires both of its
     own leaf epochs to change. A torn or stale read fails closed and never
     misroutes (B-LR-6).
5. **Per-leaf epochs (K2).** `surface_epoch` and `input_epoch` become `[u64; 2]`
   arrays in the window runtime and are written into app record `i` and
   compositor record `i`. A group Restart bumps both leaves. `Leaf(i)` bumps
   only leaf `i`, with a checked increment that returns -7 on overflow. The
   compositor drops messages from leaf `i` (kernel-stamped `sender_pid`) whose
   payload epoch is older than the epoch in its re-read record `i`. Isolation
   between the leaves rests on `sender_pid`. No replay and no stale handle (R2)
   rest on the destroyed reply endpoints and the generation bump. The epoch is
   a consistency marker the app can predict, so a misbehaving app can disturb
   only its own leaf.
6. **Bounded attempts (R3, S1, B-LR-7).** A kernel counter per app permits at
   most two `Leaf(i)` recoveries per group generation. A third request returns
   -9, and the leaf stays retired with the option B banner. The attempt is
   counted before the commit and refunded only when nothing was closed. A group
   restart resets the counters. The total is therefore bounded by the existing
   group-restart bound. If an app can crash the compositor and group restarts
   are unbounded, that is a pre-existing availability issue, which this ADR
   names but does not widen.
7. **Atomicity (A4).** The whole syscall already runs under one
   `lock::KERNEL.lock_irqsave()` hold with interrupts off. `Dead` and `Dying`
   are re-checked at commit. Unlike `retire`, `Leaf(i)` must never panic on a
   close. Before the first close, the precheck resolves every handle and the
   slot, node and endpoint quotas for leaf `i`, so a close can return only `Ok`
   or `BadHandle`. `app_graphics[i]`, the compositor record, the epochs and the
   counter are committed together, so a later group `Retire` or `Restart`
   closes the current handles. If a precheck fails, nothing is closed and the
   leaf stays retired. An app blocked on its closed reply RX gets -4.
8. **Observable result.** The kernel prints
   `WINDOW:LEAF_RECOVERED:<leaf>:<epoch>`. The compositor clears the leaf's bit
   in word 536 only after it receives a first frame on the new epoch.

**Open point between K and B (to settle before co-signing):** B-LR-5 asks that
the epoch on shared-ingress requests be stamped by the kernel at send time and
checked at dequeue. K's design (item 5) keeps the epoch in the payload and has
the compositor check it, with isolation resting on the kernel-stamped
`sender_pid`. B is to confirm that item 5 meets B-LR-5's intent, given that an
old-epoch request can only come from app `i` itself. Otherwise the ADR adopts
kernel stamping.

**Simplification analysis (Ponytail Ultra):** not built: automatic recovery
inside the kernel (init asks; the kernel only checks and executes), a separate
recovery syscall, a new right bit, IPC capability transfer, a kernel purge of
the shared ingress, a reply timeout, an app-facing API, recovery of the
compositor itself (the group restart covers it), and support for more than two
leaves. Reused: `authorize`, the close loop, the group-restart delivery pattern,
the existing ingress root and the slot generations. New and unavoidable:
compositor-side handle records, per-leaf epoch arrays and the two consumer
changes.

**Ownership:** K owns `window_session.rs` and `window_retirement.rs` (phase,
records, per-leaf epochs, helper and counter). U owns the compositor re-read and
the epoch drop. A owns the app control variant. B owns the security review.

**Acceptance evidence required:**
- Host tests for:
  - every refusal (-5, -1, -9, -7) and the attempt bound;
  - the exhaustive `Phase` match (B-LR-8);
  - rights equality of the old and new handles (B-LR-2).
- A native case extending `--leaf-loss`: the leaf is restored while the peer
  receives input throughout, the document state is unchanged, and lock then
  unlock still works.
- A native negative case: after recovery, the app's old handle returns -4, and
  the compositor's send on an old reply TX returns -9 (or -4 if it closed its
  copy) (A5, B-LR-4).
- The positive recovery case also on the SMP window-session profile if one
  exists; otherwise recorded as not run (A5).

**Rollback:** remove `Phase::Leaf`, the records, the per-leaf epochs and the
counters. Option B (a retired leaf with the fallback banner) remains the
behaviour.
