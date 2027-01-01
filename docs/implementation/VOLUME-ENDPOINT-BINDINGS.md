# Volume endpoint bindings: read-only and create-only (S09 route step R4, design specification)

**Status: design specification, revision 3 (2 December 2026).** Nothing in
this file is implemented. It specifies route step R4 of
`docs/implementation/S09-DESTINATION-SERVICE.md` (8.2): the per-endpoint
read-only binding used by an export portal and the create-only binding used by
a restore portal (4.1, 4.2 of that specification). R4 is accepted by the host
tests N19 and N20 named there plus the extra cases of section 7 below; the
existing volume and archive host tests stay unchanged. S09 stays open; no
criterion changes on this text. Tracking: the `GOLF S09` checklist on issue
#667, box "R4". Revisions 1 to 3 apply the independent reviews of
revisions 0 to 2 (section 9). Sections 3.4, 4.4 and 7.1 were added on 22
December 2026 with their implementation, for
[ADR-OPEN-DOCUMENT-20261222](../decisions/ADR-OPEN-DOCUMENT-20261222.md);
the review in section 9 does not cover them.

Evidence labels: *[main]* is code on `main` at `6d1cfe01`; *[design]* is this
proposal; *[open]* needs a later decision or step.

## 1. Problem

The volume service authorizes a request by its domain only. The domain comes
from the kernel-bound ingress endpoint the request arrived on, never from the
body *[main: `Service::handle`, `services/volume/src/service.rs`; adapter
`sdk/examples/volume-docs/src/service.rs`]*. Apart from SHUTDOWN, which the
native adapter accepts only from the domain the kernel names *[main: adapter,
`service.rs:185-190`]*, every endpoint of a domain can perform every operation
on that domain: BEGIN/APPEND/COMMIT, DELETE, RENAME, RESTORE, PURGE, META,
COLLECTION, TRANSACT and the `l2-install` operations. Two narrower facts exist
today:

- The fixture export makes the whole service read-only for one boot
  (`service_read_only()` in `kernel/src/m2/m3/volume.rs`, `Service::read_only`)
  *[main, fixture only]*. This blocks the owner's own writes during the export.
- The install path already refuses a target slot that was ever used and a
  collection whose revision is not 0 *[main: `install_begin`,
  `install_collection`]*. For BEGIN/COMMIT, however, restore's non-overwrite
  rule lives in `archive::restore` and `archive::restore_native`, library
  code linked into the portal *[main]*. A portal that is compromised or wrong
  can overwrite, delete or rename the user's objects through its endpoint.

Least privilege for a backup portal requires that the volume service itself
enforces these limits per endpoint.

## 2. Invariants (security first)

- **I1 Authority source.** The binding of a request is derived only from the
  trusted adapter's knowledge of the ingress the request arrived on, exactly
  like the domain, and for a document app also from the sender that the kernel
  stamps on the message. No body field, request ID, token or object number
  selects or widens a binding.
- **I2 Read-only.** A request on a read-only binding performs no state change,
  no session change and no device write. Every mutating operation is refused
  with `Access` (-5) before any table, session, cache or disk state is
  consulted.
- **I3 Create-only.** A request on a create-only binding never changes or
  removes an object or collection that the binding did not create during its
  own lifetime, and never removes a history version that it did not write
  itself. Once any other endpoint changes a slot, the binding loses every
  right on that slot. Live content of the domain keeps its revision,
  name, content, metadata and history; a tombstoned slot keeps the deleted
  versions it held.
- **I4 No escalation by sessions.** A staged upload or install begun on one
  binding is continued or committed only through the same binding. A
  create-only binding never replaces, continues or ends a session it did not
  begin. A create-only session ends by: `end_binding`; `detach` of its
  principal (token-bound path); a `Full` BEGIN that replaces it (4.3);
  SHUTDOWN; a device-error abort; or a `Stale` COMMIT, each as the existing
  code ends a session.
- **I5 Fail closed.** An operation code that wire validation accepts but the
  binding classifier does not list is refused with `Access`; codes beyond
  `wire::LAST` stay `NoSys` from wire validation *[main: `wire.rs`]*. A
  `CreateOnly` identifier that was never issued, has ended, or names another
  domain than the request's `domain` is refused with `Access`. The global
  `read_only` flag and the `uncertain` state keep their current behaviour and
  are never weakened by a binding.
- **I6 No information beyond today.** A refusal reveals no more than a `Full`
  endpoint of the same domain receives for the same request today, with one
  stated exception: a create-only `Busy` on BEGIN, INSTALL_BEGIN or
  INSTALL_COLLECTION reveals that some session is staged on the domain (the
  install operations already reveal this today *[main]*). A read-only binding
  learns nothing about sessions.
- **I7 Security Floor.** Bindings narrow existing authority only. They create
  no new capability, kernel right, endpoint or device access.

## 3. Binding model

### 3.1 Values

```text
Binding = Full | ReadOnly | CreateOnly(id)      // id: u32, nonzero
```

`Full` is today's behaviour and remains the value for every existing caller.
A `CreateOnly` identifier is issued by the service and never reused within one
service instance (a monotonic counter; `open_create_only` refuses with `Busy`
(-8) when it would wrap). Identifiers live only within one service instance:
the adapter treats every binding as ended when `Service::recover` starts a new
instance. A `ReadOnly` binding holds no state.

### 3.2 Service interface *[design]*

The trusted adapter, never a wire operation, uses these calls:

- `open_create_only(domain) -> Result<u32, Status>`: issues a new
  `CreateOnly` identifier bound to `domain` with an empty created set.
- `end_binding(id) -> usize`: ends a `CreateOnly` binding. It discards every
  staged upload or install session begun under that identifier (counted like
  `detach`), forgets its created set and returns the number of sessions it
  discarded. Ending is idempotent: a repeated call changes nothing and
  returns 0.
- `handle_bound(domain, binding, body, disk)` and
  `handle_for_bound(domain, principal, binding, body, disk)`: the existing
  `handle` and `handle_for` with an explicit binding. `handle` and
  `handle_for` keep their signatures and call the bound forms with `Full`.

Per live `CreateOnly` identifier the service keeps its domain and, per object
slot of that domain (`PER_DOMAIN`), two bits and one revision:

- `created`: set by every COMMIT or INSTALL_COMMIT of this binding to the
  slot; it permits META on the slot.
- `fresh`: assigned, not accumulated, by every COMMIT of this binding to the
  slot: true when that COMMIT's expected revision was 0 (a never-used slot) or
  `fresh` was already true and the expected revision equalled `last`;
  otherwise false. INSTALL_COMMIT sets it. It permits a further BEGIN on the
  slot while it is present, together with the `last` check below.
- `last`: the entry revision that the binding's own last COMMIT,
  INSTALL_COMMIT or META on the slot produced. BEGIN on any slot with
  `created` set, present or not, and META additionally require
  `entry.revision == last`, so any mutation of the
  slot by another endpoint ends the binding's rights on it (I3).

A tombstoned slot therefore admits exactly one COMMIT per binding (I3). No
collection state is kept, because a create-only binding may only create
absent collections (4.2). The number of simultaneously live `CreateOnly`
bindings is bounded by a constant of 2 in total (both may name the same
domain); `open_create_only` beyond it returns `Busy`. `end_binding` returns the
number of sessions it discarded, like `detach`.

### 3.3 Order of checks

For every request the order is:

1. Wire validation (`wire::validate_request`, or `upload::validate_request`
   on the token-bound path), unchanged.
2. The binding check: the operation class of section 4 and, for
   `CreateOnly`, the identifier rule of I5. This uses no table, session,
   cache or disk state. It runs before the token pre-check of `handle`
   (`Busy` for a token-bound session) and before every check of `handle_for`
   (principal 0, `uncertain`, staged-session `Busy`, `Quota`).
3. For `CreateOnly` only: the create-only session rule (4.2), also before
   those pre-checks and before any session is taken or replaced. For `Full`:
   the replacement rule and the continuation refusal of 4.3, both before the
   token pre-check and the install `Busy` check, so a `Full` continuation of a
   create-only session returns `Access`, never `Busy`.
4. The existing pre-checks of `handle` and `handle_for`, then the
   `uncertain` check and the global `read_only` check.
5. The per-operation state checks, including the create-only state rules of
   4.2.

### 3.4 Document grants

`Object(app)` is the binding of a document app: a small number that the
adapter takes from the kernel-stamped sender. What the app may do is not in
the binding but in the service: at most two live **grants** per app, each on
another object of domain 0, with the revision that Files named, a write flag and
an identifier. Two, so that the app can save one document while the next waits.

- `grant(app, object, revision, write) -> Result<(), Status>` refuses an app
  beyond `DOCUMENT_APPS` (2), an app that init reported as ended and an object
  outside domain 0 with `Access`, an
  absent object with `NotFound` and another revision than the current one with
  `Stale`. A grant on a third document gives `Busy`. A refusal changes nothing. A
  new grant leaves the one on another document alone. It replaces the one on the
  same document and discards the upload that was begun under it.
- `end_grant(app)` ends both grants and discards the app's staged upload. It is
  idempotent.
- The identifier comes from the counter of 3.1 and tags the app's staged
  upload. Neither the app nor Files sees it.
- A grant ends by itself when its document is deleted. A new document in the
  same slot needs a new grant. A save of Files over a present document keeps
  the grant: the right follows the object, not its content. Files therefore
  ends the right before it puts another document in the same object.
- The service does not notice that a process has ended. Init does, and sends
  END_GRANT with the number of the app, or with `FILES` (2) for Files. The
  service then gives that app no right until STARTED names its next process (5.3),
  because a request that it left in the queue would count under a new one. For Files it drops the staged
  upload, which would keep every app out with `Busy`, and refuses with `Access`
  what Files left in its queue. The rights that Files gave stay.
- Grants exist only in memory. A new service instance has none.

Two wire operations reach these calls; a third, STARTED (27), is in 5.3. A reply repeats the request's revision
and carries nothing else.

| Operation | Fields | Accepted from |
|---|---|---|
| GRANT (25) | object, revision, app in `aux`, 1 in `count` to save as well | `Full` on domain 0, which is Files |
| END_GRANT (26) | base object of the sender's domain, app in `aux`; init can also name `FILES`. `count` can name one document, as its object plus one, with the granted revision in `revision`; 0 in both means every grant, and from init also that the process has ended | `Full` on domain 0 or 1 (Files, init), or that app itself |

A request that names a document and a revision leaves every other grant alone and
is answered with `Ok`. Files and Sheets always name both: Files can have opened
another document, or a newer revision of the same one, before Sheets has read the
notice about the first. A document that is opened twice at the same revision is
not told apart; Sheets then asks the person to open it again. Saving never changes
the granted revision.

Init names a document to end one right of a process that goes on
([ADR-APP-QUESTIONS-20261224](../decisions/ADR-APP-QUESTIONS-20261224.md)): an
answer that nobody waits for, or a right that the person takes back. It also
discards the save that the app had under way on that right.

Every other sender gets `Access`. Any other app number is malformed
(`Invalid`). The adapter accepts END_GRANT on domain 1 only when the kernel named
that domain as the one that may close the volume, as for SHUTDOWN: in other
profiles an ordinary app sends there.

The revision is checked when the grant is given. Later saves are guarded by
the revision in each BEGIN and COMMIT, as for every other client.

When Files gets no answer to GRANT, the right may exist. The session of Files
(`DocumentSession::open_in_app`) then sends END_GRANT before it closes its
endpoints. The service takes the requests of one sender in order, so the right
ends after it was given. After a refusal nothing is sent: a refused GRANT
gives no right, and the app keeps the ones it had.

## 4. Rules per binding

### 4.1 ReadOnly

Permitted: STAT, READ, LIST, COLLECTION_STAT, DOMAIN_STAT, VERSION_STAT and
PROVENANCE_STAT *[main]*. GRANT and END_GRANT write nothing to the volume
either, but they change a right and are refused. Every other operation that wire validation accepts, including
SHUTDOWN and the `l2-install` operations, is refused with `Access`. The check
is an allow-list over operation codes, so a code added later is refused until
it is classified (I5).

### 4.2 CreateOnly(id)

Refused by class with `Access`: DELETE, RENAME, RESTORE, PURGE, TRANSACT (its
sub-operations META, DELETE and PURGE are not checked individually), SHUTDOWN,
and every code the classifier does not list.

Permitted reads: the ReadOnly set of 4.1.

**Session rule.** BEGIN (legacy and token-bound), INSTALL_BEGIN and
INSTALL_COLLECTION: if the domain has a staged session that was not begun
under this `id`, the request is refused with `Busy` before the session is
taken; a create-only request never replaces a session. APPEND, COMMIT, ABORT,
INSTALL_APPEND and INSTALL_COMMIT: if no session is staged, or the staged
session was not begun under this `id`, the request is refused with `Access`
and any session is unchanged; this hides whether another session is staged
(I6).

Permitted with a state rule (refusal status `Access`, no state change, no
session change, no device write):

| Operation | Rule |
|---|---|
| BEGIN (legacy and token-bound) | if the slot's `created` bit is set: `entry.revision == last`, and, when the slot is present, `fresh`. If `created` is not set: the slot is not present (never used or tombstoned). The session records `id` |
| APPEND, ABORT | the session rule above |
| COMMIT | the session rule, and the BEGIN rule still holds; on success `created` is set, `fresh` is assigned as in 3.2, and `last` is the new revision |
| META | the slot's `created` bit is set, the object is present and `entry.revision == last`; on success `last` is the new revision |
| COLLECTION | creation only: the collection is not present and the request names it (`name_length` > 0). Rename and removal are refused |
| INSTALL_BEGIN | the existing never-used rule (`revision == 0`) holds *[main]*; the session records `id` |
| INSTALL_APPEND, INSTALL_COMMIT | the session rule; INSTALL_COMMIT sets `created`, `fresh` and `last` |
| INSTALL_COLLECTION | the existing rule that the collection's revision is 0 *[main]* |

Under the CAS rule of `commit` *[main]* a slot that becomes present between
BEGIN and COMMIT already fails with `Stale`, because every mutation raises the
revision. The COMMIT re-check of the BEGIN rule is defence in depth; a mutant
that drops it is equivalent under the current CAS and is listed in section 7.

A first COMMIT into a tombstoned slot keeps the deleted versions as history of
the new object *[main: `commit` pushes history only for a present slot;
`delete` keeps the content restorable]*. Because such a slot gets `created` but
not `fresh`, no second COMMIT of the binding can push that history out (I3).

### 4.3 Full

A `Full` request keeps today's behaviour, with these rules for a session that
a `CreateOnly` binding began on the same domain:

- A `Full` BEGIN, legacy or token-bound, replaces any upload or install
  session begun under a `CreateOnly` binding, counted as aborted, before the
  `handle` token pre-check, the `handle_for` staged-session check and the
  install `Busy` check (3.3 step 3). Today a legacy BEGIN replaces only a
  legacy upload session *[main]*; this extension applies to create-only
  sessions only, so that a portal cannot block the owner's endpoint.
- A `Full` APPEND, COMMIT, ABORT, INSTALL_APPEND or INSTALL_COMMIT on it is
  refused with `Access`; the session is unchanged. `Full` INSTALL_BEGIN and INSTALL_COLLECTION keep
  their existing `Busy` rule for any staged session, except for an upload that
  a document app began: that one they replace, as BEGIN does (4.4).
- The replacement runs before the `handle_for` principal, `uncertain`,
  `read_only` and `Quota` checks, so a `Full` BEGIN that those checks then
  refuse has still ended the create-only session. This is intended: the
  owner holds the authority, and nothing durable is lost, because staged
  chunks are reserved only while their session lives *[main: `reserved`]*.

### 4.4 Object(app)

Permitted: STAT, READ, BEGIN, APPEND, COMMIT and ABORT, and only on the object
of a live grant; and END_GRANT for the app itself. Everything else is refused with `Access`, also without a
grant, so an app cannot tell an absent object from one it may not reach.

| Operation | Rule |
|---|---|
| STAT | as `Full`, but without older versions, and with 0 for the time of the last change, the last request ID, the labels, the kind and the collection |
| READ | the current version only; a version selector is refused |
| BEGIN | needs the write flag. Under the current revision the name must be the stored name, otherwise `Access`: renaming stays with Files. Another revision gives `Stale`. If another client has a staged upload: `Busy`. If fewer than 16 chunks, the largest document of Files, would stay free in domain 0: `Quota`. With a token, also `Quota` once half of the token counter of the domain is used |
| APPEND, COMMIT, ABORT | need the write flag and an upload that was begun under this grant |

A `Full` BEGIN, INSTALL_BEGIN or INSTALL_COLLECTION replaces the app's staged
upload, as in 4.3, so an app cannot block Files. The app's next APPEND is then
refused with `Access`. Its grant stays, and it can begin the save again.

`Quota` and `Busy` tell an app how full domain 0 is and that another save is
running. This is accepted (section 6).

## 5. Callers and lifetime

- **Export portal:** `ReadOnly`. `archive::export` uses LIST,
  COLLECTION_STAT, STAT and READ; `archive::export_v2` uses DOMAIN_STAT,
  COLLECTION_STAT, STAT, READ (with a version selector) and PROVENANCE_STAT
  *[main]*. Both are expected to run unchanged on a read-only binding. The
  fixture's whole-service `read_only` stays until the native mapping of 5.1
  exists.
- **Restore portal:** `CreateOnly(id)`. `archive::restore` writes one version
  per slot into not-present slots (never used or tombstoned), creates absent
  collections and sets META on the objects it wrote; `archive::restore_native`
  replays up to `HISTORY + 1` versions per slot into a never-used domain, then
  creates collections and sets META on its own objects;
  `archive::restore_native_l2` uses the `l2-install` operations (including
  ABORT of its own install) on never-used slots and collections with revision
  0 *[main]*. All three are expected to run unchanged on a create-only
  binding, with one stated difference: where a `Full` restore replaces a
  staged legacy upload of the domain, a create-only restore receives `Busy`
  (4.2). Section 7 makes this a required positive test.
- **Lifetime:** a binding lives at most as long as the destination lane of the
  operation it serves. When that lane is unbound or revoked, or the remembered
  permission behind it is revoked (destination specification 3.3), the
  adapter calls `end_binding`. A new service instance ends every binding
  (3.1).

### 5.1 Native mapping *[open, R5/R6]*

This revision specifies the service behaviour and its host tests only. How the
native adapter learns the binding of an ingress (a separate kernel-bound
ingress endpoint per portal operation, created in the test-only R5 profile)
and how the end of a destination lane reaches `end_binding` are R5/R6 work, to
be agreed with K for any kernel profile change. No kernel ABI change is
proposed here. Until that mapping exists, N19 and N20 are host evidence only;
R8 requires them natively.

### 5.2 Native mapping of document apps

`service::identify` turns the ingress and the kernel-stamped sender into a
domain and a binding. Document apps send on the second ingress, the one of init,
and work on domain 0; an unknown sender gets no answer. The startup page names
each app by a reply endpoint and a process number, words 400 and 408 for app 0
and 416 and 424 for app 1. Zero means that the image has no such app; half a
pair, or a number that another client has, stops the service before it mounts.

The service takes one message of each ingress per turn, so apps that keep their
queue full delay Files by one request per turn. Init and the apps share one
queue of 16 messages, in which the kernel keeps a place for each sender
([ADR-QUEUE-SHARE-20261223](../decisions/ADR-QUEUE-SHARE-20261223.md)). An app
therefore cannot keep out init or the other app, but at most 15 requests of apps
are answered before a request of init. Sharing depends on that rule: without it,
one app can keep init out for as long as it sends. The service tries once to
deliver a reply to an app, so an app that does not read its replies cannot hold
up the other clients.

`kernel/src/m2/m3/window_documents.rs` fills these words in every image with
document apps (`native-window-session-net` and the profiles on top of it):

| Page | Words | Meaning |
|---|---|---|
| Volume service | 80, 72 | the ingress of init and the apps; the reply to init |
| Volume service | 104 | 2: only domain 1, init, may close the volume |
| Volume service | 400, 408; 416, 424 | reply and number of each app |
| Init | 608, 616, 624, 664 | request, answer, number of the service, epoch |
| Init | 704, 712 | the place of each document app in init's list of apps, plus one; 0: none |
| Init | 752 | the handle of the installer on an installation medium, which starts without this link; 0: none |
| Document app | 720, 728, 736, 744, 752 | request, answer, number of the service, epoch, its number as a document app |
| Files | 720 | one bit for each document app of this image |

An answer reaches an app on an endpoint of its own, to which only the service
can send. An app cannot pass its link on: the kernel refuses to transfer these
handles. A message that carries another capability does reach the service, which
closes what it received and answers `Invalid`. An ingress at which the kernel
itself refuses such a message exists, but the project owner has allowed it for
the four private audio endpoints only (H03-T3b, 27 November 2026,
docs/DECISIONS.md); using it here needs a new decision.

The service owns three endpoints in such an image: for Files, for init with the
apps, and for the settings. The project domain is a fourth and the answers of
the Key Service (`native-window-session-keystate`) would be a fifth, but those two
do not run in one image yet; a process may own six ([ADR-ENDPOINT-SHARE-20261223](../decisions/ADR-ENDPOINT-SHARE-20261223.md)).

With the project service, init stores the sealed key state on this same link
(words 608, 616, 624 and 664). It numbers those requests from 1 and the ones for
apps from 2^32, so that a late answer to one kind never passes for an answer to
the other. The link stays open for the whole session; only the key management
link (632, 640) closes once the key state is settled.

Init ends the right of an app when it sees that the app has ended, also of an
app that never reported ready or does not answer, and closes the volume before
the power goes off. While the display group is replaced init asks the service
nothing, because that step waits for no other service
(`SERVICE-STATE-CONTRACT.md`); the right ends directly after it. Both wait at most two seconds for an
answer, and a failure stops nothing: the number of the ended app is never used
again, and a confirmed save is on the disk already. The epoch is the same number
at every start of the machine, which is enough while the service starts once
per start, together with all its clients (5.3).

### 5.2a How an app hears which document it may use

Files asks the service for the right (GRANT, 3.4) and then sends init one notice
of 18 bytes on its registry endpoint: the number 22, the number of the document
app, the object and the revision (`services/volume/src/notice.rs`). Init accepts
it only from the Files process that is running, and only for a document app that
is still alive. It passes the same bytes to that app and keeps the notices of two
documents for each app, in order, until the app has room for them; a newer one on
the same document replaces the older. A third notice drops the oldest one. That
needs a document that was deleted before the app heard of it, because the service
gives an app two rights at most; the dropped right ends when the app ends, and
the document has to be opened from Files again. An app accepts a notice only
from init.

A notice gives no access. The service decides at every request, so an app that
gets a false notice is refused. Files offers this for a plain file that can be
changed and has a name that ends in `.csv`, and only in an image where word 720
names Sheets. It goes
back to its list afterwards. When the app has ended, the service answers `Access`;
Files then says that the app is closed and keeps its own link. When it answers
`Busy`, Files says that the app cannot open another file now.

Files says that the document was opened when the service gave the right and the
notice went out. When the notice cannot be sent, Files ends the right again.
Sheets with unsaved cells of another table first saves those, ends the right on
that table and then opens the new one; this does not need Files any more. When
the cells cannot be saved, for example after a conflict, the first table stays
open with its right, its title says why, and Sheets gives the new right back.
When Sheets has lost its connection to the service, it cannot do that: both
rights then stay until Sheets ends, and Files gets `Busy` until that moment.

Sheets confirms the open document to init after a change of document or storage
service. The ten control bytes are 23, the object number (0 through 7) and the
eight-byte storage epoch in little-endian order. Init checks
the sender against the live Sheets process and relays the latest confirmation
to Files. Files checks the epoch after reconnecting, including after a display
pause. If a handover is pending when storage restarts, Files waits for this
confirmation before renewing either right. Only the two documents already
offered by Files are eligible, with their original permissions. Deleting a
document removes its eligibility. A confirmation alone grants no access.

Sheets asks before it closes with unsaved cells, also when the session stops.
Init asks the document apps to stop before Files, because such an app may need
Files to open its table again. When Files then refuses, the document apps have
already ended, without unsaved work. While init replaces the display Sheets has no
time limit and keeps its cells. When Sheets loses its display and init replaces
nothing within a minute, it ends and unsaved cells are lost; otherwise it would
refuse every shutdown without a visible question.

When the app has the notice, init asks the display service to bring its window to
the front: the number 24 and the place of the app. Init does the same for an app
that refuses a shutdown, so its question is visible. The display service does this
only while Files is visible in front or has ended, and nothing covers the
windows; a person who went on with something else keeps that window. When the
shutdown was refused under the lock, the window comes to the front after the
sign-in.

### 5.3 A client that starts again *[built for the project service, Sheets and Files]*

The first client that can start again without a restart of the machine is the
project service, which ends at every lock and starts again at the unlock. Sheets
and Files start again when a person opens them after they ended. In an image with the
project service Files does not, because its links with that service are not made again
yet. The service identifies each client by its ingress and the process number stamped by the kernel. The kernel
writes the words below (`place` in `window_session.rs` for the project service); the
volume service, Files and the shell read them.

When a document app or Files starts again, the kernel records its new handles
for storage service replacement. The other clients keep their existing handles.
A replacement storage service gets the current processes in its initial manifest.
Init reports ended clients to the replacement service again.

| Step | Who | What |
|---|---|---|
| 1 | init | END_GRANT with the place, after the process has ended. The service drops the right or the upload, closes its reply endpoint to that process and sets the two startup words of the place to 0. From then on nothing with the old number counts |
| 2 | init, kernel | Init asks the kernel for a new process. The kernel does this only while both words are 0, gives the process a send right on the ingress of its place, and writes the new reply endpoint and process number into the words: 400 and 408 for the first document app, 416 and 424 for the second, 88 and 160 for Files |
| 3 | init | STARTED (27) on the base object of domain 1, with the place in `aux`. The service reads the words and answers `Ok`, or `Access` when the place still has a process, the words are 0 or the number belongs to another client |
| 4 | init | lets the new process begin. When the service was silent, init sends STARTED again later, and always before the next END_GRANT of that place. Until its `Ok` the service answers nothing that the new process asks |

STARTED never contains the process number. The service accepts END_GRANT and
STARTED of init also when it has no usable volume, so that a new process gets its
answers at once.

1. **Who says so.** Only the kernel, in three words of the startup page of each
   receiver. No other process can write that page. The end of a document app comes
   from init, with the number that the kernel stamps on the message; apps send on
   the same ingress, so the ingress alone does not show that. No client can announce its own
   successor, and no request names a process number that authority depends on.
2. **First the old process ends.** The kernel has ended it, so its number is
   never used again, and has revoked its send right to the service and the
   service's right to send it replies.
3. **Then everything of the old number is dropped**, in one step and before the
   next request is taken: its staged upload (`detach`), its document right
   (`end_grant`) or restore right (`end_binding`), the requests that still wait
   in its queue, and the handles that the service holds for it. A saved document
   stays saved; an unfinished save did not happen.
4. **Then the new number is accepted**, together with a new endpoint for the
   replies. For a document app and Files this also clears the mark of 3.4. Between 3 and 4
   the service knows no client in that place and answers
   nobody there. The ingress stays: a process that receives keeps its own
   endpoint, and the new process gets a new right to send to it. So the receiver
   sleeps on the same endpoints as before, and the first message wakes it.
5. **The new process starts with nothing.** A document app has no right until
   Files gives one. The project service gets the same domain, and no upload.

| Word | Meaning |
|---|---|
| 1000 | the number of the change: odd while the kernel writes, even when it is done, 0 when it never wrote |
| 1008 | the process number of the project service; 0: nobody |
| 1016 | the handle to send to it; 0: nobody |

The storage service itself gets four words in the same form, on the page of each app
that uses it (`Storage` in `peer.rs`). Files, Sheets and init read them at 960
to 984, the settings service at 200 to 224.

| Word | Meaning |
|---|---|
| 960 | the number of the change, odd during publication and even afterwards. Zero denotes the initial link when the service and both handles are present. |
| 968 | the process number of the new storage service; 0: nobody |
| 976 | the handle to send to it |
| 984 | the handle of a new endpoint for its replies: a client closes both of its endpoints after a failure |

Before the clients run, the kernel records the handles after all manifest links
are final and publishes a pending descriptor: process number 0 with the retained
handles. It publishes the process number only when the storage service reaches
its receive loop. A failed mount can reach the existing refusal-only loop without
making volume data available. The existing display readiness and start deadline
release the local UI independently of storage. Init defers document IPC and
project-key restore until storage publication; Settings also defers its volume
transport. This follows the optional-party rule in SERVICE-STATE-CONTRACT.md.
Settings refreshes that transport before serving AUTH. An initial configured,
unpublished descriptor yields SIR1 read status `PENDING` (7), not evidence of an
absent account. A read transport timeout has the same retryable meaning; an
actual failed, damaged or malformed record reply does not. AUTH retains its
initial reading state and resumes on its existing readiness cadence, with a
bounded deadline for each attempt. Only successful reads of both copies can
establish absence. Mutation `Unknown` settlement and lock rules are unchanged.
Files retains its initial binding with `VolumeSession::defer_initial`: requests
return locally with `Busy`, without transport, handle closure or request-ID use.
`activate_initial` requires the same epoch, process number and both handles.
`DocumentSession::activate_volume` exposes that activation without replacing the
document. Sheets keeps no volume client until the first publication. A real later
replacement still uses the existing close-and-reconcile path. Explicit stop or
exit still closes the handles and cannot be undone by activation.
Files and Sheets can then confirm the open table in epoch 1. A reopened document
client is refused while the service is not receiving. Publication uses the
kernel's retained handles, not later startup-page contents supplied by a client.
The epoch of the new service is half the number of the change plus 1, so a request
for an older service is refused. When the last attempt failed, the kernel closes
the old handles and publishes process number and both handles as 0. This terminal
offline descriptor ends deferred storage work through the existing offline
path. An empty stable descriptor does not
require a storage wait; a partial or changing descriptor does. Descriptor-free
test profiles retain their existing bootstrap path. Nothing stores through a
closed link until the next start.
The closed init snapshot reports `WINDOW:STORAGE_STATE`: 0 for an absent or
terminally offline participant, 1 for pending publication, and 2 for a receiving
service. State changes produce a fresh snapshot even when the init mask and
`INIT_STARTED` do not change. State 2 includes the refusal-only receive loop: it
does not prove usable, verified or authorized document contents. Persistence
tests wait past state 1 and retain their separate save and disk-content oracles.

A receiver reads 1000, 1008, 1016 and 1000 again
([`peer.rs`](../../sdk/runtime/src/peer.rs)). Only an equal and even number
counts; otherwise the place is empty until the next look. It looks after it
received a message and before it checks the sender. The kernel writes the words
before the new process runs, so its first message is never refused. The place
exists when the ingress is there: word 264 of the volume service, 56 of Files
and 728 of the shell. The sign-in service finds the Key Service in the same way.

A failure at any step leaves the place empty. A second notice for a number that
is already gone changes nothing. The service itself may start again only with a
new epoch in word 32, so that no request or answer of the time before can be
mistaken for a new one.

### 5.4 First Files action and presentation

Backend publication and INIT startup do not establish that Files has processed
its initial list or completed the current paint. During deferred activation,
Files shows Loading and disables New, including hit-testing and semantics.
An early request is not silently replayed after activation.

Files startup word 704 reports a loaded catalogue with a fully presented
current view, with no deferred mount. Word 712 reports the storage epoch that
the app processed. Both are advisory observations, published under the existing
word-400 guard: zero before updating the group, existing `e.ready` last.
They grant no authority and do not verify document contents.

The producer uses the additive `App::ready_with_list()` accessor. The public
`Observation` record retains its original six fields, including compatibility
with existing complete struct literals.

The separate `WINDOW:FILES:SNAPSHOT` contains PID, BINDING_EPOCH, READY, SCREEN
and PRESENTED_GENERATION, in that order. The kernel checks the private current
app identity and volume epoch; it reads no startup words of a dead, dying or
replaced app. Each new INIT observation invalidates the Files observation cache.
No field is added to the existing INIT frame.

The usable-layout first-save check waits for the current Files list and paint,
sends New once, then requires a newer presented editor of the same PID and
epoch before typing. The original boot deadline, ACK, protected-region,
content/history, refusal and shutdown checks remain unchanged. A missing,
stale, malformed or partial observation cannot certify readiness.

## 6. Residual risks (accepted, not I3 violations)

- A create-only binding can use free slots of its domain and the domain quota
  (`QUOTA`) until it ends.
- META may attach a binding's object to an existing user collection, which
  the user then cannot remove while it is in use *[main: `collection` returns
  `Busy` for a collection in use]*. The user removes or moves the restored
  object first.
- A create-only `Busy` reveals that a session is staged on the domain (I6).
- A document app learns from `Quota` how full domain 0 is, and from `Busy` that
  another client is saving (4.4).
- Two document apps share the one staged upload of domain 0. One of them can
  keep the other from saving until Files saves or its right ends. By sending
  without pause it can only slow the other and init down (5.2).

## 7. Negative tests (host, R4)

Every test runs on the in-memory `Disk`. Unless stated otherwise, each class
refusal and session test first stages a `Full` session (once legacy, once
token-bound), and after each refusal checks that the table bytes, the disk
write counter and `staged(domain)` are unchanged and that a following `Full`
COMMIT of that session succeeds. The occupied-slot BEGIN of N20 and the
history tests N20f to N20h start without a staged session, because a staged
`Full` session makes a create-only BEGIN return `Busy` before its state rule
(4.2); where they check a `Full` session, they stage it after the binding's
own writes.

| ID | Case | Expected | Killing mutation |
|---|---|---|---|
| N19 | ReadOnly sends each mutating operation of the build (BEGIN, APPEND, COMMIT, ABORT, DELETE, RENAME, RESTORE, PURGE, META, COLLECTION, TRANSACT, SHUTDOWN, and with `l2-install` the four INSTALL operations) through `handle_bound` and, where the operation exists there, `handle_for_bound` | `Access` -5; nothing changed; reads still succeed | an operation missing from the refusal (one test per operation); a refusal that runs after `sessions[domain].take()` |
| N19-C | a direct unit test of the binding classifier, not a request through `handle`, over every `u16` operation code, in builds with and without `l2-install` | exactly the 4.1 set permitted for ReadOnly; exactly the 4.1 set plus the 4.2 state-ruled set for CreateOnly | a deny-list in place of the allow-list (unreachable through `handle`, because wire validation returns `NoSys` beyond `LAST`) |
| N19a | ReadOnly while the service is `uncertain`; ReadOnly BEGIN through `handle_for_bound` while a token-bound session is staged | `Access`, not `Unknown` or `Busy` | binding check after the `uncertain` check or after the `handle_for` pre-checks |
| N19b | `archive::export` and `archive::export_v2` through ReadOnly | identical archive bytes to a `Full` export | none (positive) |
| N20 | CreateOnly: BEGIN into a present slot it did not create; DELETE; RENAME; PURGE; RESTORE; TRANSACT; SHUTDOWN | `Access` -5; every existing object keeps its revision; nothing changed | BEGIN permitted on any present slot; the occupied check only at COMMIT (BEGIN stages a session); a missing class refusal (one test per operation) |
| N20a | CreateOnly META on an object it did not create; COLLECTION rename or removal (also of a collection it created); COLLECTION creation of a present collection | `Access`; nothing changed | META permitted on any present object; COLLECTION permitted when present |
| N20b | APPEND, COMMIT and ABORT on a CreateOnly session (legacy, token-bound and install) through another CreateOnly identifier and through `Full`, each through `handle_bound` and `handle_for_bound`; CreateOnly APPEND, COMMIT and ABORT with no session staged | `Access`; any session unchanged | continuation not tied to `id`; session rule after the `handle` token pre-check (`Busy`); `Invalid` when no session is staged |
| N20b2 | CreateOnly BEGIN, INSTALL_BEGIN and INSTALL_COLLECTION while a `Full` session is staged | `Busy`; the `Full` session unchanged | a create-only BEGIN that replaces the session |
| N20b3 | `Full` legacy BEGIN and `Full` token-bound BEGIN while a CreateOnly legacy, token-bound or install session is staged | the CreateOnly session ends, counted as aborted; the `Full` BEGIN proceeds | a `Full` BEGIN blocked by a create-only session (`Busy`) |
| N20c | `end_binding` with a staged session, then a request with that `id`; a never-issued `id`; an `id` issued for the other domain | session discarded and counted; each request `Access` | ending without discarding; identifier reuse after `end_binding`; no domain check |
| N20d | `archive::restore`, `archive::restore_native` and `archive::restore_native_l2` (with `l2-install`) through CreateOnly into a fresh domain, and `archive::restore` into a domain with occupied and tombstoned slots (without a staged `Full` session) | results and reports identical to a `Full` restore; conflicts reported, not overwritten | none (positive) |
| N20e | `open_create_only` beyond the bound; identifier counter at its maximum | `Busy`; no binding issued | wrap to a used identifier |
| N20f | CreateOnly commits once into a tombstoned slot that holds deleted versions, then BEGIN or COMMIT twice more on that slot | first commit succeeds and keeps the deleted versions as history; later BEGINs `Access`; history unchanged | one bit for both `created` and `fresh` |
| N20g | after a `Full` COMMIT, RENAME or META on a slot the binding restored, the binding's BEGIN and META on that slot | `Access`; the owner's version stays current and in history, its metadata unchanged | no `last` check |
| N20h | the binding creates a slot from revision 0; the owner commits a version and then DELETEs the slot; the binding BEGINs on the tombstone | `Access`; the owner's version stays in history | the not-present branch applied to a slot the binding has touched |

Equivalent mutants, listed, not tested: dropping the COMMIT re-check of the
BEGIN rule (4.2); `fresh` accumulated instead of assigned (3.2), because with
the `last` check every later COMMIT of the binding on a touched slot has
expected revision `last` and a first COMMIT starts from `fresh` false, so
assignment and accumulation always agree (found by the host implementation's
mutation run, 2 December 2026).

### 7.1 Document grants (host)

`services/volume/tests/bindings.rs`, section "Document grants": the exact
allow-list; every other operation and every other object; older versions; a
save under another name; a read-only grant; a change, a rename and a save in
Files during a save of the app; deletion and a new document in the same slot;
a refused, a replacing and an ended grant; two apps; and a power cut at every
device write of a save, after which the old or the new document exists and no
grant does. For the wire operations: a grant that does not come from Files, an
app that ends another app's grant, malformed requests, and every sender on every
ingress. For the limits of an app: the room that stays free for Files after
every save an app can make, an install of Files during a save of the app, the
half of the token counter, what STAT leaves out, a read-only and an uncertain
service, and the end of a right whose answer was lost
(`sdk/document-session/tests/volume.rs`).

### 7.2 Document grants (native)

`tools/run_window_documents.py` with kernel feature
`test-window-session-documents` starts the desktop with one fixture in the place
of Files and of two document apps, on the links of 5.2. An app opens and saves
the document it got and is refused everything else, also after the right ended
and after Files opened another document in it. While it fills its queue without
a pause, Files saves, init ends the right of the other app, which never reported
ready and ended during a save, and init closes the volume. Init gets two seconds
for both together. The runner then compares the disk with the saved versions. A restart of an app or of the volume service
is not tested, because no image can do either yet (5.3).

## 8. Route

1. This specification; independent AI security reviews 1 to 4 (section 9);
   review 4 approved revision 3.
2. Host implementation in `services/volume` with the tests of section 7. The
   existing volume, archive, install and L2 restore host tests must stay
   unchanged and pass.
3. Native mapping and native N19/N20 in R5/R6 (5.1).

A specification is not an implementation, and a host test is not native
evidence.

## 9. Review record

**Review 1 (2 December 2026, revision 0, independent AI security review, not a
human audit):** REQUEST_CHANGES, 2 required, 4 should-fix, 3 optional. All
findings were checked against the code and applied in revision 1.

| Finding | Class | Disposition |
|---|---|---|
| R4-REV-1 | required | Applied: `created` and `fresh` bits (3.2); BEGIN on a present slot needs `fresh` (4.2); I3 covers tombstone history; N20f |
| R4-REV-2 | required | Applied: create-only session rule before `take()` (4.2); `Full` BEGIN or ABORT ends a create-only session (4.3); I4 lists every end; N20b2, N20b3; N20d states the `Busy` difference (5) |
| R4-REV-3 | should-fix | Applied: binding check before the `handle` and `handle_for` pre-checks (3.3); I6 reworded; N19a extended |
| R4-REV-4 | should-fix | Applied: I5 states `NoSys` beyond `LAST`; classifier test N19-C over every `u16` in both feature builds |
| R4-REV-5 | should-fix | Applied: identifier domain and issuance check (I5); N20c |
| R4-REV-6 | should-fix | Applied: tests stage `Full` sessions first and check `staged(domain)` (7); N20b through both entry points |
| R4-REV-7 | optional | Applied: collection bits removed (3.2) |
| R4-REV-8 | optional | Applied: SHUTDOWN adapter restriction and install never-used rules (1); INSTALL_COLLECTION revision 0 (4.2, 5); "expected to run unchanged" (5) |
| R4-REV-9 | optional | Applied: residual risks (6); identifiers per service instance (3.1, 5) |

Confirmed by review 1: the 4.1 allow-list equals the non-mutating set of
`handle_inner`; the callers need only the permitted operations; the COMMIT
re-check mutant is equivalent.

**Review 2 (2 December 2026, revision 1, delta review by the same independent
AI reviewer, not a human audit):** REQUEST_CHANGES, 1 required, 3
should-fix. It confirmed R4-REV-1 and R4-REV-3 to R4-REV-9 resolved and all
three restore callers working under the rules. All findings were checked
against the code and applied in revision 2.

| Finding | Class | Disposition |
|---|---|---|
| R4-REV2-1 | required | Applied: per-slot `last` revision; BEGIN on a present slot and META require `entry.revision == last` (3.2, 4.2); I3 reworded; N20g |
| R4-REV2-2 | should-fix | Applied (first option): a `Full` BEGIN, legacy or token-bound, replaces any create-only upload or install session before the pre-checks (3.3, 4.3); `Full` ABORT no longer claimed to end it; N20b3 extended |
| R4-REV2-3 | should-fix | Applied (second option): the create-only session rule runs before the `handle` token pre-check (3.3 step 3), so N20b expects `Access` throughout |
| R4-REV2-4 | should-fix | Applied: `Access` also when no session is staged (4.2); case added to N20b |

**Review 3 (2 December 2026, revision 2, delta review by the same independent
AI reviewer, not a human audit):** REQUEST_CHANGES, 1 required, 1 optional.
It confirmed R4-REV2-2 to R4-REV2-4 resolved, found that replacing a
create-only install session leaves no inconsistent state, and found that
`last` keeps all three restore callers working. Both findings were checked
against the code and applied in revision 3.

| Finding | Class | Disposition |
|---|---|---|
| R4-REV3-1 | required | Applied, stricter than proposed: `fresh` is assigned per COMMIT (3.2), and BEGIN on any slot the binding has touched requires `entry.revision == last`, also when the slot is not present (4.2); N20h |
| R4-REV3-opt | optional | Applied: 4.3 states that the `Full` replacement precedes the `handle_for` and global checks |

**Review 4 (2 December 2026, revision 3, delta check by the same independent
AI reviewer, not a human audit):** APPROVE. R4-REV3-1 resolved, no new hole,
all three restore callers work under the rules. Its optional wording finding
(the 3.2 `fresh` and `last` bullets) is applied in the final text of revision 3.
