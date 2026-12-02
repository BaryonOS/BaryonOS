# A03 session-principal binding (specification proposal)

- **Status:** proposal for review by K, U and B. Nothing in this file is
  implemented, built or tested. It closes box 1 of the `GOLF A03` checklist
  on issue #667 (issuecomment-7341956645) once it lands; box 2 closes only
  with GO comments from K, U and B.
- **Basis:** main `6d1cfe01`, 2 December 2026.
- **Owner direction (27 Nov 2026, #536 issuecomment-7227628903):** A03 stays
  fail-closed and TEST-only until a trusted session-principal source exists.
  The proposed source is a kernel-issued session identity
  `(session_id, user_id, generation)` bound to the existing capability
  lifecycle. U owns the trusted flow that creates and retires it (accepted in
  issuecomment-7227651173), K owns issuance and retirement, and B gives the
  Security Floor GO.
- **Unchanged:** the A03 acceptance text, the Security Floor (ADR-035), D1–D3,
  owner option A for exit retirement (reply-endpoint closure) and the trusted
  dialog design reviewed in issuecomment-7219926332.

## 1. Problem

The native broker authenticates every request by the kernel-supplied sender
PID, and `actor(pid)` in `sdk/examples/task-grant-broker/src/lib.rs` maps that
PID directly to the app identity. No kernel object records which user or
session a process belongs to. A grant can therefore not be tied to a user, a
second session cannot be told apart from the first, and the broker cannot
establish that a requested object lies within the signed-in user's scope
(B1 in issuecomment-7222210086). `PROFILES-AND-USERS.md` states that the
sign-in and lock flow is not implemented.

## 2. Invariants

- **S1.** Only the kernel issues session identities. A ring-3 process cannot
  create, choose, forge or alter the session identity of any process,
  including itself.
- **S2.** A session identity can be opened only by the holder of a
  manifest-only, non-delegable issue right. Kernel bootstrap gives that right
  to the trusted session service alone.
- **S3.** A process's session binding is fixed at spawn and immutable for
  its lifetime. A process inherits the binding of its spawner, or the binding
  the issue-right holder names when it launches into a session it opened.
- **S4.** A retired session identity never becomes valid again. Its slot
  generation advances on retirement, so a stale key fails with `Revoked`.
- **S5.** Retiring a session ends every process bound to it through the
  existing process-exit path before the identity is reported retired. The
  broker's existing reply-endpoint closure (T2c-3) then retires their grants.
- **S6.** The broker grants, prompts and serves only for a sender whose
  kernel-reported session is `Active` and whose user matches the object's
  owner scope. Every other case is a deny with zero prompts.
- **S7.** Any missing, unknown or inconsistent session state is a deny.

## 3. Facts on main this design relies on

- `Engine::register` in `crates/capability-core/src/lib.rs` accepts a PID only
  when it is greater than `last_pid`, so a PID is never reused within one
  boot. A PID plus an immutable binding therefore identifies one process
  incarnation. K is asked to confirm this also holds for the SMP and
  `m2_legacy` paths (question K1).
- `Message320` has a 64-bit `reserved` word next to `sender_pid`.
  `validate_send` rejects a nonzero value from a sender, the send path sets
  `sender_pid` at enqueue, and the queue invariant check requires
  `reserved == 0` for queued messages.
- Manifest-only objects such as `ANCHOR` are created by
  `create_anchor`/`create_console_source` with a per-slot generation, and they
  are checked by `check_console_source`, which returns
  `index | generation << 32` as the object key.

## 4. Proposed kernel interface (K owns the final form)

### 4.1 Session object

- A new object table `sessions[MAX_SESSION_OBJECTS]`, initially 2 (one active
  session and one locked session, following the first-version rule in
  `PROFILES-AND-USERS.md`).
- Each entry holds `generation: u32`, `state` (`Free`, `Active`, `Locked`,
  `Retiring`), `user_id: u64` (nonzero) and `issuer_pid`.
- **Session key:** `index | generation << 32`, the same shape as other object
  keys. In the owner's tuple, `session_id` is the index, `generation` is the
  slot generation and `user_id` is the stored value. Key 0 means "no session".

### 4.2 Rights

Bit values are placeholders; K allocates them.

- `SESSION_ISSUE`: manifest-only, non-delegable, one holder. Granted by kernel
  bootstrap to the trusted session service only.
- `SESSION_OBSERVE`: manifest-only, non-delegable. Granted by kernel bootstrap
  to the task-grant broker and, later, to the dialog service. It reveals the
  user and state of a session key and nothing else.

### 4.3 Operations

| Operation | Right | Effect | Errors |
|---|---|---|---|
| `session_open(issue, user_id) -> key` | `SESSION_ISSUE` | Allocates a free slot in state `Active` with this `user_id` | `Quota` (no free slot), `Invalid` (`user_id == 0`), `Access`, `Type` |
| `session_set_state(issue, key, Locked or Active)` | `SESSION_ISSUE` | Changes the state only; no capability changes | `Revoked` (stale key), `Invalid` (from `Retiring`) |
| `session_retire(issue, key)` | `SESSION_ISSUE` | Runs the retirement order in 4.5 | `Revoked` (already retired) |
| `session_query(observe, key) -> (user_id, state)` | `SESSION_OBSERVE` | Read-only | `Revoked` (stale or retired key) |
| spawn into a session | `SESSION_ISSUE` plus the existing launch right | The child's binding is the named key; only for a session this holder opened | `Access`, `Revoked` |

The user identifier is chosen by the session service after authentication.
The kernel cannot verify a password and does not try; S2 makes the session
service the only possible source. B owns the authentication step itself
(agreement recorded under ADR-KEYRING-LOCK-20261126, draft #631).

### 4.4 Delivering the sender's session to a receiver

**Preferred, option A:** at enqueue, where the send path already writes
`sender_pid`, the kernel also writes the sender's session key into the
`reserved` word (renamed `sender_session`).
- Senders must still send 0, so `validate_send` is unchanged.
- The queue invariant becomes `sender_session == binding(sender_pid)` at
  enqueue time.
- The principal is then bound to the exact message, with no extra syscall
  and no time-of-check/time-of-use gap.

**Alternative, option B:** `session_of(observe, pid) -> key`.
- It is race-free only because PIDs are not reused and bindings are
  immutable.
- A sender that exited before the query yields `Closed`, which the broker
  treats as a deny.
- It costs one syscall per request.

K chooses (question K2).

### 4.5 Retirement order (`session_retire`)

One serialized kernel transaction, failing closed at every step:

1. Set the state to `Retiring`. From this point `session_query` returns
   `Revoked`, and `session_open`, spawn into the session and
   `session_set_state` are refused.
2. Kill every process bound to the key through the existing
   `m4::process_exit` path. Their endpoints close, so the broker's
   reply-endpoint probe observes `Revoked`/`Closed` and retires their grants
   (T2c-3, unchanged).
3. Advance the slot generation and set the slot to `Free`.

If step 2 cannot complete, the slot stays `Retiring` and is never reused (S4,
S7). K decides whether step 2 is synchronous or completes asynchronously
before step 3 (question K3).

### 4.6 Lifecycle from the trusted flow (U input)

U's lifecycle (#536 issuecomment-7342016368) drives the operations above:

- **Sign-in:** after authentication on its own surface, the session service
  calls `session_open`. The shell, an app or an app-supplied PID never
  triggers it.
- **Lock and unlock by the same user:** `session_set_state` only. The key and
  generation are unchanged.
- **User switch:** the first session goes to `Locked`; a second
  `session_open` gives the second session its own slot and generation.
- **Sign-out, guest sign-out or shutdown:** `session_retire`.
- **Session-service death:** fail closed, with no silent re-issue. K
  decides between retiring and freezing the session (question K5); U
  requires a fresh sign-in in both cases.

The system-level order around the kernel transaction in 4.5 (U proposal; K
and B to confirm):

1. Input is cut and goes to the session service only.
2. Pending prompts for the session are answered DENY.
3. `session_retire` runs (4.5).
4. Session apps end. An interactive sign-out handles unsaved work (FR-S04)
   before step 1; a forced retirement never waits on an app.
5. Keys are erased in B's order (ADR-KEYRING-LOCK-20261126).
6. The sign-in screen appears.

In the kernel transaction, apps end inside step 3 (4.5 step 2). U's step 4
is satisfied by that kill path, and the interactive unsaved-work handling
happens before step 1.

## 5. Broker changes (A)

- `Actor` gains `session: u64` (key) and `user: u64`. Grants are bound to
  `(pid, session, user, object, revision, rights)`.
- **Per request:**
  - Sender session key 0: deny, with a new code `DENIED_NO_SESSION`.
  - `session_query` returns anything other than `Active`: deny, except
    `CLOSE`/`RETIRE` of the sender's own grants.
  - Grant key or user differs from the sender's: deny and retire that grant.
- **Lock:** while a session is `Locked`, the broker issues no prompt and no
  new grant for it and serves no `READ`/`WRITE` for it. A pending prompt for
  that session is answered as a deny. This is stricter than the key rule in
  `PROFILES-AND-USERS.md` (keys may stay in memory while locked); U and B are
  asked whether existing grants may keep serving while locked (questions U1,
  B2).
- **Retirement detection:** each round, the broker probes `session_query`
  for every session key that holds live grants, next to the existing
  reply-endpoint probe. `Revoked` retires every grant of that session. This
  reuses the polled pattern of option A and adds no general kernel event
  channel.
- **Dialog route:** the prompt request to the dialog service carries the
  sender's session key and user. The dialog service checks with its own
  `SESSION_OBSERVE` handle that the session is `Active` and owns the visible
  surface, before it shows anything (U-R1/U-R2 constraints unchanged).

## 6. Object scope (B1)

- **TEST profile:** kernel bootstrap records one `owner_user_id` for the
  read-only volume domain 0 together with the broker's volume grant. The
  broker reads it through a kernel query, never from a request. A sender whose
  session `user_id` differs is denied with zero prompts.
- **Product:** per-object and per-name user namespaces come from encrypted
  object storage (`ENCRYPTED-OBJECT-STORAGE.md`, S and B). That work is outside
  this slice. B is asked whether a volume-level user binding is sufficient for
  the A03 claim, or whether A03 acceptance must wait for per-object namespaces
  (question B1).

## 7. Native negative tests (TEST profile, raw QEMU exit 33 each)

| ID | Case | Expected |
|---|---|---|
| N1 | App process sends a nonzero `reserved`/`sender_session` | `Invalid` at send; nothing queued |
| N2 | Process without `SESSION_ISSUE` calls `session_open` | `Access`/`BadHandle`; no slot used |
| N3 | Attempt to delegate `SESSION_ISSUE` or `SESSION_OBSERVE` | refused; holder set unchanged |
| N4 | Request from a process with no session binding | broker deny, zero prompts |
| N5 | Session retired; old key queried and used | `Revoked`; bound processes dead; all their grants retired before the generation advances |
| N6 | New session opened in the reused slot; old key presented | `Revoked`; old grants are not usable by the new session |
| N7 | Second session with a different `user_id` requests an object of the first user | deny, zero prompts |
| N8 | Session `Locked`, then a request and a prompt | deny; no prompt shown; existing grants serve nothing (pending U1/B2) |
| N9 | Hostile helper in the same session claims the owner's identity | deny (existing T2b case, now with session binding) |
| N10 | Retirement interrupted (kill fails) | slot stays `Retiring`; queries `Revoked`; no reuse |
| N11 | Session service dies with a session `Active` | no silent re-issue; requests and prompts denied until a fresh sign-in (K5 decides retire or freeze) |
| N12 | Switch user, then sign out the first user | first key `Revoked`; second session's grants unaffected; first session's pending prompts answered DENY |

The existing cases stay green: `volume`, `volume-denied`, `normal`,
`denied`, `fault`, `native-sdk-app` and the six-stage NAS gate.

## 8. Write sets and owners

| Part | Owner | Files (indicative) |
|---|---|---|
| Session object, rights, operations, delivery, retirement | K | `crates/capability-core/src/lib.rs`, kernel syscall dispatch, `sdk/runtime/src/native.rs` |
| TEST session service and later the real sign-in/lock flow | U (UX), B (authentication step) | new service under `sdk/examples/` or `services/`, per U and B |
| Broker binding, scope check, new kernel profile cases | A | `sdk/examples/task-grant-broker/**`, `kernel/src/m2/m3/task_grant*.rs`, `tools/run_task_grant.py` |
| Hosted gate steps for the new cases | CI | `.github/**` (request only) |

A reports its kernel write set on #536 before any kernel commit. Shared files
(`kernel/Cargo.toml`, `kernel/src/m2/m3.rs`) are coordinated with K on #530.

## 9. Questions

- **K1.** Does PID non-reuse hold on every kernel path, including SMP and
  `m2_legacy`?
- **K2.** Option A (`reserved` → `sender_session`) or option B
  (`session_of`) for delivery?
- **K3.** Is retirement step 2 synchronous, and where does it sit relative to
  the existing `retire_authority` ordering?
- **K4.** Bit allocation and table size for `SESSION_ISSUE`,
  `SESSION_OBSERVE` and `MAX_SESSION_OBJECTS`.
- **U1.** Partly answered (issuecomment-7342016368): while locked, a request
  that would need a prompt is denied with zero prompts, and the lock screen
  shows no prompt content. Still open: may existing grants keep serving
  while locked?
- **U2.** Answered by U (issuecomment-7342016368): a TEST-only session
  service raises the "authenticated" event from a fixture and is visibly
  labelled TEST. It accepts no typed credentials, and the native shell keeps
  refusing local-user authentication. U builds it as box 4, after U03 unless
  it blocks A earlier.
- **K5.** When the session service dies: retire or freeze the session?
- **B1.** Is a volume-level user binding enough for the A03 scope claim?
- **B2.** Same as U1, from the key-isolation side (invariant 9).
- **B3.** Can A03 acceptance use a TEST session service with labelled fixture
  authentication, or must the session come from the real authentication flow
  (box 4 on the GOLF A03 checklist)? Until B answers, the conservative
  reading applies: the real flow is required.

## 10. Evidence limits

This is a design. No code, build or test exists for it. It claims no
acceptance and changes no score. Authentication, encrypted per-user
namespaces, hardware and a human audit are outside this slice.
