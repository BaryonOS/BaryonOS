# R02 L1: batched SUR1 commit replies (design)

**Status: design only.** Nothing in this document is implemented, measured, frozen or
accepted. GOLF R02 stays at 2/16 and the score at 43/100. This is the first deliverable
under U's GO for question (b)
([#530 issuecomment-7377714754](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7377714754)),
with R as the single writer and U as the reviewer. U gave GO on the design
([#530 issuecomment-7378787384](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7378787384)).
B reviewed the field table in §5 (U's addition E) and gave GO with seven binding conditions
([#789 issuecomment-7378966220](https://github.com/BaryonOS/BaryonOS/pull/789#issuecomment-7378966220)). They are written into §4.1, §4.3, §5, §7 D and §8. B reviews the trust-boundary
rows again at the implementation PR's exact head. The implementation, the preregistration
and the run follow in separate PRs (§10).

## 1. Why L1, and the bounds

The repaint-attribution run preregistered in #774 and recorded in draft #778 placed the
bracket [S(W′), S(W)] at [1.5 %, 14.3 %] of the 491.4 ms full frame (local KVM, one guest
CPU, three runs per arm). Both ends are at most 20 %. The preregistered outcome is
therefore **L1 (batched replies) first, then L2 (scheduler, K)**: most of the REPLY wait,
64 % of the frame, is round-trip and switch cost rather than compositor per-tile work.
That result is diagnostic and selects a lever. It is not a budget value.

U accepted R's five bounds as written
([#530 issuecomment-7377699756](https://github.com/BaryonOS/BaryonOS/issues/530#issuecomment-7377699756)):

1. Design first. This document gives the invariant, the change to the commit/reply exchange
   and the negative tests.
2. No new authority: no new capability, right or system call. Per-tile validation and
   rejection, damage semantics and the client's output stay byte-identical. Only how
   replies are grouped changes, and the wire change is versioned.
3. U02/U03 behaviour is unchanged, including InputLost, focus, the #589 windows and the
   lost-input rule.
4. Measurement is a before/after `DIAG_F_WALL` per full frame with the same diag-tick
   probe, preregistered before the run, on an exclusive QEMU, with K informed.
5. L2 (K) follows L1.

U added A–E. §7 answers each one, and §8 maps every addition to at least one negative test.

## 2. The exchange today (baseline for every comparison)

The values below were read at `origin/main` `39d7056e`.

- **Messages per tile.** `Session::blit` (`ui/surface-protocol/src/client.rs`) sends
  `Begin`, five `Chunk` messages (`CHUNK` = 208 bytes, at most 1024 bytes per tile) and
  `Commit`: seven messages per full tile. A solid tile in retained mode sends two
  (`SolidBegin`, `Commit`) and a `Retain` run sends one. Every send is a kernel entry. On
  the single-CPU path every kernel entry is a scheduling point.
- **One reply wait per tile.** After `Commit` the client calls `receive_reply`. It takes one
  absolute deadline `wait_start + REPLY_DEADLINE_TICKS` (150) with ABI 1.10 `ipc_wait`.
  Only after a valid reply does it count the tile and advance (`Session::advance`). The
  client never sends tile k+1 before it has tile k's verdict.
- **Every service error is terminal on the client.** `Session::receive` closes the session
  on any non-zero reply status (`Error::Service`). Materiaal then sets `surface_failed`,
  closes input and returns `Error::Surface` (`sdk/examples/materiaal/src/lib.rs`, the
  `paint_step` error branch). Recovery goes through the supervisor:
  `detach_presentation`, then `rebind_presentation` with a fresh surface epoch from a
  replacement compositor (`sdk/examples/window-session/src/recovery.rs` refuses an unchanged
  `surface_epoch`). After a rebind, `damage_valid` is false and the next frame is dense.
- **Receiver.** `Receiver` (`ui/surface-protocol/src/lib.rs`) holds at most one staged
  tile (`stage: Option<Stage>`). A `Begin` while a tile is staged is `Busy`. The stage
  deadline is `begin + timeout`, with `timeout` = 200 in both compositors. `expire()` turns
  an elapsed stage into a `Timeout` reply and never into a positive acknowledgement.
- **Window-session compositor** (`sdk/examples/window-session/src/main.rs`):
  - Each pass polls input first, at most four offers every `INPUT_POLL_TICKS` (2).
  - It then calls `repaint`, then `expire` for both apps, then receives at most 16
    ingress messages.
  - Each app has one pending-reply slot. While it is occupied, further messages from that
    app are dropped and counted as `rejected`.
  - A reply that cannot be delivered for more than 200 ticks (`now - start > 200`) retires
    that app's leaf.
- **Kernel queues.** Every endpoint queue holds `QUEUE_CAPACITY` = 16 messages
  (`crates/capability-core/src/lib.rs`). Both apps (Materiaal and the calculator) and init
  share the compositor's ingress endpoint. Each app has its own reply endpoint.
- **Client step.** In the window-session and session-preview profiles, Materiaal runs
  `step_interactive`. Each call is one bounded input/save pass followed by at most four
  tile transactions, with no input serviced between them. The diagnostic one-tile `step`
  contract is separate and stays unchanged.
- **Other SUR1 parties.** The legacy desktop compositor (`sdk/examples/compositor`,
  `Receiver::new`, no retained backing), the calculator, the image viewer and the
  window-session isolation probe all speak SUR1 version 1.

## 3. Invariants

- **I1 (authority).** No new capability, right, system call, IPC tag, operation, error code
  or status value. The reply status range stays 0..=14.
- **I2 (output).** For a conforming client the compositor writes the same rectangles with
  the same bytes, in the same order and at the same point in its pass as today.
  `commit_with` still blits at each tile's `Commit`. Only the reply is deferred.
- **I3 (no tile after a failure).** In a batched session no tile is blitted after the first
  failure in that session. Together with the client's terminal handling (§2), the visible
  result of any rejection equals today's.
- **I4 (confirmation before record).** The client counts, advances and records a tile in
  its digest cache only after a reply confirms that tile. A failed batch confirms none of
  its tiles.
- **I5 (bounded).** The batch has a fixed cap (§6). The receiver adds a constant number of
  small fields, the client a fixed array of at most `BATCH_MAX_TILES` entries and
  Materiaal one bounded tile buffer. Nothing grows with input.
- **I6 (input cadence).** Neither side gains a loop that drains a whole batch. The
  compositor keeps its per-pass input poll and its bound of 16 ingress messages per pass.
  Materiaal keeps one input pass per `step_interactive` call and at most four tile
  transactions per call.
- **I7 (#589).** The client's Delivery error still comes first under a stalled compositor.
  The client's batch deadline is anchored before the batch's first `Begin`, so the ordering
  needs only today's pass-skew bound, for any cap (§7 B).
- **I8 (fail closed on version).** A version outside the receiver's accepted set, or a
  version that differs from the one fixed for the epoch, is refused. It is never guessed or
  upgraded.

## 4. Protocol revision: SUR1 version 2, opt-in

### 4.1 Versioning and coexistence

- The version is the existing header field at bytes 4..6, which `Header::encode` writes as
  1 today. Version 2 differs from version 1 only by the rules in §4.2 and §4.3.
- **Client opt-in.** A new `Session::enable_batched()` mirrors `enable_retained()`. It is
  allowed only after the authenticated `Info` and before the first paint (`frame == 0`,
  `next_tile == 0`). It fails with `Configuration` when the transport has no deadline
  (`reply_deadline` returns `None`, that is, no ABI 1.10 wait), so batching never runs
  without the batch deadline (§7 B). The native transport has a deadline exactly when the
  kernel ABI supports `ipc_wait` (`supports_ipc_wait`, ABI 1.10 and later). Materiaal calls
  it only in the window-session profile (bootstrap word 656 == 1), at the same place where
  it already calls `enable_retained()`, and repeats it in `rebind_presentation` next to the
  existing `enable_retained()` repeat, because every rebind creates a new session.
  Materiaal treats `Configuration` as fatal, as it does for `enable_retained()` today
  (`fail(11)` at start-up, a closed session and `Error::Surface` in
  `rebind_presentation`). There is no silent per-tile fallback in the batched profile, so a
  profile without the deadline fails visibly instead of measuring version 1.
- **Receiver opt-in.** Only the window-session compositor constructs batch-capable
  receivers. The legacy desktop compositor keeps `Receiver::new` and accepts version 1
  only. Its code does not change.
- **Version fixed per epoch.** `Info` stays version 1 in both directions and is unchanged,
  including the value 1 at Info-reply bytes 76..80. A batch-capable receiver fixes the
  epoch's version at the first accepted `Begin`, `SolidBegin` or `Retain`. A message that
  is refused for its peer, epoch, replay or position never fixes it. Each version case has
  one outcome (B's condition 2):
  - **Undecodable version.** Anything except 1 at a receiver that is not batch-capable,
    and anything except 1 or 2 at a batch-capable one, is refused without a reply, as an
    unknown version is today: `Header::decode` refuses it and `reject` returns `None`.
  - **Version-2 epoch.** A version-1 message from the peer in the current epoch gets a
    `Malformed` reply in version 2, and the receiver retires.
  - **Version-1 epoch at a batch-capable receiver** (the calculator's receiver in the
    window-session compositor). A version-2 message is refused without a reply, and the
    receiver stays open. This keeps today's behaviour, even for a non-conforming version-1
    client.
  - **Reply versions.** Every positive, `reject`, `expire` and `commit_with` reply of a
    version-2 epoch carries version 2 at bytes 4..6. An error reply built before the version
    is fixed carries the rejected message's version. The `Info` reply stays 1.

  The calculator, the image viewer and the isolation probe keep version 1, so their
  exchanges stay byte-identical.

### 4.2 Client rules (version 2)

- A batch is a run of one to `BATCH_MAX_TILES` blit transactions (`Begin` or `SolidBegin`
  tiles) within one frame. Every tile except the last is sent with `Commit.arg0 = 1`
  ("defer the reply"). The last is sent with `Commit.arg0 = 0`, today's value, which
  closes the batch and asks for its reply. The client then waits once (§7 B).
- Before it sends the batch's first `Begin` or `SolidBegin`, the client reads one absolute
  batch deadline D. Every `EAGAIN` retry of every message of the batch and the reply wait
  use D. No deadline is taken after the closing `Commit` (§7 B).
- The client fixes batch membership before it sends the first tile. Materiaal renders and
  hashes up to `BATCH_MAX_TILES` consecutive changed tiles into a bounded local buffer, and
  only then sends them. Collection stops at:
  - the frame's last tile, which always closes the batch;
  - a run that would be covered by `Retain`, which is sent only after the batch reply, as
    its own transaction;
  - the cap.

  No batch stays open across `step_interactive` calls.
- The client checks ordering against a "sent" cursor and keeps the "confirmed" cursor
  (`frame`, `next_tile`, `complete`, `retained_base`) unchanged until the batch reply
  arrives.
- On a positive batch reply the client applies, for every tile of the batch in order,
  exactly what a positive per-tile reply does today:
  - `committed_tiles`, `solid_tiles` and `advance`;
  - for Materiaal, the `accepted_digest` cache entry, `evidence.tiles`, `blitted`,
    `next_tile` and, on the frame's last tile, `presented`.
- On any other outcome the client applies none of these for any tile of the batch and closes
  the session, as today.

### 4.3 Receiver rules (version 2)

- **Deferred commit.** A `Commit` with `arg0 = 1` is validated and blitted exactly like
  today's `Commit`. On success the receiver adds the tile's pixel count to a batch total
  and increments a deferred-tile counter, and no reply is produced. The adapter sends
  nothing for it and keeps the pending-reply slot empty.
- **Deferred checks before the blit** (B's condition 4):
  - The checks on `arg0` run in `accept`, before `Action::Commit` issues the `CommitReady`
    token: over 1, a version-1 epoch, the frame's last tile, and the cap. A refused deferred
    `Commit` therefore never reaches the blit callback.
  - The deferred flag is set from the validated header at `accept` and travels in the
    token. `commit_with` does not derive it again.
  - The counter and the total grow only after the blit callback returned `Ok`, with checked
    arithmetic. Both reset on close and on every retire.
- **Closing commit.** A `Commit` with `arg0 = 0` and a non-zero deferred counter produces
  one positive reply. Its header names the closing tile (request, epoch, frame, tile) and
  its pixel field (bytes 44..48) carries the batch total. Both counters then reset. With a
  zero counter, the reply is today's per-tile reply.
- **Refusals inside an open batch** (deferred counter > 0):
  - a `Begin` or `SolidBegin` for a later frame is `Grid` (a batch never spans frames);
  - `Info` or `Retain` is `Busy`;
  - a deferred `Commit` on the frame's last tile is `Grid`;
  - a deferred `Commit` that would exceed the cap is `Length`;
- **`arg0` outside the batch rules:**
  - in a version-2 epoch, `Commit.arg0 > 1` gets a receiver-side `Malformed` reply, and the
    receiver retires. This is B's preferred path: it fails as fast as `Grid` and `Length`.
  - a version-1 `Commit` with `arg0 != 0` stays undecodable with no reply, as today.
- **The first error reply retires the receiver** (B's condition 6). When `reject`,
  `expire` or `commit_with` builds an error reply for the configured peer in the current
  version-2 epoch, that reply is built exactly as today for the message or tile that
  failed, and the receiver then retires (`Receiver::retire`: closed, retained backing
  invalidated, staging cleared). The existing retire paths in `clock()` stay.
- **An `accept` error without a reply never retires.** This covers a stale epoch, a
  replay, a non-peer sender and an undecodable message, which leave a version-2 receiver
  open. After an early failure the client can still send up to three trailing tiles of the
  old epoch. If they are still queued when the new epoch's receiver starts, they must not
  retire it, or a rebind loop would follow.
- **After a retire.** Later traffic of that epoch gets
  `Closed` from `accept`, and `reject` returns no reply, which is the existing suppression
  path. This gives I3. It changes nothing a conforming client can observe, because today's
  client already closes on every error and recovery always uses a fresh epoch.
- **Deadlines.** Version 1 is unchanged, and so is each tile's stage deadline
  (`begin + 200`). The receiver gives the open batch no deadline of its own (§7 D); the
  client's batch deadline is described in §7 B.

## 5. Field table (U's addition E; B review required)

Two client-supplied values change: the header version and `Commit.arg0`. No field is added
to any message.

| Field | Message | Direction | Today | Version 2 | Validation |
|---|---|---|---|---|---|
| `version`, bytes 4..6 | all (`Info` excepted) | client → compositor | must be 1 | 1 or 2 | Batch-capable receiver: the first accepted `Begin`/`SolidBegin`/`Retain` fixes the epoch's version. In a version-2 epoch a version-1 message gets a `Malformed` reply and retires the receiver. In a version-1 epoch a version-2 message is refused without a reply. Not batch-capable: anything except 1 is refused without a reply (undecodable, as today). `Info` stays 1 (§4.1). |
| `version`, bytes 4..6 | all replies | compositor → client | must be 1 | the epoch's version; `Info` reply 1 | `Reply::decode` requires the session's version (1 for `Info`). A mismatch is a protocol error and closes the session. |
| `arg0`, bytes 40..44 | `Commit` | client → compositor | must be 0 | 0 = close the batch and reply; 1 = defer the reply | Over 1 in a version-2 epoch: `Malformed` reply, then retire. Not 0 in a version-1 epoch: undecodable, no reply, as today. 1 on the frame's last tile: `Grid`. 1 beyond the cap: `Length`. All of these are decided in `accept`, before the blit (§4.3). 1 is counted only after the tile's blit succeeded. |
| pixels, bytes 44..48 | positive `Commit` reply | compositor → client | the tile's pixels | the batch's total pixels when it closes a batch | The client compares it with the sum of its own tile pixel counts; a mismatch is a protocol error and closes the session. Error replies keep 0, as today. |
| request, frame, tile, bytes 8..40 | `Commit` reply | compositor → client | the one tile in flight | a positive reply names the closing tile; an error reply names the tile that failed | The reply to a batch must carry `Commit \| REPLY`, the session's version, the session's epoch and the batch's frame. Status 0: `(request, tile)` equals the closing tile's, and the pixel field equals the batch total. Status not 0: `(request, tile)` equals that of a tile of this batch that was already sent, and the pixel field and body are zero. Exactly one reply is consumed per batch; any other reply is `Error::Protocol` and confirms no tile. `Retain` and `Info` replies keep today's exact-header binding. This is a changed binding rule, not a new field (B's condition 3). |

Every bound is a compile-time constant: `BATCH_MAX_TILES` = 4 tiles, and at most
4 × 256 = 1024 pixels in the batch total. The receiver adds a version byte, a
batch-capable flag, a deferred counter of at most 3 and a pixel total of at most 768
before the closing tile.

## 6. The cap, derived

- **Input cadence (C).** `step_interactive` already performs at most four tile
  transactions between two input passes. A batch of at most four tiles inside one call
  leaves the client's input cadence unchanged. A larger batch would move client input
  handling behind more tiles than today.
- **Ingress capacity.** A full tile is seven messages, and the shared ingress queue holds
  16. Today at most two tiles are queued (one per app, 14 messages plus control). Any cap
  of 2 or more can exceed what fits next to the other app's tile (7 × 2 + 7 > 16). Batching
  therefore relies on the existing flow control in `Session::send`: on `EAGAIN` the client
  yields, at most `budget` times per message (Materiaal: 100 000). The compositor drains at
  most 16 messages per pass, so a four-tile burst of at most 28 messages spans at least two
  passes, each with its input poll (I6). The implementation run reports the client's
  `EAGAIN` count (`send_calls - sent_messages`) as a diagnostic.
  Since ADR-QUEUE-SHARE-20261223 the client also leaves a free place for each other
  process that may send and has no message in the queue. With `init` and four other silent
  apps it can fill 11 places, so such a burst spans at least three passes.
- **Replies.** One reply per batch keeps the existing invariant of at most one outstanding
  reply per app. Neither the pending-reply slot nor the 16-slot reply queue can overflow.
- **Margin.** The cap does not enter the #589 ordering, because the client's batch
  deadline is anchored before the batch's first `Begin` (§7 B). The cap enters liveness
  instead: the whole batch must complete within 150 ticks of that anchor. The
  implementation run records the batch duration.
- **Resulting value.** `BATCH_MAX_TILES` = 4. With about 1000 client blits per full frame
  (#778), a dense frame drops from about 1000 reply waits to about 250. Whether that
  reduces `DIAG_F_WALL` is the question the measurement answers (§10). The cap does not
  change without a new design note and U's agreement.

## 7. U's additions A–E

**A. Per-tile rejection inside a batch.**
- The failing tile's error reply is built exactly as today, for that tile: the same status
  value, a header naming its request and tile, a pixel field of 0. The client's API
  returns the same `Error::Service { error, .. }` as today and closes the session, and
  Materiaal follows its existing `surface_failed` path.
- Tiles before the failing one in the batch were blitted, just as their per-tile
  predecessors are today. Tiles after it are never blitted (I3).
- The `accepted_digest` cache records none of the batch's tiles (I4), and neither do the
  other per-tile records (§4.2). After the rebind, `damage_valid` is false, the frame is
  dense and the rejected tile is sent again. The visible result equals today's.
- Evidence counters count only confirmed tiles, so after a failure they can be lower than
  today's by the unconfirmed prefix of the failed batch. That follows from their definition
  ("successfully acknowledged surface work") and is conservative.

**B. #589 ordering under batching (condition (a) restated).**
- *Why a deadline after the closing `Commit` is not enough.* The receiver stages one tile
  at a time, but under a slow or stalled compositor an earlier tile of the batch can still
  be staged while the client sends later tiles or already waits. That stage expires at its
  own `begin + 200`. A client deadline taken only after the closing `Commit` can lie later
  than that, and the client would then see the earlier tile's `Timeout` reply before its
  own Delivery error.
- *One batch deadline.*
  - `batch_start`: the client's monotonic tick, read through the existing
    `reply_deadline` before the batch's first `Begin` or `SolidBegin` is sent. The batch
    deadline is D = `batch_start + 150` (`REPLY_DEADLINE_TICKS`), once per batch.
  - Before each later tile's `Begin` or `SolidBegin`, the client reads the clock once and
    fails with `Interrupted` if D has passed. No tile of the batch is therefore started
    after D. This costs at most three clock calls per batch beside the read that fixes D.
  - During sends, every `EAGAIN` retry reads the clock with `reply_deadline(0)` and fails
    with `Interrupted` once the clock reaches D. This adds no system call number, but it
    costs one extra clock call, a kernel entry, per `EAGAIN` retry; the `EAGAIN` count
    reported in §10 therefore also counts these calls. The poll budget stays the second
    bound.
  - The `published` flag that selects the `delivery` value is batch-scoped: once any message
    of the batch has been sent, a later failure reports `Enqueued`, because earlier tiles of
    the batch may already have been blitted. `NotEnqueued` is reported only when no message
    of the batch was sent. Materiaal does not branch on `NotEnqueued` today.
  - The reply wait uses `wait_receive(receive, D)`, followed by one final receive as today.
  - Batching requires the ABI 1.10 deadline (§4.1).
- *Compositor times* (unchanged): `begin_i` is the pass time at which tile i's `Begin` or
  `SolidBegin` was accepted, and its stage expires at `begin_i + 200`. `start` is the pass
  time at which the batch reply is created, and the reply is dropped as undeliverable at
  `now - start > 200`.
- *Ordering.* Every message of the batch is sent after `batch_start`. A pass reads its time
  before it drains, so `begin_i ≥ batch_start - skew` and `start ≥ batch_start - skew`,
  where `skew` is today's pass skew. Hence, for every tile i,
  D = `batch_start + 150` ≤ `begin_i + 150 + skew` < `begin_i + 200` while `skew` < 50, and
  likewise D < `start + 200`. The client's Delivery error comes first for any cap, under
  the pass-skew bound alone. Today's per-tile form also needs a Begin-to-wait gap below 50
  ticks; the batch form does not, because D is anchored before the first `Begin`. The
  150/200/200 values are unchanged. Only the client's anchor moves, from the start of each
  wait to the start of each batch.
- *Cost: liveness.* The whole batch, at most 28 messages and one reply, must complete
  within 150 ticks of `batch_start`, where today each tile gets 150 ticks from its own wait.
  A live compositor that is slower than that ends the session with a Delivery error that
  today's protocol would not raise. Therefore:
  - the implementation PR records the maximum batch duration, from `batch_start` to the
    reply, in its native runs;
  - zero spurious Delivery errors is a validity condition of B3 and of the measurement
    (§10);
  - if the batch duration approaches 150 ticks, the cap is lowered through a new design
    note. The deadline is not raised.

  For scale: #778 measured about 1000 client blits in a 491.4 ms frame, about 0.5 ms per
  blit transaction including its reply wait, so a four-tile batch is expected to take a
  few milliseconds. The implementation PR states the monotonic tick length of the measured
  profile, so the 150-tick bound can be compared in the same unit.
- *Stalled compositor*:
  - If the batch fits in the queue, the client waits until D and fails with
    `Interrupted { delivery: Enqueued }` after one final receive.
  - If the queue fills, the send loop yields on `EAGAIN` and fails with `Interrupted` at D,
    or earlier when the poll budget runs out.
  - In both cases the client's Delivery error is first: no reply exists before the
    closing `Commit` is processed, and every stage the compositor holds expires at
    `begin_i + 200` > D.
  - InputLost follows the existing Materiaal path unchanged (B5).

**C. Input during a batch.**
- On the compositor, I6 holds by construction. A batch is a sequence of ordinary messages
  that the existing pass processes at most 16 at a time, after that pass's input poll.
  Nothing waits for a batch to end.
- On the client, a batch never exceeds the four transactions that `step_interactive`
  already performs without an input pass.
- The measurement adds U's secondary outcome: host `last_input_to_verified_app_image_s`
  for the editor and reopened phases. A regression above its MDD (0.03 s, as in #778)
  blocks the change, even if `DIAG_F_WALL` improves.

**D. Bounded state and failure.**
- Bounds are listed in §5 and §6. No buffer grows on either side.
- A client that stops **inside a tile** leaves a stage. It expires at `begin + 200` through
  the existing `expire()` call in every pass and yields today's `Timeout` reply for that
  tile. The version-2 receiver then retires, and the open batch is dropped with it.
- Whenever a version-2 receiver retires, after an error reply from `reject`, `expire` or
  `commit_with` or through `clock()`, `TrackedReceiver` clears `staged` and
  `frame_started`. `has_pending` is then false and the compositor can idle, as after
  today's `Timeout` or error commit. An `accept` error without a reply leaves the receiver
  open and both flags unchanged, as today (§4.3).
- A client that **crashes** goes through the existing retire and rebind path. The next
  epoch gets a new receiver with empty batch state, so the next frame starts clean.
- A client that stops **between tiles** of an open batch, while still alive, leaves only
  the two bounded counters. This is today's partial-frame state: `has_pending` stays true
  until the frame completes, exactly as for a client that stops between per-tile
  transactions today. No receiver-side deadline is added for the open batch. One would end
  a slow but live client that today's protocol keeps, which bound 3 excludes. The client's
  batch deadline (§7 B) bounds only the client's own wait and ends only the client's own
  session.

  R asks U to confirm this choice. A conforming client never leaves a batch open across
  `step_interactive` calls (§4.2).
- An unknown or mismatched version is refused (I8, §4.1).

**E. Trust boundary.** §5 lists every changed field with its direction and validation. The
changed client-supplied values are the header version and `Commit.arg0`, so B's review of
§5 is a precondition for the implementation PR.

## 8. Negative tests (at least one per addition)

| ID | Addition | Test | Where |
|---|---|---|---|
| A1 | A | A batch of three where the transport answers tile 2 with an error reply (`Pixels`) naming tile 2: the result is `Error::Service { error: Pixels, .. }`, the session is closed, and `committed_tiles`, `frame` and `next_tile` are unchanged for all three tiles. | `ui/surface-protocol/tests/client.rs` |
| A2 | A | Receiver: tile 2 of a batch fails validation; the error reply names tile 2; a later valid tile 3 gets no reply and the blit callback count stays 1. | `ui/surface-protocol/tests/protocol.rs` |
| A3 | A | Materiaal, batched `step_interactive` with the middle tile rejected: no digest-cache entry is written for the batch; after the rebind the tile is repainted; the presented frame equals that of a version-1 run with the same rejection. | `sdk/examples/materiaal/tests/retained_digest.rs` |
| B1 | B | Batched session with a transport that accepts every send, never replies and advances its clock during the sends: the wait uses D = `batch_start + 150`, not a deadline taken after the closing `Commit`, and ends with `Interrupted { delivery: Enqueued }` after one final receive, with no earlier error. | `ui/surface-protocol/src/client.rs` (with the existing silent-transport tests) |
| B2 | B | Same, but the transport returns `EAGAIN` after N sends while its clock advances: `Interrupted` once the clock reaches D, before the poll budget is used up and before any reply. | `ui/surface-protocol/src/client.rs` |
| B2a | B | The clock passes D between two tiles of a batch while no send returns `EAGAIN`: the result is `Interrupted { delivery: Enqueued }`, and no later tile's `Begin` or `SolidBegin` is sent (the transport's send count stops at the earlier tile's `Commit`). | `ui/surface-protocol/src/client.rs` |
| B2b | B | The `published` flag is batch-scoped (B's condition 5):<br>• `EAGAIN` from the batch's very first send until D gives `Interrupted { delivery: NotEnqueued }`.<br>• A kernel send error on tile 2's `Begin`, after tile 1 was sent, gives `Enqueued`. | `ui/surface-protocol/src/client.rs` |
| B3 | B | Native s1 and s2 window-session runs with batching, including the library, read-only and cold legs: no spurious Delivery error (`raw_qemu_exit` 33, `passed=true`), frame hashes unchanged from version 1, and the maximum batch duration is recorded. This repeats #589's acceptance. | `native-window-session.yml` |
| B4 | B | Transport without deadlines (`reply_deadline` returns `None`): `enable_batched` returns `Configuration` and the session stays per-tile. | `ui/surface-protocol/src/client.rs` |
| B5 | B | Materiaal in a batched session with a surface that never answers: the existing InputLost outcome, as in the version-1 case. | `sdk/examples/materiaal/tests/chain.rs`, next to `silent_surface_reply_deadline` |
| C1 | C | Native window-session runs with batching, over the same legs as B3: the existing keyboard and pointer checks pass unchanged while Materiaal repaints densely. No host model of the compositor pass exists today, so the pass-level property (I6) rests on the unchanged loop code, C1 and C2; the implementation PR adds no such model. | `native-window-session.yml` |
| C2 | C | Measurement: secondary outcome above its MDD blocks the change (§10). | preregistration |
| D1 | D | Receiver refusals:<br>• `arg0 = 2` in a version-2 epoch: a `Malformed` reply, then retire.<br>• `arg0 != 0` in a version-1 epoch: no reply.<br>• Deferred `Commit` on the frame's last tile: `Grid`.<br>• A deferred `Commit` while three tiles are already deferred: `Length`.<br>• `Retain` and `Info` in an open batch: `Busy`.<br>• `Begin` of a later frame in an open batch: `Grid`.<br>For every refused deferred `Commit`, the blit callback count is unchanged. | `ui/surface-protocol/tests/protocol.rs` |
| D2 | D | Client stops inside a tile of a batch: `expire` at `begin + 200` yields `Timeout` for that tile, the receiver is retired and `TrackedReceiver::has_pending` is false. | `ui/surface-protocol/tests/protocol.rs`, `sdk/examples/window-session/tests/idle.rs` |
| D3 | D | Version cases:<br>• Version 3 to a batch-capable receiver, and version 2 to a receiver that is not batch-capable: no reply (`reject` returns `None`), and the receiver stays open.<br>• Version 1 in a version-2 epoch: a `Malformed` reply in version 2, then retire.<br>• Version 2 in a version-1 epoch at a batch-capable receiver: no reply, and the receiver stays open.<br>• A message refused for its peer, epoch, replay or position does not fix the version.<br>• `enable_batched` after the first paint: `Configuration`.<br>The legacy adapter tests in `sdk/examples/compositor/tests/adapter.rs` pass unmodified. | `ui/surface-protocol/tests/protocol.rs`, `ui/surface-protocol/tests/client.rs` |
| D4 | D | Version-2 receiver retired after an `accept` error that produced a reply (through `reject`) inside an open batch: `TrackedReceiver::has_pending` is false and `completed_frame` is `None`. | `sdk/examples/window-session/tests/idle.rs` |
| D5 | D | After a rebind, old-epoch batch messages that reach the new version-2 receiver produce no reply, leave it open, do not fix its version and do not change `has_pending`. | `ui/surface-protocol/tests/protocol.rs`, `sdk/examples/window-session/tests/idle.rs` |
| D6 | D | In a version-2 epoch every reply builder (positive, `reject`, `expire`, `commit_with`) writes version 2 at bytes 4..6. An error reply built before the version is fixed carries the rejected message's version. | `ui/surface-protocol/tests/protocol.rs` |
| E1 | E | Every row of §5 has a test that feeds the out-of-range value and expects the stated outcome: on the receiver D1, D3, D6 and A2; on the client E2, B2a and B2b. B reviews the trust-boundary rows at the implementation PR's exact head. | review + the tests above |
| E2 | E | Client binding (B's condition 3). Each case asserts that the session is closed and that `committed_tiles`, `frame` and `next_tile` are unchanged:<br>• (a) a positive reply that names a tile which does not close the batch;<br>• (b) an error reply that names a request outside the batch, such as the previous batch's closing request or a request beyond the last one sent;<br>• (c) a positive closing reply with a pixel total off by ±1;<br>• (d) a version-1 reply in a version-2 session, and the reverse;<br>• (e) a reply with the right request and tile but the wrong frame or epoch. | `ui/surface-protocol/tests/client.rs` |

All existing version-1 tests stay unchanged and must pass unmodified. They include the
calculator, image-viewer and legacy compositor adapter tests.

## 9. Affected files and gates (implementation PR, not this one)

- **Changed:**
  - `ui/surface-protocol/src/lib.rs`: version handling, batch state, reply version.
  - `ui/surface-protocol/src/client.rs`: `enable_batched`, deferred sends, batch reply
    binding.
  - `ui/surface-protocol/tests/{protocol,client}.rs`.
  - `sdk/examples/window-session/src/{surface,main}.rs`: batch-capable receivers; no reply
    for a deferred commit; `TrackedReceiver` clears its pending flags on every retire.
  - `sdk/examples/materiaal/src/{lib,main}.rs`: batch collector in `step_interactive`;
    opt-in under word 656 and again in `rebind_presentation`.
  - Materiaal and window-session tests. The host test transports behind A1, A3 and D3
    (`ui/surface-protocol/tests/client.rs`,
    `sdk/examples/materiaal/tests/retained_digest.rs`) gain a deterministic clock through a
    `reply_deadline` override, as `sdk/examples/materiaal/tests/chain.rs` and the in-file
    `client.rs` tests already have. Without it, `enable_batched` returns `Configuration`
    there (B4).
- **Unchanged:** `sdk/examples/compositor` (legacy desktop, version 1),
  `sdk/examples/calculator`, `sdk/examples/image-viewer`,
  `sdk/examples/window-session/src/probe.rs` and the diagnostic one-tile `step`.
- **Gates:**
  - `ci.yml#host-quality` and `ci.yml#qemu-smoke`;
  - `native-window-session.yml`, the profile that changes;
  - `materiaal-probe` (legacy desktop profile; must stay byte-identical on version 1).

## 10. Order and measurement plan (bound 4 with C)

1. This design PR: U reviews it, and B reviews §5.
2. Implementation PR with the §8 tests and the §9 gates, R as single writer.
3. A preregistration PR, frozen before any run, in the form of #774:
   - **Arms.** "before" is the implementation PR's merge base and "after" its head. Both
     use the same diag-tick probe as #774, adapted only where the client blit counter
     moves, and the adaptation is reviewed by U before freezing. Both use one toolchain.
   - **Conditions.** Local KVM, `-smp 1`, an exclusive QEMU, K informed of the slot.
     Three runs per arm in a frozen interleaved order.
   - **Primary outcome.** `DIAG_F_WALL` per full frame, MDD 24 ms.
   - **Blocking secondary outcome (C).** Host `last_input_to_verified_app_image_s` for the
     editor and reopened phases, MDD 0.03 s.
   - **Validity.** Raw exit 33 and every functional check passed in every run, zero
     spurious Delivery errors, and batching engaged in the "after" arm: the number of
     replies per dense frame is at most the frame's tile count divided by four, rounded up,
     plus its `Retain` transactions.
   - **Reported only.**
     - The `EAGAIN` count of Materiaal and of the calculator. A batching Materiaal can fill
       the shared ingress queue, so this is B's note N1.
     - The maximum batch duration from `batch_start` to the reply (§7 B).
4. Run and results PR. A result is a diagnostic until U02 is measured on the physical
   profile (ADR-R02-L1-BUDGETS-20261127). L2 (K) follows L1. K is not asked to act now.

## 11. Limits and open points

- **For U:**
  - Confirm the no-new-deadline choice on the receiver for a live client that stops
    between tiles (§7 D).
  - Confirm that bound 3 holds when the client's 150-tick deadline is anchored at the
    batch start instead of at each wait start (§7 B). The values 150/200/200 are unchanged.
  - Consumers of a retired version-2 receiver whose leaf is still live:
    - `finish_unlock` reads `completed_frame`, which is `None` for a closed receiver: the
      same as today's partial frame, so unlock waits for the rebind as today.
    - `has_pending` becomes false, because `TrackedReceiver` clears its flags on every
      retire (§7 D), so the compositor can idle.
    - The retirement mask is written only in the `flush_reply` failure path, not on a
      receiver-internal retire. The endpoint stays open until the existing rebind or crash
      path. Later traffic of that epoch is drained and gets no reply.
- **For B:** GO on §5 at `22981fb4` with seven binding conditions ([#789 issuecomment-7378966220](https://github.com/BaryonOS/BaryonOS/pull/789#issuecomment-7378966220)), written into
  §4.1, §4.3, §5, §7 D and §8. B's note N2 (opt-in without discovery: a mismatched
  compositor yields a visible Delivery error at D) is accepted as designed. B reviews the
  trust-boundary rows again at the implementation PR's exact head.
- **Not covered:**
  - The legacy desktop profile does not batch.
  - Retained `Retain` runs are not batched together with blits.
  - No change to the kernel, the scheduler (L2) or compositor per-tile work (L4).
- **Assumption to re-measure:** every batch completes within 150 ticks of its
  `batch_start` on the measured profile (§7 B, liveness). It is checked natively in B3 and
  reported in the measurement; it is not assumed proven. The ordering itself needs only
  today's pass-skew bound.

Refs #667, #774, #778, #589, #530
