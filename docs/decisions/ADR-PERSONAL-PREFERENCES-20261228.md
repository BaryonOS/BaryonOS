# ADR-PERSONAL-PREFERENCES-20261228 — Active-principal personal preferences

**Status:** Proposed. Service and SDK components have host checks and a native-target build. The kernel implementation has an ordinary product build, actual-module/real-Engine host checks and a bounded second-AI source review. Native lifecycle and product acceptance remain pending.

**Decision:** Personal preferences use a private connection between the current compositor and the existing trusted Settings service. The kernel selects the authenticated principal; the UI supplies an opaque value, never a user identifier or system-volume authority. System-wide SET1 settings retain their existing scope.

## Authority and lifetime

The kernel captures the session issuer handle and obtains the selected user's record through issuer-authorized lookup. No session observer grant is added. A connection binds the compositor and Settings PIDs, generation-bearing session key, user, unlock and switch epochs, and AUTH epoch. Initial unlock and switch epochs may be zero. User, session generation and AUTH epoch must be valid.

Each direction has one receiver with exactly RECV and one sender with exactly SEND. Construction roots are closed; neither published handle carries DERIVE or TRANSFER. Closing both sole receive handles discards unread requests and replies. The kernel also closes the send handles and invalidates publication on lock, including an incomplete key lock, session retirement or switch, loss of a participating principal, replacement, or failed construction. Resource exhaustion leaves preferences unavailable and grants no fallback authority.

Both private PPR directions use the existing immutable capless endpoint property. A capability-bearing message is refused with `Access` before attachment resolution, transfer reservation or queue mutation, including when the receiver or queue is full. This PPR application is bound to the authenticated principal and connection lifetime above. It is separate from the H03 TEST bootstrap permission: the exact H03 feature closure remains isolated, ordinary IPC is unchanged, and the kernel constructor caller guard permits only `h03_audio.rs` and `window_preferences.rs`. No userspace constructor or additional application right is introduced.

A complete valid COMMIT received before revocation may finish once. Queued or partial requests are not admitted. A reply remains addressed to the captured old endpoint; a late completion must never be redirected to a later user's connection. The UI clears its already received value on lock or principal change. Revocation cannot retract bytes already copied into an authorized process.

## Publication and protocol

The fixed startup page carries eight aligned words at compositor offsets 560–616 and Settings offsets 320–376: sequence, peer PID, SEND, RECV, user, session key, packed unlock/switch epochs, and AUTH epoch. The kernel owns an even, nonzero, monotonic sequence, publishes through an odd sequence, and refuses exhaustion rather than reusing it. It never trusts a process-written descriptor as authority. An invalid descriptor has zero fields except sequence. Compositor publication follows its existing bootstrap-copy acknowledgement at word 472.

PPR1 frames are fixed at 256 bytes with a 64-byte header and at most 192 data bytes. READ, BEGIN, PART and COMMIT use exact operation, request ID, binding sequence, revision, length and offset correlation. Reserved bytes and unused tails are zero; capabilities are refused. At most 480 bytes are assembled before a separate complete COMMIT can mutate storage. Reads return only the selected user's value and revision. SDK operations are nonblocking; cancellation or a lost COMMIT confirmation preserves uncertainty until a subsequent valid read. A COMMIT is never blindly resent.

## Persistent record

The existing system-domain volume holds one 4096-byte PPR1 aggregate at local slot 5, object 21. A 32-byte versioned header is followed by eight 504-byte entries and a zero tail. Each entry contains a nonzero user identifier, nonzero personal revision, bounded length, reserved bytes and up to 480 opaque bytes. Used entries are packed, users are unique, and unused entries and value tails are zero. Missing users read revision zero and an empty value; an intentionally stored empty value retains a nonzero revision.

The trusted service preserves all other entries, compares the selected user's revision, and uses the existing volume CAS, flush, readback and uncertainty handling. A full record, revision exhaustion, corruption, unreadability or unresolved system operation refuses the mutation. No user is evicted. Explicit absence may initialize a record; failed reads are not absence. Without a recovered SET1 store, the volume must give a definite answer about both SET1 records before the system state counts as settled. Their content does not matter, so damaged settings do not block preferences (amended 30 December 2026, issue #2262). AUTH and existing Settings operations retain priority and share the same volume client; a second concurrent upload path is not introduced.

This changes neither storage quotas nor cryptographic constructions and adds no encryption-at-rest or physical-security claim.

## Acceptance and evidence limits

Host checks cover canonical frames, fragmented limits, per-user CAS, other-user preservation, full/corrupt records, unknown commits, stale bindings and buffer clearing. Kernel integration must verify all direct lifecycle hooks, endpoint exhaustion and the absence of receive aliases. Product acceptance requires the ordinary authenticated native route to save and read a synthetic preference, reject old handles and late replies after lock, and retain the correct user's value after a cold restart. Compilation, simulated transports and a receiving storage descriptor do not establish this acceptance.

**Rollback:** Stop publication and revoke the private connections before removing their consumers. Preserve object 21 and reject unsupported versions; do not reinterpret it as SET1, expose it through a generic app grant, or erase another user's entry. Removing the feature does not authorize downgrading the volume format or its durability guarantees.
