# U04 native accessibility broker — design

**Status:** design proposal for review; no code, capability kind, syscall or IPC
endpoint exists. Authority: ADR-U-OWNER-20261127 (U04 GO for a native accessibility
broker; design before code, reviewed under the Security Floor). Tracking: #630.
Owner: Specialist U. Required reviews: B (capability boundary, Security Floor), K
(capability kind and kernel interface), H (audio broker client and braille HID), A
(trusted permission dialog). Nothing in this document is implemented or tested.

## 1. Scope

The broker is one semantic interface and one event channel through which assistive
technology (AT) reads the user interface and acts on it: a screen reader with offline
text-to-speech (TTS), refreshable braille, and later focus tracking for magnification.
It applies the owner decision of 27 November 2026:

- reuse of the existing semantic trees, with no separate accessibility
  implementation per application;
- privacy and capability isolation: AT receives only explicitly authorised access, as
  a capability;
- maintained offline components; audio dependencies agreed with H;
- braille in the architecture from the start;
- every existing accessibility acceptance condition stays in force, and real human
  evidence remains required.

Out of scope for this design: a concrete TTS engine or braille table choice (section
10 gives selection criteria), third-party AT (section 8.4), magnifier rendering, and
any U04 acceptance claim.

## 2. Current state (main `e1b5d2ef`)

| Component | What exists | Gap for the broker |
|---|---|---|
| `ui/native/src/render.rs` | `Frame::semantics` fills a bounded slice of `SemanticNode` (id, parent, role, label, value, bounds, focused, enabled, actions, read_only, selection, progress); `MAX_SEMANTIC_NODES` bound | `SemanticId` is a Materiaal-specific enum; `Role` has eight values (Window, Heading, List, Button, ListItem, TextEditor, Status, Dialog); no states beyond focused/enabled/read-only, no relations, no live-region politeness, no sensitive-value marking |
| `ui/native/src/controller.rs`, `sdk/examples/materiaal` | `semantic_snapshot` returns the tree with a controller generation; `activate_semantic` and `set_semantic_value` revalidate node, action bit, enabled state and generation | The tree is app-local: "This does not publish the tree to another process or authorize access" |
| `sdk/examples/image-viewer` | `Semantics` struct (state, status, image size, zoom, focus) | Not a tree; no ids or actions |
| calculator, compositor, window-session examples | no semantic output found | Must adopt the shared model |
| `ui/surface-protocol` (SUR1) | frozen app-to-compositor pixel protocol (`verification/freeze.json`); messages ≤ 256 bytes; six operations | Frozen: semantics cannot be added as a SUR1 operation without unfreezing |
| `crates/ui-core/src/routing.rs` | `InputRouter`, `FocusOwner`, `FocusToken`: compositor-owned focus bookkeeping, explicitly "not an authority or a kernel boundary" | The trusted caller resolves focus identity to a surface; the broker must take focus from the same source |
| `crates/capability-core` | device classes DISPLAY, INPUT, POWER; session switch and unlock epochs | No accessibility right |
| Audio | ADR-H-AUDIO-HW-OWNER-20261127 B1: manifest-only, non-delegable AUDIO capability held only by the ring-3 audio broker; apps use IPC. No audio broker on main yet | The broker and TTS are IPC clients only |

"Reuse" therefore means: the existing `SemanticNode` fields, the generation-bound
action revalidation and the compositor's focus authority are the base. The Materiaal
enum ids, the eight-role set and the app-local scope are not sufficient and are
generalised below. Every application that draws a surface must produce the shared
tree; this replaces, not duplicates, the per-app structures.

## 3. Security invariants

These hold before any interface detail and are the review target.

- **INV-1 Read is disclosure.** Reading the tree discloses on-screen text of every
  window in the session. Read access is a capability (`ASSIST-READ`), never implied by
  installation, process identity or a payload claim.
- **INV-2 Act is synthetic input.** Performing a semantic action is equivalent to user
  input. It is a separate capability (`ASSIST-ACT`); holding `ASSIST-READ` never
  grants it.
- **INV-3 Manifest-only and non-delegable.** Both rights are granted only by the root
  manifest to named first-party broker images, cannot be transferred, duplicated into
  another process or minted at run time (the pattern of B1 for AUDIO).
- **INV-4 Session-scoped.** A grant covers exactly one session and its unlock epoch.
  It is revoked on lock, user switch and session end; a stale epoch is refused, not
  ignored.
- **INV-5 Generation-bound actions.** An action names a surface, an opaque node id and
  the snapshot generation it was read from. The owning application revalidates it
  through the existing `activate_semantic` / `set_semantic_value` path and only for
  actions the node advertises. The broker never writes pixels, keys or pointer events.
- **INV-6 Applications publish only themselves.** An application's semantic channel is
  bound to its own surface. Node ids are opaque within that surface; a tree cannot
  name, overlay or describe another surface or the system border.
- **INV-7 Secrets never enter the tree.** Password, PIN, recovery-key and similar
  fields publish role and state; never their value, characters, length or echo. A
  `secure-text-field` must carry the `sensitive` state, otherwise the tree is refused.
  The length-free `has-content` state tells AT that a sensitive field holds input;
  it is refused on a node without `sensitive`. A sensitive field advertises no
  `set-value` to AT until the S3 provenance rules exist (fail closed, B on #812).
- **INV-8 No network, no persistence, no logs.** The broker, TTS and braille
  components hold no network capability, write no tree or spoken text to storage, and
  emit no content into the system journal. Counters and error classes without content
  are allowed.
- **INV-9 Bounded resources.** Node count, label length, message size, queue depth and
  per-surface update rate have fixed limits; exceeding one is a refusal or a
  coalesce, never unbounded growth or a blocked UI thread.

## 4. Architecture

```
 app (surface owner)            window session (trusted)          broker (ring 3)            outputs
 ───────────────────            ────────────────────────          ───────────────            ───────
 Frame::semantics  ──SEM1──▶  per-surface tree store       ──▶  session view (ASSIST-READ) ─▶ TTS ──IPC──▶ audio broker (H, AUDIO)
 activate/set_value ◀─SEM1──   focus/z-order from           ◀──  action request (ASSIST-ACT) ─▶ braille line ──▶ HID driver (H02)
                               InputRouter; shell nodes          presentation                ─▶ focus rect (magnifier, later)
```

- **Application:** produces its bounded tree from its own state, as today, and sends
  it on a SEM1 channel (section 6) bound to its surface. It holds no accessibility
  capability. It executes actions only after its own revalidation (INV-5).
- **Window session / compositor:** already trusted for surface assignment and focus.
  It validates SEM1 messages against the sender's kernel identity and surface, stores
  the latest complete tree per surface, adds shell nodes (taskbar, start, notifications,
  window frames) and composes the session view in z-order with the focus from
  `InputRouter`. It forwards an action to the owning surface only if the request
  carries a valid `ASSIST-ACT` grant for the current session epoch.
- **Broker:** a first-party ring-3 service holding `ASSIST-READ` and `ASSIST-ACT` for
  one session. It turns tree changes into events (section 7), keeps the review cursor,
  verbosity and rate settings, and drives the outputs. Screen-reader commands arrive as
  a dedicated keyboard layer that the compositor routes while the screen reader is on.
  The layer is not a key logger (B, C3 on #812):
  - only keys pressed with the screen-reader modifier, and the explicit pass-through
    command, reach the broker;
  - every other key goes straight to the focused surface;
  - while a `secure-text-field` has focus, no character key reaches the broker at all.
    Echo of typed characters comes only from `ValueChanged`, which carries no value for
    `sensitive` nodes (INV-7).
- **Outputs:** TTS and braille run inside the broker's trust domain (same image or a
  first-party child with no extra rights). Audio leaves only through H's audio broker
  IPC.

The broker is not an aggregator of its own: the compositor already owns surface
identity and focus, so composing the session view there avoids a second source of
truth for "what is on screen".

## 5. Semantic model

### 5.1 Node

The SEM1 node generalises `SemanticNode`:

| Field | Type | Notes |
|---|---|---|
| `id` | u32, opaque, non-zero, unique per surface and generation | replaces `SemanticId`; the app maps its own enum to ids |
| `parent` | u32 or 0 | 0 only for the surface root; acyclic, parent precedes child |
| `role` | u8 (table 5.2) | unknown values refused |
| `states` | u32 bit set | focused, enabled, read-only, selected, checked, mixed, expanded, collapsed, pressed, busy, invalid, required, modal, sensitive, has-content (only with sensitive) |
| `actions` | u8 bit set | activate, set-value, increment, decrement, expand, collapse, scroll-into-view |
| `label` | UTF-8, ≤ 256 bytes | accessible name |
| `description` | UTF-8, ≤ 256 bytes, optional | |
| `value` | UTF-8, ≤ 1024 bytes, optional | omitted when `sensitive` (INV-7) |
| `bounds` | surface-local rectangle | must lie inside the surface; a rectangle outside it or one that overflows is refused, never clamped |
| `selection` | (u32, u32), optional | byte offsets into `value`, on UTF-8 character boundaries; refused without a value |
| `range` | (current, min, max), optional | replaces `progress` |
| `live` | off / polite / assertive | for status messages |
| `relations` | labelled-by, described-by, controls: ids in the same surface | dangling ids refused |
| `level`, `position` | heading level; (index, set size) for list items | |

Initial limits (to be confirmed against real screens): 512 nodes per surface,
1024 bytes of value text per node, 256 KiB of text per surface snapshot. A document
longer than the value limit is exposed through a document role with a bounded window
around the caret; the full-text reading interface is a later extension.

### 5.2 Roles and acceptance trace

Roles follow Core-AAM-like mappings (matrix row 26). The first set covers every
existing first-party screen; additions need a role-table change, not app-specific
code.

| Group | Roles | Matrix rows |
|---|---|---|
| Structure | window, dialog, alert-dialog, region, group, toolbar, menu-bar, heading, separator | 26, 102 |
| Controls | button, toggle-button, check-box, radio, switch, link, menu-item, tab, slider, spin-button | 26 |
| Text | text, text-field, secure-text-field, text-editor, document | 26, 104 (secure field) |
| Collections | list, list-item, tree, tree-item, grid, row, cell, tab-list | 26 |
| Status | status, alert, progress-bar, log, timer | 26 (status messages) |

The existing eight roles map one to one (TextEditor to text-editor; Status to status;
List/ListItem, Button, Heading, Dialog, Window unchanged).

## 6. SEM1 transport

SUR1 is frozen, so semantics use a separate channel with its own tag (`SEM1`),
version, and the SUR1 binding rules: the adapter checks the real kernel sender, the
surface epoch and zero transferred capabilities before decoding; a payload proves no
identity.

- **Messages:** 48-byte header (tag, version, opcode, request id, surface epoch,
  controller generation, two u32 arguments) and at most 208 body bytes, as SUR1, so
  existing receive buffers and limits apply.
- **Snapshot:** `BEGIN(generation, byte_count)`, ordered `CHUNK`s with
  exact offsets, `COMMIT`. The compositor makes the new tree visible only after a
  complete, validated commit; a newer generation replaces an unfinished one. It
  decodes into scratch memory and swaps the stored tree only after the decode
  succeeds, so a refused commit leaves the previous tree untouched (N-A2; B, n2).
- **Delta:** `UPDATE(generation, base_generation)` with changed nodes and removed ids,
  accepted only on top of the committed base; otherwise the compositor requests a full
  snapshot.
- **Announcement:** `ANNOUNCE(generation, politeness, text)` for status messages not
  tied to a node (for example "Opgeslagen"); text-only, ≤ 256 bytes, rate-limited.
- **Action (compositor to app):** `ACT(generation, node id, action, value)` on the
  app's reply channel; the app answers with the existing controller result class.
- **Validation:** all fields checked before storing (section 5 limits, acyclic tree,
  unique ids, valid UTF-8, relations in range, bounds inside the surface); a malformed
  message is refused with an error class and never partially applied.
- **Update rate:** at most one committed snapshot or delta per presented frame per
  surface; extra updates coalesce to the latest.

**As built, between the compositor and the broker**
(`sdk/examples/window-session/src/view.rs`): only a snapshot of the shell, and the broker
asks for each piece. A request with generation, offset and length zero asks for a new
snapshot; the first answer names all three. Each answer carries its generation, offset
and the whole length in the header, so there is no separate `BEGIN` or `COMMIT`: the
broker decodes after the last piece. The compositor holds one snapshot of at most 16 KiB,
erases it after the last piece and as soon as the lock or a sign-in page shows, and sends an answer once without waiting.
At every request it asks `0xD5 assist_of` about the sender that the kernel names. It
answers only a sender with `ASSIST_READ` in an active session, and later pieces only in
the same session with the same unlock and switch epochs. Every other request gets no
answer. A shell that shows the lock, a list of users, a request for authentication, the setup or
the recovery key has no snapshot. The compositor has one endpoint on which only the
broker sends. It reads one message there in each turn, after those of the services, so at most
one new snapshot. A broker that asks without end cannot fill the queue of the services. It
costs one snapshot in each turn and keeps the compositor awake. In the product, trees of applications, deltas, announcements and actions are not built; for the TEST build see below.

**Between an application and the compositor** the messages exist as a library
(`crates/ui-core/src/semantics/wire.rs`), with the compositor's rules for them. Only a TEST build
uses them: with `BARYON_OS_APP_TREES=1`, Sheets sends the tree of its window and the compositor keeps it
(`sdk/examples/window-session/src/app_tree.rs`). In the product nothing sends
or takes them. The rules follow the Builder's verdict on #1309 (1 January 2027)
and replace the list above where they differ:

- The compositor keeps one tree, of the window with the keyboard focus, and not one for each
  surface. A review of another window needs its focus first, and a live message of a window
  behind is not announced; it has to come as a notification.
- There is one buffer of 64 KiB. A new tree erases the one before, and a tree that breaks a rule
  leaves none, so N-A2 no longer keeps the previous tree here. The limit stays 512 nodes, and the
  check needs no room for the nodes.
- Every piece names its epoch, generation, offset and the whole length, so there is no separate
  `BEGIN` or `COMMIT`. Every piece gets one answer. A tree may begin 50 ms after the last piece
  of the tree before, also when that one was refused or never finished. Another window, or the
  same one back in front, does not wait.
- Another window, process or size, a lock, and a page that no reader may see erase the tree, also
  one that is on its way.
- An application sends by itself, after it drew a change and when it gets the focus. No answer
  says whether somebody reads: applications must not learn who uses assistive technology.
- A piece that comes before the answer to the last message of that application gets no answer and
  ends the tree. The answer to a piece goes after the next picture, so at most one piece of each
  application counts in a turn, after input and drawing.
- When a window becomes the active one, the 16 messages that fit in the queue may be older. Until
  they are out, or the queue was empty, a piece must come again after 50 ms.
- An application whose tree was erased hears at least once that the keyboard was elsewhere, also
  when its window is back before it asks. It then sends again.
- The check refuses a secret field that contradicts itself. It cannot see that an application
  describes a secret as ordinary text; for applications that stays a rule to follow.

`tools/run_table_editor.py --smoke --trees` compares the tree in the compositor with the one that the host
makes of the same window, and lets Sheets send a part, a bad tree and a flood while another window
gets a key. It also fails when a picture comes before the erasure, or a message is not counted.

In the same TEST build of the sign-in profile the reader gets that tree, on the two endpoints that
it has for the shell:

- A question names nothing, or the window, number and offset of the piece that it wants. The
  compositor keeps no copy and no state for the reader: each answer is one piece of the tree that
  it has now, with its window and number. Any other number, no active window and no tree all give
  the same empty answer. On a page that no reader may see there is no answer at all.
- The right and the open session are asked of the kernel for every piece, as for the shell.
- Another window, size or process gives another number, and so does a whole tree with other bytes. An
  equal tree of the same window keeps its number. A reading that was cut short may start again with the same number.
- When the reader has used a tree it says which number it has, and sleeps. It gets one empty message
  when there is something else, and then asks again ([how](U04-S3-CHANGES.md)). Without one it says so
  again after 10 seconds.
- A tree of which no next piece comes for a second is over, as a refused one is.
- The reader erases what it has when a number, window or length changes, and at each new reading.
- At a lock the compositor erases the tree before anything else of that message. The screen then
  has no active window, and the kernel ends the reader.

`tools/run_window_sign_in.py --trees --case reader-window` shows on the installed disk that the
reader has the same bytes as the compositor; that a lock halfway a tree leaves no text of it in the
writable pages of any process but the application, no digest and no reader; that a new process in the
same window gives a new number; that the reader asks nothing for half a minute in which nothing
changes; and that a reader that asks without waiting stops neither the keys
nor the next tree.

Before the product: [the measurements and the room in the compositor](U04-S3-MEMORY.md), the setting of section 8.2,
without which the reader gets no tree of an application, and the same wake for the view of the shell.

## 7. Event channel

The reader derives events by comparing the tree it holds with the next one; applications do
not emit them. The compositor names the window and its number, so an application cannot fake
focus between windows or misrepresent another surface. The compositor sends one wake without
content for each question of the reader ([U04-S3-CHANGES](U04-S3-CHANGES.md);
built for the window of an application, in the TEST build only).

| Event | Trigger | Coalescing |
|---|---|---|
| `FocusChanged(surface, node)` | `InputRouter` focus or node `focused` state | latest wins; flushes queued speech |
| `ValueChanged(node)` | label, value or selection change | latest per node |
| `StateChanged(node, bits)` | state bit change | merged per node |
| `StructureChanged(surface, generation)` | nodes added, removed or moved to another parent | latest per surface |
| `Announcement(politeness, text)` | `ANNOUNCE` or `live` node change | assertive interrupts polite; polite queues, bounded |
| `WindowChanged(surface)` | window opened, closed, activated | latest wins |

There is no queue of events and no `Resync`: every wake means "read again", and a slow reader
gets the latest state. Two rules:

- An event about a secret field never says more than that it is one.
- A `live` message stays on the screen until the person goes on or it is replaced. One that
  came and went between two readings is lost.

**Latency.** Screen-reader speech uses the R02-L1 feedback class: p95 ≤ 100 ms from the
semantic event to the first audible sample (U's client requirement on #564,
issuecomment-7219663903). Proposed allocation, to be frozen per profile under
ADR-R02-L1-BUDGETS-20261127 rule 1 before any measurement: compositor event ≤ 5 ms,
broker formatting ≤ 5 ms, TTS first PCM frame ≤ 30 ms, audio broker buffer ≤ 30 ms, and
a 30 ms reserve for scheduling, the device-queue-to-DMA-read interval (typically one to
two device periods) and codec and DAC output latency, each a separate item R freezes per
profile (H on #812). The audio
broker buffer delay is measured from the audio broker's acceptance of the stream's
first PCM frame to that frame's submission to the device queue; the audio broker
reports it so the split is measurable. Only a physical input-to-audible measurement
is product evidence.

## 8. Capabilities and authority

### 8.1 Rights

| Right | Holder | Grants | Never grants |
|---|---|---|---|
| `ASSIST-READ` | first-party broker image named in the root manifest | the session view and events for one session epoch | other sessions, pre-login data after UNLOCK, secret values, pixel access |
| `ASSIST-ACT` | same | `ACT` requests for advertised actions on current-generation nodes | raw key, pointer or text injection; actions on trusted surfaces outside 8.3 |

Both are manifest-only and non-delegable (INV-3). K's answer to Q1 (#812,
issuecomment-7384423311), co-decided by B (issuecomment-7385509067):
- two new capability objects, one per right, each with its own right bit, on the
  manifest-only, non-delegable console-source pattern; not rights on the session
  object, because the session is a kernel record rather than a handle-held object and
  widening its observe right would give disclosure power to its existing holders;
- session scope comes from binding the broker process to its session and checking on
  every use that the session is Active with unchanged unlock and switch epochs;
- for `ACT`, the compositor verifies the sender through a read-only kernel query.

B's binding terms (C1), to be carried into the ADR:
- **Fixed binding.** The kernel sets the broker's session binding at creation, from
  the manifest. One broker instance holds the objects for one session; the binding can
  never be re-pointed at another session. The objects are never `DERIVE`, `TRANSFER`
  or `REVOKE` targets and are not rights on the session object.
- **READ is checked like ACT.** The window session serves the session view and event
  subscriptions only after the same read-only query shows `ASSIST-READ`, session state
  `Active` and an unchanged `unlock_epoch`/`switch_epoch` pair. It re-checks on every
  request and drops the subscription on any epoch change. A payload claim never counts.
- **Explicit pre-login grant.** The pre-login grant of section 9 is named in the ADR:
  either a binding to the pre-login (greeter/lock) session record or a separate
  object. Its view contains only the trusted pre-login surfaces, it ends at UNLOCK
  (N-A11), and it never covers the user session behind a lock screen.
- **ADR first.** K and B co-sign the ADR before any S3 kernel code; the right bit
  (`1<<21`) is reserved there, not before. ADR-U-OWNER-20261127 already authorises the
  broker under the Security Floor; third-party AT (8.4) keeps its own owner decision.

### 8.2 User control

The screen reader and braille are off by default (matrix rows 29 and 96) and are
switched on by the user with a shortcut, in settings, at first boot and on the
sign-in screen. Switching them on activates the existing first-party broker for the
session; it does not install or authorise a new component. The setting is per user
and isolated between users (matrix row 104).

### 8.3 Trusted surfaces

Trusted surfaces (sign-in, lock, Ctrl+Alt+Delete, the A03 trusted permission dialog,
S09 consent dialogs) are drawn by system services, not applications.

- They publish SEM1 trees like any surface, so a screen-reader or braille user can
  complete them; secret fields use `secure-text-field` (INV-7).
- Only the first-party broker may act on them. A future third-party AT never receives
  `ASSIST-ACT` for a trusted surface; consent decisions stay with the user.
- **Input provenance (B, C2a).** A screen-reader decision must be as strong as a key
  press, never the broker's own decision: `ASSIST-ACT` alone cannot approve an A03
  permission prompt or an S09 consent dialog. The window session forwards a
  non-navigation action (activate, set-value, increment, decrement, expand, collapse)
  to a trusted surface only with a provenance token. The window session issues that
  token itself, for a physical input event it received and routed to the AT layer.
  The token is single-use, short-lived, and bound to the target surface, node and the
  dialog's current generation or nonce. Navigation (focus, scroll-into-view) needs no
  token. Braille routing keys reach the same trusted input path, never directly from
  the HID interface to the broker, before they can decide anything (S5, with H). The
  window session enforces this before delivery, so A's dialog logic needs no separate
  AT path: the A03 DECISION is authenticated only by the pinned dialog process and the
  nonce, and its codec has no modality field (A on #812).
- **No AT set-value on sensitive fields before S3 (B, n1).** Until the S3 provenance
  rules exist, set-value fails closed on a sensitive field: producers advertise none,
  and the SEM1 validator refuses `set-value` and `range` on any `sensitive` node, so an
  untrusted app tree cannot offer them either (#824, K1 and K2).
- **Trusted-surface cue (B, C2b).** INV-6 stops an app from describing another
  surface, but an app can publish its own tree with role `alert-dialog` and a label
  that copies a consent prompt. The broker therefore marks trusted surfaces with a cue
  that no SEM1 content can produce: an earcon on focus or window change into a trusted
  surface, and a reserved braille marker that is escaped when it appears in app text.
  The window session sets the "trusted" attribute from surface ownership, never from
  the tree.
- The A03 more-time action (KEEPALIVE, bounded by the dialog's own limit) is an
  advertised action of the dialog node, so it is reachable through the broker path
  like any other dialog action.
- The A03 states more-time warning, expired and submitted are announced assertively.
  Announcements from a trusted dialog carry only the prompt's own fields, never
  document or other content.

### 8.4 Third-party AT

Deferred to its own decision. Version 1 allows only first-party AT. A later design
must cover a user grant through the A03 trusted dialog, read-only first, no action on
trusted surfaces, revocation, and the Security Floor; it needs an owner decision.

## 9. Privacy and lock

- **Content handling:** INV-7 and INV-8. Spoken text goes to the audio broker as PCM
  in the assistive-speech stream class; the audio broker must not log or expose
  stream content (U requirement on #564).
Lock has two separate requirements (B, C4):

- **At LOCK (disclosure, effective at once):** the epoch change revokes the grant
  (INV-4). Before the lock surface is shown, the broker stops output and discards the
  session's speech queue, review-cursor content, braille line and session view, and
  the audio broker drops any assistive-speech PCM still queued. A queued announcement
  spoken after LOCK would disclose session content to whoever is at the locked device.
  This does not depend on S3.
- **Product lifetime (`kernel/src/m2/m3/window_reader.rs`):** the kernel starts the broker
  at each opening of a session, whether or not a screen reader is in use, and ends the
  process at the lock, at sign-out and at the end of the sign-in service. Its pages are
  erased before reuse and the next sign-in starts a new one. A broker that faults stays
  away until then. It also ends with its compositor, and the next compositor gets a new
  one. It holds `ASSIST_READ`, one endpoint to ask the compositor and one for the answers.
  The compositor is the only holder of `SESSION_OBSERVE`. The broker reads one view of
  the shell (section 6), checks it and erases it; speech and braille are not built.
- **Before a product S3 (OQ1 erasure):** the broker's memory that held session
  plaintext, including utterance text and PCM in the broker's domain, is zeroised; the
  broker then reports clean, otherwise S3 refuses with a visible reason. This is U's
  "UI and session plaintext" share of the B01-LOCK OQ1 split. The assistive-speech PCM
  inside the audio broker belongs in the same split, under H's or U's share, to be
  settled there. The per-owner split and its "report clean in time" deadline are still
  open pending K's agreement (ADR-KEYRING-LOCK-20261126, workstream agreements of 27
  November 2026); this design names no deadline of its own.
- **Before UNLOCK:** the broker serves only the trees of the pre-login trusted
  surfaces from the session service, under the explicit pre-login grant of 8.1 that
  ends at UNLOCK.
- **Pre-login AT preferences (B, C5).** Whether someone uses a screen reader or
  braille is health-related personal data. Per-user preferences readable before
  sign-in (on/off, rate, braille table):
  - are opt-in per user ("also use at sign-in");
  - live in a system-scope record that only the session service and the first-party
    broker can read, never apps or other users' sessions;
  - are never synced to a NAS or an external provider, never exported and never
    journaled.
  The device-level shortcut on the sign-in and lock screens works without any
  per-user record.
- **No telemetry:** no usage reporting of AT on/off or of commands.

## 10. Output chains

### 10.1 Speech

- TTS runs on-device without network capability (matrix row 29;
  LOCAL-PRIVACY-CONTRACT.md).
- Audio only through H's audio broker (ADR-H-AUDIO-HW-OWNER-20261127 B1); requirements
  as stated on #564 and confirmed by H on #812 (issuecomment-7384361511) with these
  conditions:
  - the assistive-speech stream class is an authority: only the broker's own client or
    the pre-login client may open it, at most one per session; applications are
    refused;
  - flush is per stream and stops output within one device period;
  - before UNLOCK only the assistive client and system sounds play;
  - no content logging, only per-client counters;
  - one format, S16LE mono at one fixed rate (16 kHz or 22.05 kHz), chosen together
    with the engine (Q7);
  - the class is never starved and can duck other streams; underruns are reported
    visibly.
- **Engine selection criteria (open question, no pick):** Dutch and English voices of
  acceptable intelligibility as a hard requirement; licence compatible with
  LICENSING.md and MPL-2.0-FILES.txt; maintained upstream; buildable `no_std` or
  portable to the SDK runtime without an OS dependency; bounded memory; first audio
  within the 30 ms allocation on the reference profile; output at the rate fixed with H; dependency review of
  provenance and build scripts as for `services/image-codec/vendor/`. Candidate
  engines are listed and checked against primary sources in a separate research note
  before any choice.

### 10.2 Braille

- **Presentation model from the start:** the broker produces one braille line per
  focused or reviewed node: text, cursor offset, and per-cell source mapping. Routing
  keys map back to the node and a caret offset or `activate`; panning keys move the
  window. Speech and braille share the same presentation, so braille is not a
  downstream adapter of speech.
- **Device:** USB HID braille displays first, above H's HID driver (H02); USB serial and
  RS-232 displays later (many USB displays are USB serial, not HID). H02 implements
  only the HID boot protocol today, so report-protocol HID with a bounded descriptor
  parser is new H02 work (H on #812). The device-facing part holds only the interface
  it is granted per device, no `ASSIST` right.
- **Tables (open question):** Dutch and English, uncontracted and 8-dot computer braille
  first, contracted later. Same licence and dependency criteria as 10.1.
- **Braille-only operation** of setup and sign-in is an acceptance condition (matrix
  rows 96, 104).

### 10.3 Focus tracking

The session view exposes focus bounds for a later magnifier; no magnifier is designed
here.

## 11. Verification

### 11.1 Negative tests (required before any native claim)

| ID | Attack or fault | Expected |
|---|---|---|
| N-A1 | SEM1 message from a process that is not the surface owner | refused before decode; no tree change |
| N-A2 | Tree naming another surface's id, bounds outside the surface, cyclic parent, duplicate id, dangling relation | refused; previous tree kept, or none between an application and the compositor (section 6) |
| N-A3 | Over-limit node count, text length or message size | refused or coalesced; UI thread not blocked |
| N-A4 | `ACT` with a stale generation, an unadvertised action or a disabled node | refused by the app's revalidation; no side effect |
| N-A5 | `ACT` or read without `ASSIST-*`, or with the previous session epoch | refused by the compositor |
| N-A6 | Attempt to duplicate or transfer `ASSIST-*` | refused by the capability engine |
| N-A7 | Secure field value, characters or length in the tree, events, speech or braille | absent; tests read every output |
| N-A8a | Read or output after LOCK: queued speech, assistive PCM, braille line, review cursor | read refused; nothing spoken or shown after LOCK; queues discarded before the lock surface appears |
| N-A8b | S3 while the broker has not reported clean | S3 refused with a visible reason |
| N-A9 | Event flood from one surface | at most one wake for each question; the reader gets the latest state; other surfaces unaffected |
| N-A10 | Network or storage access from broker, TTS or braille component | no such capability present |
| N-A11 | Pre-login grant after UNLOCK; pre-login grant reading the user session behind a lock screen | revoked; refused |
| N-A12 | Decision on a trusted surface with no provenance token, a replayed token, a token for another node or surface, or a token from a previous epoch | refused; no dialog state change |
| N-A13 | App tree that mimics a consent dialog (role `alert-dialog`, copied label, reserved braille marker in its text) | no trusted-surface earcon; the marker is escaped |
| N-A14 | Typing into a focused secure field with the screen reader on | no broker input or output holds a character |
| N-A15 | Subscription held across an epoch change; READ with a payload claim but no `ASSIST-READ` | subscription dropped; read refused |

### 11.2 Native oracles

- **Speech:** the broker's utterance log in a test build (text, event, timestamp) and
  the PCM compared by the virtio-snd PCM/WAV oracle planned in
  drivers/virtio-snd/TRANSPORT.md §7 (VM-SND-1, not executed on main). The test build log is evidence only and is absent from product builds (INV-8).
- **Braille:** a virtual cell sink in QEMU, since QEMU has no braille device; the
  oracle compares cell output and routing-key round trips. A physical display is
  separate hardware evidence.
- **Trees:** a native dump of the session view per task flow compared against an
  expected role/name/state checklist (matrix row 26 test).

### 11.3 Human evidence

AI review and native oracles never replace tests with screen-reader and braille users
(ADR-U-OWNER-20261127; U06 accessibility subgroup). No usability or conformance claim
follows from this design.

## 12. Slices

| Slice | Content | Authority | Depends on |
|---|---|---|---|
| S1 | SEM1 node model, encoder/decoder and validation as a module of `crates/ui-core` (existing `no_std`, `forbid(unsafe_code)` workspace member); host tests incl. N-A2, N-A3, N-A7 at codec level | none: pure data, no capability, syscall or IPC | this design's review; B confirms S1 may proceed in parallel |
| S2 | Materiaal and window-session produce SEM1 trees; host model of compositor store and event derivation (N-A4, N-A9) | none | S1 |
| S3 | SEM1 native channel, `ASSIST-*` rights, broker service, action path, provenance tokens, trusted-surface cue, screen-reader key routing (N-A1, N-A5, N-A6, N-A8a, N-A8b, N-A11 to N-A15) | new capability; Security Floor | ADR co-signed by K and B before any kernel code (C1) |
| S4 | Speech via audio broker | AUDIO via IPC only | H03-T3b audio broker on main; engine choice |
| S5 | Braille presentation and virtual cell sink; HID device above H02; routing keys through the trusted input path (C2a) | HID per H | H02; table choice |
| S6 | Native task-flow evidence; human tests | — | U06 |

## 13. Open questions

| # | For | Question |
|---|---|---|
| Q1 | K, B | `ASSIST-READ`/`ASSIST-ACT` as a new capability object kind or as scoped rights on the session object? **K on #812: two new objects with session binding and an epoch check per use; B co-decided with binding terms C1 (8.1).** |
| Q2 | B | Is the trusted-surface rule in 8.3 sufficient for consent dialogs, or must an AT-taken decision be distinguishable to the dialog? **B on #812: not sufficient as first written; input provenance tokens and a trusted-surface cue (C2, 8.3). The dialog itself needs no modality field.** |
| Q3 | B | Confirm the broker's buffers belong to the OQ1 "UI and session plaintext" share, and the deadline that applies. **B on #812: yes; purge at LOCK is separate and immediate, the OQ1 deadline is still open (C4, section 9).** |
| Q4 | H | Audio broker interface. **Answered by H on #812 (issuecomment-7384361511): confirmed with five conditions (10.1); latency split revised (7).** |
| Q5 | H | Braille device grant. **Answered by H on #812: per-interface grant without `ASSIST` accepted; report-protocol HID is new H02 work; USB serial and RS-232 later (10.2).** |
| Q6 | A | Announcement behaviour for the A03 dialog states. **Answered by A on #812: GO; assertive announcements, KEEPALIVE reachable through the broker path, prompt fields only (8.3).** |
| Q7 | U (research) | TTS engine and braille table candidates against 10.1/10.2 criteria, with primary-source licence and language checks. |
| Q8 | B | May slice S1 (authority-free, host-only) proceed before this design is accepted? **B on #812: yes; S1 is not a B gate, provided the decoder is total on arbitrary bytes, shown by a property or fuzz-style test; B reviews the S1 decoder.** |

## 14. What this document does not claim

No accessibility support, screen-reader chain, braille output or conformance exists
because of this document. U04 remains open; acceptance goes through the PR guard
after native and human evidence.
