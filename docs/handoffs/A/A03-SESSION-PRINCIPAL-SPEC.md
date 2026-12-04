# A03 session-principal binding (specification)

- **Status:** design specification, revision 5. Nothing in this file is
  implemented, built or tested. Revision 1 (`9244b824`) was reviewed by B and
  K with GO with changes. Revision 2 folded in those changes:
  - B: issuecomment-7342095101;
  - K: issuecomment-7342102978.

  U's lifecycle (issuecomment-7342016368) is in 4.6.
- **Revision 4:** answers the automated review findings on #680 (Codex and
  Copilot threads). It changes the reviewed kernel interface, so it needs a
  delta GO from K, U and B (K6, U3, B5):
  - A → B → A handle invalidation through `switch_epoch` (N8b);
  - a commit re-check before every reply and grant commit (N14, M5);
  - empty-session completion (N15);
  - the full termination path as "kill";
  - retirement instead of freeze on session-service death (N11).
- **Revision 3:** records the GO comments on revision 2 (`3a55f66c`):
  - B: issuecomment-7342156145, with the B4 conditions in section 6;
  - K: issuecomment-7342156605, with two editorial notes;
  - U: issuecomment-7342244866, deciding U1.

  It applies only the edits those GO comments asked for (B4 conditions, M3,
  K's notes, U1 resume rule, N8/N8a, M4) and changes no reviewed kernel
  interface.
- **Checklist:** this file closes box 1 of the `GOLF A03` checklist on issue
  #667 (issuecomment-7341956645) once it lands. Box 2 (GO from K, U and B)
  closed on revision 2, and again on revision 4 with the K6, U3 and B5 delta
  GO; revision 5 records those answers.
- **Basis:** main `6d1cfe01`, 2 December 2026.
- **Owner direction (27 Nov 2026, #536 issuecomment-7227628903):** A03 stays
  fail-closed and TEST-only until a trusted session-principal source exists.
  - The source is a kernel-issued session identity
    `(session_id, user_id, generation)` bound to the existing capability
    lifecycle.
  - U owns the trusted flow that creates and retires it (accepted in
    issuecomment-7227651173).
  - K owns issuance and retirement.
  - B gives the Security Floor GO.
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
  generation advances on retirement, so a stale key fails with `Revoked`. A
  slot whose generation would overflow is retired permanently and never
  reused.
- **S5.** Retiring a session ends every process bound to it through the
  existing process-exit path before the slot is reused. The broker's
  reply-endpoint closure (T2c-3) retires their grants.
- **S6.** The broker grants, prompts and serves only for a sender whose
  kernel-reported session is `Active` and whose user matches the owner of
  the object's domain. The owner check runs before any prompt. Every other
  case is a deny with zero prompts.
- **S7.** Any missing, unknown or inconsistent session state is a deny.
- **S8.** System principals hold no user session. The session service, the
  broker and the dialog service are unbound, so `session_retire` can never
  kill them. Unbound is never an exemption: the broker denies every request
  from an unbound sender.
- **S9.** The session and user of a request come only from the kernel
  (`session_of`, `session_query`), never from the request body.

## 3. Facts on main this design relies on

- **PID non-reuse (K1, confirmed by K):**
  - Kernel PIDs come only from `State::next_pid` through
    `kernel_core::user::issue_pid` (rejects 0, `checked_add`, `Quota` on
    exhaustion), under the kernel lock on the BSP and SMP paths.
  - `Engine::register` refuses `pid <= last_pid`.
  - `m2_legacy` is built only under `native-smp-legacy`; the A03 TEST
    feature `compile_error!`s with that feature.
- **Message wire format:** `Message320` keeps its 64-bit `reserved` word at 0.
  `validate_send` rejects a nonzero value from a sender. The ring-3 runtime
  (`sdk/runtime/src/message.rs`, `validate`) rejects a received message with
  a nonzero `reserved`, so the kernel must not stamp it (K2).
- **Manifest-only objects:** objects such as `ANCHOR` are created with a
  per-slot generation. `check_console_source` returns
  `index | generation << 32` as the object key.

## 4. Kernel interface (K owns the final form)

### 4.1 Session object

- A new object table `sessions[MAX_SESSION_OBJECTS]` with
  `MAX_SESSION_OBJECTS = 2`: one active and one locked session, following the
  first-version rule in `PROFILES-AND-USERS.md`.
- Each entry holds:
  - `generation: u32`, starting at 1;
  - `state`: `Free`, `Active`, `Locked` or `Retiring`;
  - `user_id: u64`, nonzero;
  - `issuer_pid`;
  - `unlock_epoch: u32`, advanced by every `Locked → Active` transition
    (diagnostic);
  - `switch_epoch: u32`, advanced for every *other* live session whenever a
    session becomes `Active` (a `session_open`, or `session_set_state(Active)`
    of a different key). A plain lock and unlock by the same user leaves it
    unchanged; an A → B → A switch advances A's value (revision 4). It never
    wraps: a session whose value would overflow is retired (S4, N13; B5);
  - a live count of bound processes.
- **Session key:** `index | generation << 32`.
  - In the owner's tuple, `session_id` is the index, `generation` is the slot
    generation and `user_id` is the stored value.
  - Key 0 means unbound.
  - Lock and unlock change neither the key nor the generation.

### 4.2 Rights

K allocates the bits at implementation time from the next free bits on
`main`, coordinated on #530. Neither right carries `DERIVE`, `TRANSFER` or
`REVOKE`.

- `SESSION_ISSUE`: manifest-only, non-delegable, one holder. Granted by kernel
  bootstrap to the trusted session service only.
- `SESSION_OBSERVE`: manifest-only, non-delegable. Granted by kernel bootstrap
  to the task-grant broker, later to the dialog service, and to the NAS service
  for its administrator ingress only (P04). A holder queries only the
  kernel-supplied sender PID of a request it is serving, or the key that query
  returned; never a PID or key taken from a payload. It reveals the session
  record of a PID or key and nothing else.

### 4.3 Operations

| Operation | Right | Effect | Errors |
|---|---|---|---|
| `session_open(issue, user_id) -> key` | `SESSION_ISSUE` | Allocates a free slot in state `Active` with this `user_id`; advances `switch_epoch` of every other live session | `Quota` (no free slot), `Invalid` (`user_id == 0`), `Access`, `Type` |
| `session_set_state(issue, key, Locked or Active)` | `SESSION_ISSUE` | Changes the state; `Locked → Active` advances `unlock_epoch` and advances `switch_epoch` of every other live session | `Revoked` (stale key), `Invalid` (from `Retiring`) |
| `session_retire(issue, key)` | `SESSION_ISSUE` | Runs the retirement order in 4.5 | `Revoked` (already retired) |
| `session_of(observe, pid) -> [key, user_id, state, unlock_epoch, switch_epoch]` | `SESSION_OBSERVE` | Read-only, 40 bytes through the validated user-copy plan | `Access` (no right), `Closed` (PID not live or never issued), `Type` (live but unbound) |
| `session_query(observe, key) -> [key, user_id, state, unlock_epoch, switch_epoch]` | `SESSION_OBSERVE` | Read-only, same five words | `Revoked` (stale, retiring or retired key) |
| spawn into a session | `SESSION_ISSUE` plus the existing launch right | The child's binding is the named key; only for a session this holder opened | `Access`, `Revoked` |

The session service chooses the user identifier after authentication. The
kernel cannot verify a password and does not try; S2 makes the session
service the only possible source. B owns the authentication step itself
(agreement recorded under ADR-KEYRING-LOCK-20261126, draft #631).

### 4.4 Delivering the sender's session to a receiver (option B, K2)

The broker calls `session_of(observe, sender_pid)` for each request. This
keeps the 320-byte wire format and every existing queue and snapshot
invariant. It has no exploitable time-of-check gap:
- PIDs are never reused and bindings are immutable, so the call returns
  only the sender's own binding or a refusal;
- the call reports the current state, which is stricter than the state at
  enqueue;
- a message enqueued before its session was retired is denied, because the
  call then returns `Revoked`.

The broker uses `session_query(observe, key)` to probe, each round, every key
that holds grants.

### 4.5 Retirement order (`session_retire`, K3)

1. **Synchronous, under the kernel lock.** The state becomes `Retiring`.
   From this point `session_of` and `session_query` return `Revoked`, and
   open, spawn-into and set-state are refused. The broker therefore denies
   everything for the session before any process has died.
2. **Same syscall.** `sched::kill_request` is issued for every live bound
   process; none returns to ring 3 afterwards. Single-CPU profiles use the
   existing non-SMP kill path.
3. **Asynchronous completion.** Each bound process's teardown passes
   `retire_authority`, which decrements the session's live count. When the
   count reaches 0 and the state is `Retiring`, the slot generation advances
   and the slot becomes `Free`. On generation overflow the slot is retired
   permanently instead (S4). Step 3 never happens before the last bound
   process has passed `Engine::exit`, so the reply-endpoint probe has already
   retired its grants (S5).

**Empty session (revision 4):** if the live count is already 0 when step 1
runs (no process was ever spawned into the session, or all have exited),
`session_retire` completes step 3 in the same syscall, with the same
generation advance and overflow rule. No callback is needed (N15).

"Kill" in step 2 means the full existing termination path: scheduler
termination with SMP quiescence (`kill_request`/`kill_commit`),
`retire_authority` with its display, input, keyring and network detachment,
then the capability engine's `exit`. `m4::process_exit` alone is not the
retirement operation.

If a teardown never completes, the slot stays `Retiring` forever (S4, S7,
N10).

### 4.6 Lifecycle from the trusted flow (U input, K5)

U's lifecycle (#536 issuecomment-7342016368) drives the operations above:

- **Sign-in:** after authentication on its own surface, the session service
  calls `session_open`. The shell, an app or an app-supplied PID never
  triggers it.
- **Lock and unlock by the same user:** `session_set_state` only. The key and
  generation are unchanged; `unlock_epoch` advances on unlock. Unlock follows
  the O8 order (authentication, T5f-1, UNLOCK, T5f-2); in the TEST profile
  the authentication is the fixture event.
- **User switch:** the first session goes to `Locked`; a second
  `session_open` gives the second session its own slot and generation.
- **Sign-out, guest sign-out or shutdown:** `session_retire`.
- **Session-service death (K5, revision 4): retire, not freeze.**
  - The existing launch path makes the spawner the owner of each process
    (`kernel/src/m2/m3/supervisor.rs`). When the session service dies,
    `Engine::orphans` and `reap_orphans` end the apps it launched, and
    `Engine::exit` revokes the capabilities derived from it. A freeze could
    therefore not preserve the apps or their authority (review finding on
    #680).
  - On exit or fault of the `SESSION_ISSUE` holder, every session it opened
    enters `Retiring` in the same teardown, under the kernel lock and before
    orphan reaping:
    `session_of` and `session_query` return `Revoked`. The bound processes
    end through the existing orphan cleanup, and each slot completes
    step 3 of 4.5 when its live count reaches 0.
  - This fails closed and has no re-issue. A fresh sign-in creates a new
    session with a new generation (U's requirement). Unsaved work in the
    session's apps is lost on a session-service crash in this slice.
  - Preserving apps across a session-service crash needs a separate kernel
    process-ownership design (K). It is a non-blocking follow-up and not part
    of A03; U requires it as a tracked issue (U3).

The system-level order around 4.5 (U proposal, confirmed in substance by K
and B):
1. Input is cut and goes to the session service only.
2. Pending prompts for the session are answered DENY.
3. `session_retire` runs (4.5).
4. Session apps end. An interactive sign-out handles unsaved work (FR-S04)
   before step 1; a forced retirement never waits on an app.
5. Keys are erased in B's order (ADR-KEYRING-LOCK-20261126).
6. The sign-in screen appears.

## 5. Broker changes (A)

- `Actor` gains `session: u64` (key), `user: u64` and `switch_epoch: u32`.
  Grants are bound to `(pid, session, user, switch_epoch, object, revision,
  rights)`. The `unlock_epoch` at grant time is recorded for diagnostics only
  (U1).
- **Per request, in this order:**
  1. Call `session_of(observe, sender_pid)`. `Type` (unbound) is a deny with
     the new code `DENIED_NO_SESSION`. `Closed`, `Revoked` or any other
     error is a deny.
  2. If the state is not `Active`, deny everything except `CLOSE`/`RETIRE`
     of the sender's own grants.
  3. Owner check (section 6) before any prompt: a mismatch is a deny with
     zero prompts.
  4. If the grant's session, user or `switch_epoch` differs from the
     sender's, deny and retire that grant.
  5. **Commit re-check (revision 4).** Immediately before the broker sends
     any reply that carries data or an `OK`, and before it commits a grant
     from a dialog decision, it calls `session_query(observe, key)` again.
     Unless the result is still `Active` with the same key, user and
     `switch_epoch`, it discards the result and denies. A dialog decision
     that arrives for a session that is no longer `Active` is a deny and
     grants nothing.
- **In-flight bound (revision 4):** with step 5, no reply leaves the broker
  and no grant is committed after the broker has observed `Locked`,
  `Retiring`, `Revoked` or a changed `switch_epoch`.
  - The residual window is the single send syscall after the re-check: a lock
    that completes inside it can let one reply through. That reply carries an
    object of the same user, to a process of that same session, and was
    authorised before the lock. B2 raised no key-isolation objection to a
    locked session's own grants.
  - Retirement leaves no such window for delivery, because the bound
    processes are killed (4.5 step 2).
  - B5 (B, 2 Dec): no lock barrier is required for the TEST slice, under
    these conditions:
    - nothing is sent after the broker observes `Locked`, `Retiring`,
      `Revoked` or a changed `switch_epoch`;
    - replies only ever go to the authenticated sender PID;
    - the acceptance record documents the residual window.

    A barrier becomes required only if `Locked` later becomes a
    confidentiality boundary, such as key erasure on screen lock.
- **Lock (U1, decided by U in issuecomment-7342244866):**
  - While a session is `Locked`, the broker issues no prompt and no new
    grant for it and serves nothing. Pending prompts are answered DENY.
    Existing grants stay recorded but suspended.
  - After the same user unlocks the same key (same key, same `user_id`, same
    `switch_epoch`, state `Active`), the grants resume.
  - After an A → B → A switch, A's `switch_epoch` has advanced. A's old grants
    are therefore retired, not resumed, and A's apps must ask again. This
    meets the key-transition rule in `PROFILES-AND-USERS.md`: old handles do
    not silently become valid again after returning (N8b).
  - Lock time counts toward a grant's duration. A grant that expired during
    the lock is retired, not resumed.
  - Rationale (U): ADR-058 familiar lock behaviour; re-prompting after every
    auto-lock would produce endless permission dialogues.
  - B has no key-isolation objection to resume (B2). If U later allows
    serving *while* locked, B's conditions (a)–(e) in
    issuecomment-7342095101 apply.
- **Retirement detection:** each round, the broker probes `session_query` for
  every key that holds live grants, next to the existing reply-endpoint
  probe. `Revoked` retires every grant of that session. This reuses the
  polled pattern of option A and adds no general kernel event channel.
- **Dialog route:** the prompt request to the dialog service carries the
  sender's session key and user. The dialog service checks with its own
  `SESSION_OBSERVE` handle that the session is `Active` and owns the visible
  surface, before it shows anything. The U-R1/U-R2 constraints are
  unchanged.

## 6. Object scope (B1)

B accepts a volume-level owner binding for the A03 claim when every volume
domain has exactly one owner (issuecomment-7342095101).

- **Owner record:** kernel bootstrap takes `owner_user_id` for volume domain 0
  from the manifest. It is immutable for the boot and never taken from a
  request.
- **Delivery (K, change 5):** a kernel-written startup word next to the
  existing volume-service pin in the broker's bootstrap words, not a new
  syscall. B's condition reads "only through a manifest-only right or an
  equivalent read-only query". B confirmed the equivalence (B4) under four
  conditions:
  1. The kernel writes the word at spawn from the manifest into the
     broker's private bootstrap words. It is never rewritten and no other
     process maps it.
  2. The broker copies it once into immutable state and never takes an
     owner from IPC.
  3. Word 0 means deny-all with zero prompts.
  4. The kernel gate checks the word against the manifest owner, like the
     volume-service pin equation, with a wrong-word red control (M3).
- A domain with no recorded owner, owner 0, or an administrator or system
  owner denies every user session with zero prompts.
- A `user_id` is never reissued to a different profile while any domain
  records it as owner or a NAS records it as administrator.
- **Claim limit:** ownership is per volume domain only. The acceptance record
  states that the following are not claimed:
  - shared or mixed-owner volumes;
  - per-object and per-name namespaces;
  - on-disk encryption (invariant 7, B02, `ENCRYPTED-OBJECT-STORAGE.md`).

  These come from encrypted object storage (S and B), outside this slice.

## 7. Native tests (TEST profile, raw QEMU exit 33 each)

| ID | Case | Expected |
|---|---|---|
| N1 | App process sends a nonzero `reserved` word | `Invalid` at send; nothing queued (existing `validate_send` rule) |
| N2 | Process without `SESSION_ISSUE` calls `session_open` | `Access`/`BadHandle`; no slot used |
| N3 | Attempt to delegate `SESSION_ISSUE` or `SESSION_OBSERVE` | refused; holder set unchanged |
| N4 | Request from an unbound process | broker deny `DENIED_NO_SESSION`, zero prompts |
| N5 | Session retired; old key queried and used, including a message enqueued before retirement | `Revoked`; queued message denied; bound processes killed; slot `Free` only after the last teardown |
| N6 | New session opened in the reused slot; old key presented | `Revoked`; old grants are not usable by the new session |
| N7 | Second session with a different `user_id` requests an object of the first user | deny, zero prompts |
| N7a | User session requests an object in an administrator-owned or unowned domain | deny, zero prompts |
| N8 | Session `Locked`, then a request and a prompt; then unlock of the same key by the same user | deny while locked; no prompt; the pre-lock grant is served again after unlock; a grant that expired during the lock is retired |
| N8a | User switch: the first session is locked, the second is active | the first session's grant is never served to the second session's processes |
| N9 | Hostile helper in the same session claims the owner's identity | deny (existing T2b case, now with session binding) |
| N10 | A bound process's teardown never completes | slot stays `Retiring`; queries `Revoked`; no reuse |
| N11 | Session service dies with a session `Active` and apps it launched | session `Retiring` before orphan reaping; queries `Revoked`; requests and prompts denied; apps end; no re-issue; slot freed when the live count reaches 0 |
| N12 | Switch user, then sign out the first user | first key `Revoked`; second session's grants unaffected; first session's pending prompts answered DENY |
| N8b | A → B → A: A locked, B signs in, B locks, A unlocks | A's pre-switch grants are retired, not served; a new request from A prompts again |
| N13 | Generation at its maximum, then retirement | slot retired permanently; no reuse |
| N14 | Lock, and separately retirement, injected between authorisation and reply, and between prompt and dialog decision (TEST hook) | the result is discarded and the request denied; the dialog decision grants nothing |
| N15 | `session_retire` on a session with no live bound process | slot `Free` (or permanently retired on overflow) in the same syscall |
| M1 | Mutation control: broker takes the session or user from the request body | the gate fails (red) |
| M2 | Mutation control: owner check moved after `PROMPT` | the gate fails (red) |
| M3 | Mutation control: kernel writes a wrong `owner_user_id` startup word | the kernel gate's manifest-owner equation fails (red) |
| M4 | Mutation control: broker serves a grant while its session is `Locked` | the gate fails (red) |
| M5 | Mutation control: commit re-check (section 5 step 5) removed | N14 fails (red) |

The existing cases (`volume`, `volume-denied`, `normal`, `denied`, `fault`)
launch their apps into a fixture session; unbound gets no exemption (S8).
They stay green, as do `native-sdk-app` and the six-stage NAS gate.

## 8. Write sets and owners

| Part | Owner | Files (indicative) |
|---|---|---|
| Session object, rights, operations, `switch_epoch`, retirement (including empty-session completion and retirement on issuer death), `compile_error!` with `native-smp-legacy` | K | `crates/capability-core/src/lib.rs`, kernel syscall dispatch, `sdk/runtime/src/native.rs` (`session_of`/`session_query` wrappers; `SESSION_ISSUE` wrappers when U's service exists) |
| TEST session service (explicit TEST feature, no typed credentials) and later the real sign-in/lock flow | U (UX), B (authentication step) | per U and B |
| Broker binding, owner check, `owner_user_id` startup word and its gate equation (K reviews), new kernel profile cases, mutation controls | A | `sdk/examples/task-grant-broker/**`, `kernel/src/m2/m3/task_grant*.rs`, `tools/run_task_grant.py` |
| Hosted gate steps for the new cases | CI | `.github/**` (request only) |

A reports its kernel write set on #536 before any kernel commit. Shared files
(`kernel/Cargo.toml`, `kernel/src/m2/m3.rs`) are coordinated with K on #530.
Implementation (box 3) starts after K, U and B GO on the same head.

## 9. Questions and answers

- **K1.** PID non-reuse: holds on every path the A03 profile can build (K).
- **K2.** Delivery: option B, `session_of` and `session_query` (K).
- **K3.** Retirement: synchronous steps 1–2, asynchronous step 3 gated on
  the live count (K).
- **K4.** `MAX_SESSION_OBJECTS = 2`; K allocates the bits at
  implementation (K).
- **K5.** Session-service death: **revision 4 changes freeze to retire**,
  because orphan reaping and `Engine::exit` would end the apps and revoke
  their authority anyway (4.6). Preserving apps across a session-service
  crash is a K follow-up. K is asked to confirm (K6).
- **K6.** Delta GO on revision 4 (K, #536 issuecomment-7342727392):
  - `switch_epoch` is overflow-checked for every affected session before
    any mutation; the record is 40 bytes;
  - an empty retire completes in the same call;
  - issuer death sets `Retiring` in `Engine::exit` before reaping, and the
    kernel session reap mirrors `reap_orphans`;
  - on the single-CPU TEST profile the kill is the full non-SMP termination
    path (`process_died`, `Dying`, cleanup, `retire_authority`,
    `Engine::exit`). SMP is excluded by `compile_error!`.
- **U1.** Resume after the same user unlocks the same key; `unlock_epoch`
  is diagnostic only; lock time counts toward duration (U,
  issuecomment-7342244866).
- **U2.** The TEST session service raises the "authenticated" event from a
  fixture, is visibly labelled TEST, accepts no typed credentials, and the
  native shell keeps refusing local-user authentication (U). U builds it as
  box 4.
- **B1.** A volume-level owner binding is sufficient under the conditions and
  the claim limit in section 6 (B).
- **B2.** No key-isolation objection either way; U decides; the TEST slice
  uses the strict rule (B).
- **B3.** A labelled TEST session service with fixture authentication is
  acceptable from the Security Floor side (B), under these conditions:
  - It builds only under an explicit TEST feature and accepts no typed
    credentials.
  - The kernel and broker paths are the product paths; only the
    "authenticated" trigger is a fixture, and replacing it with B's
    authentication step changes no kernel or broker interface.
  - Unlock follows the O8 order.
  - The acceptance record states that user authentication, lock security
    and H05 are not demonstrated.

  The PR guard judges at acceptance whether this meets the owner direction.
- **B5.** Delta GO on revision 4 (B), under these conditions:
  - no lock barrier is needed for the TEST slice, under the conditions in
    section 5;
  - `switch_epoch` never wraps;
  - on issuer death, `Retiring` is set under the kernel lock before orphan
    reaping.
- **U3.** Delta GO on revision 4 (U, #536), with these terms:
  - **Prompts after a switch:** confirmed. Prompts reappear after another
    user was active in between, while a plain lock and unlock still resumes.
    The first prompt after a switch says access was reset because another
    account was used (copy with box 4).
  - **Retire on session-service death:** accepted for the TEST slice only,
    on three conditions:
    - the acceptance record states that unsaved work is lost on
      session-service death in this slice;
    - the K follow-up (preserve apps across a service crash) is a tracked
      issue;
    - the TEST service text says that apps are closed.
- **B4.** The kernel-written `owner_user_id` startup word is equivalent,
  under the four conditions in section 6 (B GO on revision 2).

## 10. Acceptance-record statements

These conditions from the reviews must appear in the A03 acceptance record:
- Ownership is per volume domain only. Shared or mixed-owner volumes,
  per-object and per-name namespaces and on-disk encryption are not claimed
  (B1).
- User authentication, lock security and H05 are not demonstrated; only the
  "authenticated" trigger is a labelled TEST fixture (B3).
- One authorised reply can cross a lock inside the single-send window after
  the commit re-check (B5).
- Unsaved work is lost on session-service death in this slice (U3).

## 11. Evidence limits

This is a design. No code, build or test exists for it. It claims no
acceptance and changes no score. Authentication, lock security, encrypted
per-user namespaces, H05, hardware and a human audit are outside this slice.
