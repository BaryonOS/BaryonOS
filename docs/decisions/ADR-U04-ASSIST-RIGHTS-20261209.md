# ADR-U04-ASSIST-RIGHTS-20261209 — `ASSIST_READ` and `ASSIST_ACT` rights for the U04 accessibility broker

**Status:** proposed. Drafted by Specialist U on 9 December 2026 under
ADR-U-OWNER-20261127 (the owner's authorisation of the first-party broker under
the Security Floor) and the U04 design
[`U04-ACCESSIBILITY-BROKER.md`](../implementation/U04-ACCESSIBILITY-BROKER.md),
sections 3, 8 and 9 (#812). It carries K's answer to Q1 (#812,
issuecomment-7384423311) and B's binding terms C1–C5 (#812,
issuecomment-7385509067) into one record. This record becomes accepted only when
K and B co-sign it on an exact head (C1 d). Until then nothing here is binding,
and no S3 kernel code, right bit or syscall number exists.

**Context:** U04 slices S1 (SEM1 codec, #824) and S2 (SEM1 producers, #829) are
authority-free and on main. Slice S3 adds the native SEM1 channel, the broker
service and its action path. The broker would read the on-screen text of every
window in a session (INV-1) and act as synthetic user input (INV-2). The Security
Floor therefore requires its authority to be a kernel-enforced capability and not
a convention. Section 12 of the design makes this ADR the gate for any S3 kernel
code.

**Decision:**

1. **Two capability objects.** `ASSIST_READ` and `ASSIST_ACT` are separate
   capability objects. Each has its own right bit and its own object ID range.
   They follow the console-source pattern of `SESSION_OBSERVE`
   (ADR-K-SESSION-PRINCIPAL-20261202): only kernel bootstrap creates them, for the
   broker image that the root manifest names. They are never `DERIVE`, `TRANSFER`
   or `REVOKE` targets (INV-3, N-A6). They are not rights on the session object, so
   no existing holder of `SESSION_OBSERVE` gains disclosure power. Holding
   `ASSIST_READ` never implies `ASSIST_ACT` (INV-2).
2. **Right bits (K allocates).** `1 << 20` is taken by `ARTIFACT_FILL`. This ADR
   proposes `ASSIST_READ = 1 << 21` and `ASSIST_ACT = 1 << 22`. K confirms or
   replaces both values in the co-sign. They are reserved only once this ADR is
   accepted, and `KNOWN_RIGHTS` changes in the same kernel change that adds them.
3. **Fixed session binding (C1 a).** At creation the kernel binds the broker
   process to one session, taken from the manifest. One broker instance holds both
   objects for that session only. The binding is written once and can never be
   re-pointed at another session.
4. **Every use is checked (C1 b, INV-4).** The window session serves the session
   view, event subscriptions and `ACT` forwarding only after a read-only kernel
   query about the requesting process shows three things: the needed right, the
   session state `Active`, and the `unlock_epoch` and `switch_epoch` that the
   subscription began with. The window session repeats the query on every request
   and drops a subscription on any epoch change (N-A5, N-A15). A claim inside a
   payload never counts.
5. **Query shape (K decides in the co-sign).** U proposes one query under the
   window session's existing `SESSION_OBSERVE` handle. Given a PID, it returns the
   `ASSIST_*` rights mask, the bound session key, `unlock_epoch` and
   `switch_epoch`, or refuses. This needs no new observer object, and it discloses
   only which process is the broker. The alternative is a separate observer object
   held by the window session alone. K picks one of the two, assigns the syscall
   number within K's numbering rules, and records both here before acceptance.
6. **Pre-login grant (C1 c, B and K decide in the co-sign).** The grant before
   sign-in and on the lock screen is explicit, and its view holds only the trusted
   pre-login surfaces (sign-in, lock, Ctrl+Alt+Delete).
   - **Option A, U's preference:** the session service issues a pre-login session
     record, and a second broker instance is bound to it under items 3 and 4. This
     adds no right bit and reuses the fixed-binding rule. It depends on the A03
     session principal being able to issue such a record (A and K).
   - **Option B:** a third object, `ASSIST_PRELOGIN`, valid only while no session
     on the seat is `Active`.

   Either way, the window session filters the view to trusted surfaces using
   surface ownership, not the tree. The grant ends at UNLOCK, and it never reads
   the user session behind a lock screen (N-A11).
7. **Trusted surfaces and provenance (C2).** `ASSIST_ACT` alone cannot approve an
   A03 permission prompt or an S09 consent dialog. The window session forwards a
   non-navigation action to a trusted surface only with a provenance token.
   - The window session issues the token itself, for a physical input event that
     it routed to the screen-reader layer.
   - The token is single-use and short-lived. It is bound to the target surface,
     the node and the dialog's generation or nonce.
   - Navigation needs no token.
   - Braille routing keys reach the broker only through the same trusted input
     path (N-A12).
   - The "trusted" cue comes from surface ownership. No SEM1 content can produce
     it (N-A13).

   Until the provenance rules are implemented, `set-value` on a `sensitive` node
   fails closed (INV-7, enforced by the SEM1 validator since #824).
8. **Screen-reader key layer (C3).** Only keys pressed with the screen-reader
   modifier, and the explicit pass-through command, reach the broker. Every other
   key goes to the focused surface. While a `secure-text-field` has focus, no
   character key reaches the broker (N-A14).
9. **Lock and erasure (C4).** At LOCK the epoch change revokes the grant. Before
   the lock surface is shown, the broker discards its speech queue, review cursor,
   braille line and session view (N-A8a). Before a product S3, the broker zeroises
   the memory that held session plaintext and reports clean. Otherwise S3 refuses
   with a visible reason (N-A8b). The deadline for reporting clean follows the open
   OQ1 split under ADR-KEYRING-LOCK-20261126; this ADR sets no deadline of its own.
10. **No network, persistence or content logs (INV-8, C5).** The broker image and
    its TTS and braille components receive no network or storage capability
    (N-A10). Audio leaves only through the audio broker IPC. Pre-login AT
    preferences are opt-in per user and readable only by the session service and
    the broker. They are never synced, exported or journaled.
11. **Third-party AT is out of scope.** Version 1 grants `ASSIST_*` only to the
    first-party broker named in the root manifest. Third-party assistive
    technology needs its own owner decision (design section 8.4).

**Verification required before any native S3 claim:** the negative tests N-A1,
N-A5, N-A6, N-A8a, N-A8b and N-A10 to N-A15 of design section 11.1, each as
engine host tests where the kernel is involved and as a native fixture. The
evidence classes stay separate: host tests, TEST-profile native runs, and the
human evidence that U06 requires (ADR-USER-RESEARCH-END-20261203).

**Not decided here:** the broker's service protocol, event coalescing (N-A9),
speech (S4, with H) and braille presentation (S5, with H).

**Rollback:** revert the commit that adds this file. No code, ABI or persisted
state depends on a proposed ADR. After acceptance, rolling back means removing the
two objects and their bits in one kernel change, while no product profile
contains them.
