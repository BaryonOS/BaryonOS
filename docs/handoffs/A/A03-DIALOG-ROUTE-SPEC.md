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
   allow, a dialog exit, a requester exit, a session change and every parse
   failure are a deny.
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
- No new kernel feature beyond `ipc-wait` is needed.

## 4. Wire format (frozen)

All messages are fixed-size little-endian `u64` words. Each message is checked
for exact length, `TAG` and `kind`; any mismatch is refused and counted.
Display strings are never part of the protocol.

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
  correction). `verdict` 1 is allow; every other value is deny.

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
use. Refuse when `rights_granted` is empty, is not a subset of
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

**Cancellation (every case answers the app DENIED and starts the cool-down):**
- deadline reached;
- the dialog endpoint reports `Revoked` or `Closed`: **every** pending entry is
  denied;
- the requester's reply endpoint reports `Revoked` or `Closed` (T2c-3 probe):
  the entry is dropped and a late decision is refused as stale;
- the session of a pending entry becomes `Locked`, `Retiring` or `Revoked`, or
  its `switch_epoch` changes: the entry is denied (U session events; revision 5
  U1 lock rule: pending prompts are answered DENY, existing grants are
  suspended and resume only under revision 5 section 5).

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

The M3 monotonic clock is the PIT IRQ count, nominally 100 Hz
(`kernel/src/m2/m3.rs`, monotonic-ticks syscall).

| Rule | Value | Ticks |
|---|---|---|
| Deadline from successful `PROMPT` send | 120 s | 12 000 |
| "More time" announcement by the dialog (U-owned UI) | 20 s before the deadline | 2 000 |
| Keepalives per entry | at most 10 | – |
| Cool-down after any non-allow outcome, per (requester, object) | 60 s | 6 000 |
| Explicit denies of one pair before it is not prompted again for the rest of the session | 3 | – |

- The broker deadline is independent of individual `ipc_wait` calls, which
  stay within the existing 1 000-tick horizon (K).
- "Session" means the session principal `(session_id, user_id, generation)` of
  revision 5. The session-wide refusal ends with that principal.
- **Cool-down key:** the requester PID, until a trusted PID → package-identity
  source exists (Q1). Evidence limit: an app restart escapes the cool-down.
- **TEST timing:** the native timeout and cool-down cases may use shortened
  TEST-profile constants so that the hosted TCG run stays bounded. The default
  values above are fixed in code and checked by a host test. A shortened value
  is labelled in the evidence and is never the product value.

## 7. Names shown by the dialog (U Q1, B2)

Not part of the broker protocol. The dialog service resolves `requester_pid`
to the display name bound to the signature identity of the verified install
record in app management, with its verified source line, and resolves
`object` through the Materiaal catalogue. Requester text is never shown. If
either name cannot be resolved, the dialog service sends deny and shows
nothing. The TEST stub shows nothing and answers from its scripted case.

## 8. Native cases (TEST profile, raw QEMU exit 33 each; none run yet)

| ID | Case | Expected |
|---|---|---|
| D1 | Allow | grant committed with the decided subset; app `STATUS_OK` |
| D2 | Deny | app DENIED; no grant |
| D3 | Timeout | DENIED at the deadline; no grant; cool-down starts |
| D4 | Forged sender: a process with a valid `DECISION` send capability that is not the pinned dialog PID | refused, counted, no grant |
| D5 | Duplicate nonce | second `DECISION` refused |
| D6 | Stale nonce from a completed request | refused |
| D7 | Dialog stub exits while an entry is pending | every pending entry DENIED |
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
| D18 | Cool-down: repeated `OP_ASK` after a deny within 60 s, and after 3 explicit denies | DENIED, zero prompts |
| D19 | Session locked with a prompt pending | DENIED; no grant (revision 5 N14 covers the race with the commit) |

**Mutation controls (each must turn the gate red):** remove the sender pin
(D4), nonce consumption (D5), the subset check (D9), the export refusal in
`DECISION` (D10), the deadline (D3), the dialog-exit deny (D7), the
one-in-flight rule (D16) or the keepalive limit (D17). Revision 5 M2 (owner
check after `PROMPT`) and M5 (commit re-check removed) also apply to this route.

**Host tests** in `sdk/examples/task-grant-broker`: codec round trip and every
refusal path, the pending-table state machine, and the default timing
constants.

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
3. Hosted CI for the new cases is requested from CI (box 8).

The existing cases (`volume`, `volume-denied`, `normal`, `denied`, `fault`),
`native-sdk-app` and the six-stage NAS gate stay green throughout.

## 10. Open questions

- **U:** does box 6 close on the labelled ring-3 stub with these native cases,
  or only once U's trusted window (#630) drives the route? A's proposal: the
  broker side closes on the stub; the UI tests stay a U item on #630 and are
  named as a limit.
- **U, A (app management):** the Q1 name source depends on a trusted PID →
  verified install record lookup that does not exist natively yet. Until it
  exists, the real dialog must deny (U's fail-closed rule), so a usable product
  dialog depends on it.

## 11. Evidence limits

QEMU x86_64 only. The dialog service is a TEST stub, not U's window. There is
no human usability test and no screen-reader trial. Authentication is the TEST
session fixture. The cool-down key is the PID. Timing in TCG is not
representative of real hardware.
