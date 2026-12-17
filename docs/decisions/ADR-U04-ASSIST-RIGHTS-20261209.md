# ADR-U04-ASSIST-RIGHTS-20261209 — `ASSIST_READ` and `ASSIST_ACT` rights for the U04 accessibility broker

**Status:** accepted. Drafted by Specialist U on 9 December 2026 under
ADR-U-OWNER-20261127 (the owner's authorisation of the first-party broker under
the Security Floor) and the U04 design
[`U04-ACCESSIBILITY-BROKER.md`](../implementation/U04-ACCESSIBILITY-BROKER.md),
sections 3, 8 and 9 (#812). It carries K's answer to Q1 (#812,
issuecomment-7384423311) and B's binding terms C1–C5 (#812,
issuecomment-7385509067) into one record. K's decisions on the right bits, the query and
the pre-login grant (#928, issuecomment-7547843954) are written into items 2, 5
and 6. B gave the Security Floor and protected-file GO on `1e87e4db` (#928,
issuecomment-7547900434), and B's decisions on items 5 and 6 and note n1 are
written into items 5, 6 and 10. K and B co-signed the exact head `e57158b2`
(C1 d): K in #928 issuecomment-7548074715, and B in issuecomment-7547900434 with
the delta confirmation issuecomment-7548097804. The later edit only changes this
status and item 6's wording (B, n3). The right bits and `0xD5` exist only once the
S3 kernel change that implements this ADR lands.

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
2. **Right bits (K allocated, #928 issuecomment-7547843954).**
   `ASSIST_READ = 1 << 22` and `ASSIST_ACT = 1 << 23`. `1 << 20` is
   `ARTIFACT_FILL`, and `1 << 21` is `AUDIO` (K allocation for H03 row 5, #921).
   Allocation is append-only, so bit 21 is never reused, even if #921 lands later.
   The bits are reserved only once this ADR is accepted. The same kernel change then
   adds both bits to `KNOWN_RIGHTS`, moves the rights-space guard to
   `(1 << 24) - 1`, and appends the object ranges after `AUDIO_BASE` without moving
   any earlier base.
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
5. **Query `0xD5 assist_of` (K, #928 issuecomment-7547843954).** It is a
   sibling of `0xD0 session_of` in the A03 session-principal block.
   - Arguments: handle, PID, output pointer, and three zeros. It requires the
     right `SESSION_OBSERVE`.
   - It writes a fixed record: the ASSIST mask, the bound session key, the session
     state, `unlock_epoch` and `switch_epoch`.
   - The mask is `rights & (ASSIST_READ | ASSIST_ACT)` and nothing more. It never
     discloses any other right of that PID. The kernel computes it from the fixed
     binding of item 3, never from a payload.
   - Refusals follow `0xD0` exactly: the same codes for an unknown or ended PID,
     every unused argument must be 0, and nothing is written on refusal. The
     40-byte ABI of `0xD0` is unchanged.
   - A separate observer object is not added: as long as the window session is the
     only `SESSION_OBSERVE` holder in the U04 product profile, it would add an
     object range and a bootstrap rule without more isolation.
   - **No other holder learns it (B).** No other `SESSION_OBSERVE` holder may
     learn the broker's PID or ASSIST mask: that a session runs assistive
     technology is health-related personal data. While the window session is the
     only `SESSION_OBSERVE` holder in the U04 product profile, `0xD5` stays under
     that right. When the profile gains a second holder, `0xD5` moves to a
     separate observer object held only by the window session, before that
     profile ships. A native census asserts exactly one `SESSION_OBSERVE` holder
     while `0xD5` stays on that right. The window session never logs or forwards
     the ASSIST mask or the broker's PID (C5).
6. **Pre-login grant: Option A (C1 c; decided by K and B).** The grant before
   sign-in and on the lock screen is explicit. Its view holds only the trusted
   pre-login surfaces (sign-in, lock, Ctrl+Alt+Delete).
   - **Option A, chosen:** a pre-login session record with a second
     broker instance bound to it under items 3 and 4. It adds no right bit and
     reuses the fixed binding and the per-use epoch query. K's conditions:
     - The pre-login record is a separate kind. It has no user ID, can never become
       `Active` for a user, and cannot be unlocked into a user session.
     - Only the `SESSION_ISSUE` holder opens it, and it is retired at UNLOCK. On
       retirement its bound pre-login broker ends, like the processes bound by
       `0xD4`.
     - `MAX_SESSION_OBJECTS` (now 2: one `Active`, one `Locked`) rises by exactly
       one, for this kind only. The ASSIST object maximum is then one of each kind
       per session record.
     - A owns the contract meaning of the new session kind. K writes the kernel
       lines in `session.rs`.

     B's conditions (#928, issuecomment-7547900434):
     - **A-1, invisible to every grant path.** Every A03 task-grant, volume,
       document and network decision treats a process bound to a pre-login record
       exactly like an unbound process (`DENIED_NO_SESSION` or the equivalent
       refusal). Only `0xD5` and the window session's trusted-surface view
       recognise the kind. Host and native negatives show this.
     - **A-2, fresh at every LOCK.** Re-entering the lock screen opens a new
       pre-login record (new generation) and a new broker instance. It never
       re-binds or revives an earlier pre-login broker, and it cannot read the
       locked user session behind it: N-A11 holds by binding, not only by
       filtering.
     - **A-3, no state carry-over.** At UNLOCK the pre-login broker ends. Nothing
       it held (speech queue, review cursor, braille line, view) passes to the
       user-session broker. The only exception is the opt-in AT preferences of
       item 10, which the session service reads again.
     - **A-4, A03 invariants unchanged.** The extra session object leaves "at
       most one `Active` and one `Locked` user session" exactly as it is. Host
       tests show that no transition takes a pre-login record to `Active`,
       `Locked` or a user ID.
   - **Option B, rejected:** a third object, `ASSIST_PRELOGIN`, valid only while no
     session on the seat is `Active`. It would depend on a global "no session is
     `Active`" predicate that the kernel lacks and that would be racy around
     UNLOCK.

   The window session filters the view to trusted surfaces using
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
    the broker. They are never synced, exported or journaled. Because they are
    readable before sign-in, they are not under the user's content keys. They stay
    limited to what is needed to start AT (voice, rate, braille table), live in the
    session service's own storage, and are never per document or per app (B, n1).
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

**Amendment, 16 December 2026 (project owner, recorded in ADR-OWNER-BUILDER-20261216):**
- **Co-signers.** Specialists K and B no longer exist. Their co-signing role for S3 passes to the current functional owners of kernel/capabilities and of security/authorisation: the Builder specialist, under the three-specialist structure (Builder, CI, J).
- **Independent review.** Because one specialist now holds both roles, the S3 kernel change also needs an independent technical review under current governance before it is enqueued. An AI reviewer is not a human audit, and the PR records which kind of review it received.
- **Free bits.** The S3 change reserves bits that are demonstrably free. On `main` at da217b14d, `KNOWN_RIGHTS` is `(1 << 22) - 1`, ending at `AUDIO = 1 << 21`, so `1 << 22` and `1 << 23` are unallocated. A host test pins that no existing right changes value.
- **Rights chain.** Testing covers the full rights chain from grant to use to revocation.
- Item 2's bit values are unchanged.

**Rollback:** revert the commit that adds this file. No code, ABI or persisted
state depends on a proposed ADR. After acceptance, rolling back means removing the
two objects and their bits in one kernel change, while no product profile
contains them.
