# A03 trusted-dialog grant route (specification)

**Status:** design freeze for review; nothing here is implemented, built or
tested. GOLF A03 box 6 (#667 issuecomment-7341956645). Owner: Specialist A, with
U for every user-facing rule. This file is **part of** box 6; the box closes only
when the route is implemented and its native cases pass.

**Sources (decisions are cited, not repeated):**
- Draft: #536 issuecomment-7219926332 (A, 27 Nov), with K's Q4 answer in the
  same comment (bootstrap words, no new kernel feature).
- B Security Floor review: issuecomment-7222210086 (Q2, Q5, B1–B3).
- U review: issuecomment-7222312908 (Q1, Q3, U-R1–U-R3, session events, UX).
- K review of U-R1/U-R2 and the codec correction: issuecomment-7226875224.
- Delta reviews of this file at `be29c2b7` (#717): U issuecomment-7346137519
  (blocker: explicit and automatic deny were indistinguishable; fixed in
  sections 4, 6 and 8) and K issuecomment-7346216568 (GO with nits, folded in;
  native-step condition in section 9).
- Second delta round at `aa727dc2`: U GO (issuecomment-7346348518), K GO
  (issuecomment-7346433126), B review issuecomment-7346488259 (§2, §7, §11 GO;
  §8 additions D20, D21 and the owner-scope line folded in).
- Third delta at `711a0cdf`: B §8 GO (issuecomment-7346813766), U GO
  (issuecomment-7349411571). A Copilot review thread on section 5 (same-user
  lock and unlock between rounds) is folded in: `unlock_epoch` is compared for
  pending entries and at the commit, D19 is extended and a mutation control
  is added.
- Session principal: `A03-SESSION-PRINCIPAL-SPEC.md` revision 5 (landed as
  #680, `9c9db341`). That file is not changed here; where this file refers to
  its sections, revision 5 governs.
- Owner direction: A03 stays fail-closed TEST-only until the session principal
  is implemented and verified (#536 issuecomment-7227628903).

## 1. Scope

The dialog route replaces the kernel-written fixture decision (bootstrap words
read by `apply_fixture`) as the caller of `Broker::trusted_grant`. It adds no
other way to create a grant. Until U's trusted window exists (UI-U #630), the
dialog service is a labelled ring-3 **stub** in the TEST profile.

## 2. Security Floor: dialog grant route (B Q5)

These invariants are binding for every implementation step. B reviews this
section.

1. Grants are issued only through `trusted_grant`, after the subset, duration
   and revision checks of section 5.
2. The dialog-service PID reaches the broker only from kernel bootstrap words,
   never from a ring-3 message. If the dialog service restarts with a new PID,
   the pin is refreshed only from a kernel source (K condition 1). A
   session-service handoff of the PID needs its own ADR and B review.
3. No app ever holds a send capability on `DECISION` or `KEEPALIVE`, and no app
   holds a send capability on `PROMPT`.
4. No `RIGHT_EXPORT` and no administrative right is granted through this route.
   `OP_ASK` requesting export is DENIED, and a `DECISION` whose
   `rights_granted` contains `RIGHT_EXPORT` is refused even though the subset
   check would also catch it (B Q2, defence in depth with its own case).
   Export through a dialog needs an ADR and a per-export design from U first.
5. Every abnormal outcome fails closed: no answer, any verdict other than
   allow (including an explicit user deny and every undefined value), a dialog
   exit, a requester exit, a session change and every parse failure are a
   deny. Section 6 only decides which denies count toward re-prompt limits;
   it never turns a non-allow value into a grant.
6. A grant never outlives its declared duration (session principal
   revision 5, section 5, including lock time).
7. Owner scope (session principal revision 5, section 6) is checked before any
   `PROMPT`; a mismatch is a deny with zero prompts.

## 3. Endpoints and bootstrap (K Q4)

- The kernel task-grant profile creates two endpoints at bootstrap:
  - `PROMPT`: the broker holds the only send capability; the dialog service
    holds the receive end.
  - `DECISION`: the dialog service holds the only send capability; the broker
    holds the receive end. `KEEPALIVE` uses the same endpoint.
- The kernel writes the dialog-service PID into the broker's private bootstrap
  words, next to the existing volume-service pin. The broker copies it once
  into immutable state. Every message on `DECISION` whose kernel-supplied
  sender is not that PID is refused, even when the sender holds a valid send
  capability (K condition 2).
- The bootstrap also hands one `SESSION_OBSERVE` handle each to the broker and
  the dialog service (revision 5, sections 4.2 and 5); #687's
  `MAX_SESSION_OBSERVE_OBJECTS = 2` fits exactly these two.
- Profile: `native-task-grant-volume`, the only profile with the broker volume
  pin (word 408).
- In the TEST profile a dialog-service exit is terminal until reboot: there is
  no respawn path, so the PID pin is never refreshed in TEST.
- No new kernel feature beyond `ipc-wait` is needed for the route itself; the
  session syscalls need the K change named in section 9.

TEST bootstrap and evidence words of slice 1 (byte offsets in each process's
private startup page; the kernel writes the inputs, ring 3 writes the
evidence, and the kernel judges it at exit):

| Process | Word | Written by | Meaning |
|---|---|---|---|
| Broker | 488 | kernel | pinned dialog PID (0: no dialog route) |
| Broker | 496 / 504 | kernel | `PROMPT` send and `DECISION` receive slots |
| Broker | 512 | kernel, only in `test-task-grant-volume-ask-timeout` | TEST deadline in ticks; 0 keeps the product value, any other value can only shorten it (`min` with 12 000) |
| Broker | 624 | broker | refused `DECISION` messages |
| Broker | 640, 648.. | broker | ask count, then up to 8 entries `(sender << 32) \| (OP_ASK << 24) \| (object << 16) \| (prompted << 8) \| status` |
| Owner | 80 | kernel, all ask profiles | `ASK_FLAG`: the owner script sends `OP_ASK` before its first READ and again after CLOSE |
| Owner | 344, 352 | owner | status of the first and second `OP_ASK` |
| Dialog stub | 192, 200.. | stub | prompt count, then `(requester << 32) \| (object << 16) \| (rights << 8) \| verdict` per prompt (verdict 0: silent) |

## 4. Wire format (frozen)

All messages are fixed-size little-endian `u64` words. Each message is checked
for exact length, `TAG` and `kind`; any mismatch is refused and counted.
Display strings are never part of the protocol.

Every message carries `TAG` in the envelope tag field. `PROMPT`, `DECISION`
and `KEEPALIVE` also repeat it as payload word 0, and both copies must match;
`OP_ASK` carries it only in the envelope, like the other request operations.
`Bytes` is the payload length, within `MAX_PAYLOAD` (256) and the 320-byte
envelope.

"Frozen" means that existing fields, sizes and values do not change. A later
revision may only add a new `kind` or a new defined value, under the same U, B
and K review; an undefined value stays a deny until then.

| Message | Direction | Words | Bytes | Fields in order |
|---|---|---|---|---|
| `OP_ASK` | app → broker, existing request endpoint | 3 | 24 | `op = 5`, `object`, `ask` |
| `PROMPT` | broker → dialog | 10 | 80 | `TAG`, `kind = 1`, `nonce`, `requester_pid`, `session_key`, `user_id`, `object`, `revision`, `rights_requested`, `duration_requested` |
| `DECISION` | dialog → broker | 6 | 48 | `TAG`, `kind = 2`, `nonce`, `verdict`, `rights_granted`, `duration_granted` |
| `KEEPALIVE` | dialog → broker | 3 | 24 | `TAG`, `kind = 3`, `nonce` |

- `OP_ASK` reuses the existing 24-byte request layout. Its third word, which is
  the ignored "claimed actor" in the other operations, carries
  `ask = rights | (duration_code << 8)`. Any other set bit is
  `STATUS_BAD_REQUEST`. The requester is identified only by the
  kernel-supplied sender PID and its kernel session record.
- `PROMPT` carries the session key and user, as revision 5 section 5 requires
  (the 64-byte layout of the 27 Nov draft is superseded).
- `DECISION` is 48 bytes, not the 40 bytes of the draft label (K codec
  correction).
- `verdict` values: 1 is allow; 2 is an **explicit user deny** ("Don't allow"
  or Esc); every other value is a deny that is **not** counted as an explicit
  deny. The dialog service sends `verdict` 0 for every automatic deny
  (unresolved name, session event, its own failure paths).

## 5. Broker algorithm

**On `OP_ASK`, in this order (no prompt until every step passes):**
1. Session checks of revision 5 section 5, steps 1–2 (unbound, not `Active`).
2. Owner scope (section 2, item 7).
3. `RIGHT_EXPORT` requested, a zero rights value or an unknown duration code
   → DENIED.
4. A valid covering grant for the same principal, object and rights exists →
   `STATUS_OK` with zero prompts.
5. Cool-down or session-wide refusal for this (requester, object) pair
   (section 6) → DENIED with zero prompts.
6. The requester already has a pending entry, or the pending table (4 entries)
   is full → DENIED.
7. Otherwise allocate a pending entry and defer the app's reply. The entry is
   **queued**, not prompted.

**One prompt in flight (U-R2):** at most one `PROMPT` is outstanding
system-wide. When none is outstanding, the oldest queued entry is prompted. Its
deadline starts when the `PROMPT` send succeeds. A queued entry can receive no
`DECISION` and no `KEEPALIVE`; one addressed to its nonce is refused.

**On `DECISION`:** check the sender pin, exact length, tag, kind, and that the
nonce belongs to the in-flight entry and is unused. Consume the nonce on first
use. A `DECISION` refused by any of these checks (sender pin, length, tag,
kind, stale, duplicate or queued nonce) is never counted as an explicit deny,
whatever its `verdict`. For a non-allow `verdict` the rights and duration
fields are ignored and never used; the entry is answered DENIED. For
`verdict` 1 only: refuse when `rights_granted` is empty, is not a subset of
`rights_requested`, or contains `RIGHT_EXPORT`, or when `duration_granted` is
longer than `duration_requested` (`UntilClose` < `Session`). On allow, re-check
the session, owner scope and object revision immediately before the commit
(revision 5 section 5 step 5; K). Only then call `trusted_grant` with the
decided subset and reply `STATUS_OK`. Every other outcome replies DENIED.

**On `KEEPALIVE` (U-R1, K GO):** accept only from the pinned sender, only for
the in-flight entry's live and unexpired nonce in a session that is still
`Active`, and at most 10 times per entry. Each accepted keepalive resets the
deadline to a full period from monotonic ticks. It never changes rights,
duration or verdict. A refused keepalive leaves the deadline unchanged.

**Session check per round:** "still `Active`" means that `session_query`
returns `Active` with the key, user, `switch_epoch` **and
`unlock_epoch`** recorded for the entry at `OP_ASK`; any other result counts
as a session change. `unlock_epoch` is compared because a same-user lock and
unlock between two rounds leaves the key, user and `switch_epoch` unchanged
and the state `Active` again; only `unlock_epoch` advances (revision 5
sections 4.1 and 4.6), and revision 5 U1 requires that a prompt pending
across a lock is answered DENY. The broker never observes `Retiring` directly
(`session_index` reports `Revoked`, and `session_of` on a dead PID reports
`Closed`). The check runs every round for the in-flight, pending and queued
entries alike (D19), and again, with the same fields, immediately before a
commit from a dialog decision. The `unlock_epoch` comparison applies to
uncommitted (in-flight, pending and queued) entries only: for existing grants
`unlock_epoch` stays diagnostic and the revision 5 U1 resume rule is unchanged.

**Cancellation (every case answers the app DENIED and starts the cool-down):**
- deadline reached;
- the dialog endpoint reports `Revoked` or `Closed`: **every** pending entry is
  denied;
- the requester's reply endpoint reports `Revoked` or `Closed` (T2c-3 probe):
  the entry is dropped and a late decision is refused as stale;
- the session check above fails for a pending or queued entry: the entry is
  denied (U session events; revision 5 U1 lock rule: pending prompts are
  answered DENY, existing grants are suspended and resume only under revision 5
  section 5).

None of these cancellations counts as an explicit user deny; only `verdict` 2
does (section 6).

**Nonce:** a strictly increasing 64-bit counter per broker incarnation,
combined with the boot epoch. It guarantees uniqueness and single use together
with the pinned sender; unpredictability is not claimed (B accepted this). A
broker restart closes its endpoints, so the dialog service drops every pending
prompt.

**Reply code (U-R3):** the app sees the single `STATUS_DENIED` for deny,
timeout, cool-down, session-wide refusal, unresolved name and full table, so
that it cannot probe whether the user is present.
`DENIED_NO_SESSION` from revision 5 is unchanged: it is decided before any
prompt and reveals nothing about the user.

## 6. Timing values (U Q3)

The M3 monotonic clock is the PIT IRQ count: divisor 11932, about 99.998 Hz
(`kernel/src/m2/m3.rs`, monotonic-ticks syscall). Ticks count delivered IRQ0
interrupts only, so under TCG a deadline lasts at least its wall time, which
errs toward deny.

| Rule | Value | Ticks |
|---|---|---|
| Deadline from successful `PROMPT` send | 120 s | 12 000 |
| "More time" announcement by the dialog (U-owned UI) | 20 s before the deadline | 2 000 |
| Keepalives per entry | at most 10 | – |
| Cool-down after any non-allow outcome, per (requester, object); **TEST-slice value**, see below | 60 s | 6 000 |
| Explicit user denies (`verdict` 2 only) of one pair before it is not prompted again for the rest of the session | 3 | – |

- The broker deadline is independent of individual `ipc_wait` calls, which
  stay within the existing 1 000-tick horizon (K).
- "Session" means the session principal `(session_id, user_id, generation)` of
  revision 5. The session-wide refusal ends with that principal.
- **Cool-down key:** the requester PID, until a trusted PID → package-identity
  source exists (Q1). Evidence limit: an app restart escapes the cool-down.
- **Explicit-deny count:** only `verdict` 2 counts toward the three-deny rule.
  A timeout, any other non-allow `verdict`, a cancellation or an unresolved
  name starts the cool-down but is not counted, so a pair is never blocked for
  the session without the user refusing it.
- **Re-prompt after a deny is a TEST-slice rule.** Owner decision D2 with
  readings R2–R5 (`docs/DECISIONS.md`, "D2 — Simplified permission prompts")
  holds a temporary denial for the identical request until the app closes and
  allows a new prompt only after a new deliberate user gesture. The 60 s
  re-prompt is not that product behaviour; the product rule is reconciled with
  U on #630 (section 10).
- **TEST timing:** the native timeout and cool-down cases must use shortened
  TEST-profile constants, because the fixture bound is `TIMEOUT_TICKS =
  20_000`, so that the hosted TCG run stays bounded. The default
  values above are fixed in code and checked by a host test. A shortened value
  is labelled in the evidence and is never the product value.

## 7. Names shown by the dialog (U Q1, B2)

Not part of the broker protocol. The dialog service resolves `requester_pid`
to the display name bound to the signature identity of the verified install
record in app management, with its verified source line, and resolves
`object` through the Materiaal catalogue. Requester text is never shown. If
either name cannot be resolved, the dialog service sends deny with `verdict` 0
(not counted as an explicit deny) and shows nothing. The TEST stub shows nothing and answers from its scripted case.

## 8. Native cases (TEST profile, raw QEMU exit 33 each; none run yet)

| ID | Case | Expected |
|---|---|---|
| D1 | Allow | grant committed with the decided subset; app `STATUS_OK` |
| D2 | Explicit user deny (`verdict` 2) | app DENIED; no grant; counted once |
| D3 | Timeout | DENIED at the deadline; no grant; cool-down starts |
| D4 | Forged sender: a process with a valid `DECISION` send capability that is not the pinned dialog PID | refused, counted, no grant |
| D5 | Duplicate nonce | second `DECISION` refused |
| D6 | Stale nonce from a completed request | refused |
| D7 | Dialog stub exits while an entry is pending; then a later `OP_ASK` | every pending entry DENIED; the later `OP_ASK` DENIED with zero prompts (no re-pin from ring 3) |
| D8 | Requester faults while its prompt is pending; decision arrives later | refused as stale; no grant |
| D9 | Widened decision (adds `RIGHT_WRITE` to a read-only request) | refused; DENIED |
| D10 | `DECISION` containing `RIGHT_EXPORT` | refused |
| D11 | `OP_ASK` requesting `RIGHT_EXPORT` | DENIED, zero prompts |
| D12 | Revision changed between prompt and decision | DENIED |
| D13 | Covering grant exists | `STATUS_OK`, zero prompts |
| D14 | Pending table full | DENIED, zero prompts |
| D15 | Second `OP_ASK` from a requester with a pending entry | DENIED, no second prompt |
| D16 | Two requesters: second is queued, unprompted; a `DECISION` for its nonce before its prompt | refused; second prompt sent only after the first completes |
| D17 | Keepalive accepted, then from a wrong sender, for a stale nonce and an 11th time | first extends; the other three are refused and leave the deadline unchanged |
| D18 | Cool-down: repeated `OP_ASK` after a deny within the cool-down, and after 3 explicit denies (`verdict` 2); separately, 3 automatic denies (`verdict` 0, an undefined value, timeout) | first two: DENIED, zero prompts; after 2 counted denies the pair is still prompted again after the cool-down; automatic denies: no session-wide refusal, the pair is prompted again after the cool-down |
| D19 | Session locked with a prompt pending; separately, a same-user lock **and** unlock both between two broker rounds, with one entry in flight and one queued, then an allow `DECISION` for the in-flight nonce | DENIED; no grant for either entry (the changed `unlock_epoch` cancels both; revision 5 N14 covers the race with the commit); an existing grant of the same pair still resumes under revision 5 U1 |
| D20 | Duration widening: `DECISION` with `verdict` 1, a valid rights subset and `duration_granted` = `Session` for an `UntilClose` request | refused; DENIED; no grant |
| D21 | Automatic denies (`verdict` 0 and an undefined value) with a non-empty `rights_granted` that would pass the subset check | DENIED; **no grant**; cool-down only, not counted |

**Owner scope on this route:** revision 5's N7, N7a and M2 are executed
through `OP_ASK` on the dialog route (zero prompts on a mismatch), not only
through the fixture route this file replaces.

**Mutation controls (each must turn the gate red):** remove the sender pin
(D4), nonce consumption (D5), the subset check (D9), the export refusal in
`DECISION` (D10), the deadline (D3), the dialog-exit deny (D7), the
one-in-flight rule (D16), the keepalive limit (D17), the explicit-deny filter
so that every non-allow value counts (D18), a three-deny threshold lowered to 2
(D18), the duration check (D20), the verdict classification so that every
value other than 2 is treated as allow (D21), or the `unlock_epoch` comparison
for uncommitted entries (D19, lock and unlock between rounds). Revision 5 M2 (owner
check after `PROMPT`) and M5 (commit re-check removed) also apply to this route.

**Host tests** in `sdk/examples/task-grant-broker`: codec round trip and every
refusal path, the verdict classification (1 allow, 2 counted deny, every other
value an uncounted deny), the pending-table state machine, and the default
timing constants.

## 9. Order of work and write set

1. **Host step (may precede #687):** codec, pending table, keepalive and
   cool-down state machine with host tests in
   `sdk/examples/task-grant-broker/**`. No kernel change.
2. **Native step (after K1c #687 lands, and after owner scope, box 5):** the
   endpoint pair and dialog-PID bootstrap words in
   `kernel/src/m2/m3/task_grant*.rs`, the ring-3 dialog stub, the cases of
   section 8 in `tools/run_task_grant.py`, and the task-grant feature lines in
   `kernel/Cargo.toml` and `kernel/src/m2/m3.rs`. The exact kernel write set is
   posted on #536 before the first kernel commit; K reviews it.
   **K dependency (K condition, #717 issuecomment-7346216568):** after #687,
   K's session syscalls exist only under `test-session-principal`, which is
   a `compile_error!` together with `native-task-grant` and `native-system`;
   `native-task-grant-volume` includes `native-system`. Without a change,
   `session_of` returns ENOSYS there and every request is denied
   (fail-closed, D1 red). The native step therefore needs a K-owned kernel
   change that enables `session_of`, `session_query` and the
   `SESSION_OBSERVE` bootstrap in `native-task-grant-volume`, together with
   box 7 and a lock driver for D19.
   K takes it after #687 lands; A does not edit that dispatch. This file
   names the session calls only; their syscall numbers are K's to assign
   (`KERNEL-AND-SECURITY-CONTRACT.md` already gives `0xB0`/`0xB1` to
   `anchor_read`/`anchor_extend`).
   **B conditions (#723 issuecomment-7346503887):** the broker's `handle` entry
   point must not remain a public bypass of this route, and `trusted_grant`
   gets the owner-scope re-check immediately before the commit.
3. Hosted CI for the new cases is requested from CI (box 8).

The existing cases (`volume`, `volume-denied`, `normal`, `denied`, `fault`),
`native-sdk-app` and the six-stage NAS gate stay green throughout.

## 10. Open questions

- **Answered (U, issuecomment-7346137519):** box 6 may close on the labelled
  ring-3 stub as the broker route replacing the kernel fixture. Because A03
  requires *visible* task permissions and the stub shows nothing, #630's
  trusted window driving this route, with its UI tests, is a **named
  precondition for A03 acceptance** (boxes 9–10), not only an evidence limit.
- **U, open (non-blocking for the freeze; values not yet agreed):**
  1. Cool-down scope: whether session-event cancellations and queued entries
     the user never saw start the cool-down (U suggests excluding them).
  2. D2/R2 reconciliation: hold an explicit deny until requester exit (the PID
     key allows this) and re-prompt only after a deliberate gesture, and
     reconcile the "Session" duration with D2's two-choice model, on #630.
  3. Dialog side (U-owned, #630): a conservative local deadline, "More time"
     hidden after the 10th extension, and a "submitted" state that does not
     claim access was granted.
  4. A wait bound for queued requests (one prompt can last about 22 minutes
     with keepalives), and a non-blocking `OP_ASK` in the SDK.
  5. Names: U's Q1 system-catalogue name for system components and the
     object's collection context are not yet in section 7.
- **U, A (app management):** the Q1 name source depends on a trusted PID →
  verified install record lookup that does not exist natively yet. Until it
  exists, the real dialog must deny (U's fail-closed rule), so a usable product
  dialog depends on it.

## 11. Evidence limits

QEMU x86_64 only. The dialog service is a TEST stub, not U's window; #630's
trusted window is a precondition for A03 acceptance (section 10). The
`verdict` 0/2 distinction comes from the scripted TEST stub: it demonstrates
the broker's classification, not the dialog's behaviour. The 60 s re-prompt
is a TEST-slice value (section 6), not D2 product behaviour. There is
no human usability test and no screen-reader trial. Authentication is the TEST
session fixture. The cool-down key is the PID. Timing in TCG is not
representative of real hardware.
