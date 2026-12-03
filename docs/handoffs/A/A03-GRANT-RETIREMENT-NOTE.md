# A03 grant retirement on session end: contract note

**Status:** contract note for GOLF A03 box 7 (task 3, step 1), 3 December 2026.
Records one choice agreed between A (broker) and K (kernel session source). It changes
no reviewed rule of `A03-SESSION-PRINCIPAL-SPEC.md` revision 5 and adds no kernel
interface. Kernel facts were confirmed by K against `origin/main` `b1cdcb335812`
(`capability-core` `session_*`, `kernel/src/m2/m3/session.rs`).

## 1. Kernel facts the broker relies on (K)

- A session key is `index | generation << 32` and names exactly one incarnation of a
  slot. `user` is immutable per incarnation.
- The generation advances only when retirement completes (section 4.5 step 3,
  `finish_session`); `session_open` and `session_set_state` do not advance it.
- `session_query(observe, key)` for a key held by the broker returns:

| Kernel event | Result for the held key |
|---|---|
| Lock (`Active → Locked`) | `Ok`, state `Locked`; key, generation, user unchanged |
| Unlock (`Locked → Active`) | `Ok`, state `Active`, `unlock_epoch + 1` |
| Another session becomes `Active` | `Ok`, this session's `switch_epoch + 1` (on overflow the session is retired instead) |
| Retirement step 1 (`Retiring`) and later | `Err(Revoked)` |
| Slot reused after completed retirement | `Err(Revoked)` (new generation; the new session is never returned) |
| Key 0 or malformed key | `Err(Revoked)` |

- A slot whose generation cannot advance is marked retired and never reused.
- Retirement steps 2 and 3 are synchronous on a single CPU: every process bound to the
  session is reaped before `session_retire`, `session_set_state` or `session_open`
  returns. A delivery racing a check-then-act finds no live process of the old session
  (`Closed`).
- Keys are **not** unique across boots: the generation restarts at 1 and the session
  record carries no boot identifier.

## 2. Choice: lazy retirement at use plus a sweep on each observe poll

A grant records `(pid, key, user, switch_epoch, object, revision, rights)`;
`unlock_epoch` at grant time is kept for diagnostics only (U1, unchanged).

1. **At use (lazy).** Every request is decided on `session_of(observe, sender)`,
   which yields a record only for an `Active` session:
   - No `Active` record (`Locked`, `Retiring`, `Revoked` or any error): deny, do not
     retire. `session_of` cannot tell `Locked` from a dead session, and retiring here
     would break U1. A same-user lock and unlock resumes the grant (U1, revision 5;
     reviewed by K, U and B).
   - `Active` with a different key, user or `switch_epoch` than a grant of the sender
     records: retire those grants, then decide the request without them.
   - `Active`, equal key, user and `switch_epoch`: honour, subject to the revision 4
     commit re-check (`session_query` of the key) immediately before the reply.
2. **Sweep.** On each `SESSION_OBSERVE` poll the broker queries the key of every live
   grant with `session_query` and retires those whose result is `Revoked`, any error,
   `Retiring`, or a record with a changed user or `switch_epoch`; `Locked` with equal
   fields is kept. Grants of a dead session are also retired when the broker learns
   that the holder process ended (`retire_process`). Safety rests on the check at use,
   which never honours a grant outside its `Active` session; the sweep and
   `retire_process` bound how long a dead grant occupies a table entry.
3. **Boot scope.** Grants live only in broker memory and are never persisted, so they
   end with the boot. Any future persistence must bind a boot nonce and re-validate
   through `session_query`. A broker restart within one boot starts with an empty table.

The retirement mechanism is the `Revoked` result, not a generation or user comparison:
an old key never yields a record of a later incarnation.

## 3. Considered and not taken

K proposed that a grant also snapshot `unlock_epoch` and be retired on `Locked`. That
would revoke all task permissions on every screen lock, contrary to U1. U1 stays in
force unless U changes the user-facing rule and B and K review the change.

## 4. Native proof (box 7, after #790 lands)

The broker cases need: the right session performs the limited action; another user, an
expired generation (reused slot, old key) and an app-supplied identity are refused;
sign-out (`session_retire`) and revocation retire grants; lock denies without
retiring and unlock resumes; a reboot leaves no grant. K drafts the kernel-side
session-principal fixture case list; A reviews it.
