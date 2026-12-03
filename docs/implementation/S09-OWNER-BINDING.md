# S09 — Owner binding of backup entries (O12) (design specification, draft)

**Status:** revision 2, design draft only. Revision 1 folded in U's answers to
Q2–Q5 of [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321). Revision 2 folds in B's answers: Q1 YES as the direction with
conditions Q1-1 to Q1-6, the route staying closed until B's per-user recovery
design exists ([#610 (B, Q1)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383959569)),
and Q2 and Q5 GO with conditions ([#610 (B, Q2/Q5)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383968158)). It also folds in U's decisions on the two items those answers opened ([#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7384041891)). Nothing in this document is
implemented, and it grants no capability. The kickoff is on
[#610 (issuecomment-7382963102)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7382963102).
The S parts below are S's interface decisions, marked *[S decision]*. Parts
that belong to B (trust) or U (identity and user meaning) stay
*[proposed]* until B or U answers on #610. Silence is not approval.

**Scope.** This document completes the open O12 items of
[S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) (3.3 "Owner
principal", 8.1 O12) and the owner hook of
[S09-CATALOG-V2.md](S09-CATALOG-V2.md) section 7. It covers:

- the catalog field and how the service receives it;
- the access checks of BIND, LIST, META and DELETE per owner;
- the remembered VERIFY permission;
- the recovery route after loss of the owner profile.

It does not change the kernel session record. It does not define the
issuer, the session plumbing or the durable revocation flow; those remain
runtime integration items, as stated in
[S09-CATALOG-V2.md](S09-CATALOG-V2.md) section 1.

**Non-claim.** The owner ID is an access-control input at the destination
service. It is not evidence of encryption. It gives no confidentiality
against a party that reads the device directly: the v1 archive is plaintext
([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 8.1 O12;
[ENCRYPTED-OBJECT-STORAGE.md](ENCRYPTED-OBJECT-STORAGE.md) 1 and 5).

## 1. Roles (O12)

| Role | Holder |
|---|---|
| Result owner, executor, PR owner | S |
| Interface decider: catalog, wire fields, service-side checks | S |
| Interface decider: identity source towards dialog, portal and facility (C2); user meaning of orphaned and unowned entries | U |
| Interface decider: trust conditions (issuer, recovery of the ID, administrator right) | B |
| Kernel | K, not involved while the kernel session record stays unchanged |

## 2. Already fixed (not reopened)

- **Catalog field.** Catalog v2 has an owner table of 16 opaque 16-byte IDs,
  one per record. All-zero means unowned, including a v1 entry normalised
  during upgrade ([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.1, 7). V1 put this
  binding into the single v2 migration, so there is no v3.
- **Issuer** ([#564, B](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7222108051)).
  B's profile and keyring side mints the ID once, at profile creation, from
  the kernel entropy capability. The ID is never all-zero, never derived from
  a name, password, key or TPM, never a secret, and never key-derivation
  input. It is never reissued: removal tombstones it.
- **Session source** ([#564, U](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7227275832)).
  Only the authenticated session supplies the ID, and an app cannot name or
  replace it. Without an authenticated session nothing is sealed. B's #564
  answer named -28 `NOT_AUTHENTICATED` (allocated by H) for the portal's SEAL
  path; section 3 records that it has no user in this design.
- **Equality only.** The service compares the ID for equality (V6, V8). The
  ID confers no authority on its own.
- **Removal order.** Revoke remembered VERIFY consent for the ID at the
  destination first, then tombstone the ID. A missing or unconfirmed
  revocation is never presented as completed. Because this design fixes the
  ID at BIND (section 3), the same step also UNBINDs every lane whose binding
  carries the ID before the tombstone exists (B, Q5-3).

## 3. One source per operation *[S decision]*

The owner ID reaches the service in exactly one place: the **BIND** of an
operation lane (op 9), for export, verify and restore alike.

- The trusted dialog issues BIND on the control lane. It reads the ID from
  the authenticated session of the profile for which it is acting. The
  portal never handles the ID, and no app can reach the control lane
  ([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 4.1).
- **Identity source (U, Q3, *[decided by U]*).** The dialog obtains the ID
  from the trusted session service, keyed by the kernel-attested `user_id`
  of the requesting session principal (A03). It never uses a `user_id`
  supplied by a portal, an app or a dialog field, and never "the foreground
  session"; with fast user switching, each Active session binds only its own
  ID. The session service answers only for an Active session: a Locked,
  Suspended or signed-out session, or a tombstoned ID, yields no ID, and the
  dialog fails closed ("Ontgrendel je account om je back-ups te gebruiken.").
  Outside the test profile the dialog never falls back to all-zero. No new
  kernel field is needed.
- **Named account (U, Q5 condition).** Every dialog that issues a BIND
  (export, verify, restore) names the account it acts for, for example
  "Back-up van <profielnaam>". A BIND under a remembered VERIFY permission
  names it in its notification.
- The service stores the ID in the lane binding
  `{operation, entry ID, grant generation, portal process ID, owner ID}`
  (extending 3.3 item 2 and 4.3).
- **SEAL** writes the export binding's owner ID into the owner table in the
  same commit as the record. The SEAL wire form stays as in
  [S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4: no owner field in SEAL, so no
  portal request names an owner.
- **Control lane only (B, Q5-1).** An owner-bearing BIND exists only on the
  control lane, because BIND is permitted only there
  ([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 4.1). An
  operation lane can neither set nor change an owner.
- **Fixed for the binding's life (B, Q5-2).** The owner ID of a lane binding
  changes only through UNBIND followed by a BIND with a higher generation
  (`Busy` and `Stale` as on `main`).
- **Removal, sign-out and lock (B, Q5-3).** Removal UNBINDs every lane bound
  to the ID before the tombstone (section 2). The dialog issues no BIND for
  an ID unless its session is Active; B adopts U's Q3 conditions 1 and 2 as
  trust conditions. User meaning decided by U
  ([#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7384041891)):
  - **Lock** follows [S09-ACTIVATION-CONSENT.md](S09-ACTIVATION-CONSENT.md)
    8.1: no new SEND; pending and queued units are cancelled; the current
    atomic unit finishes only if it needs no further key use or source read
    after the lock event, and otherwise aborts; then UNBIND; no automatic
    resume. After unlock the user sees the 9.5 message, and resuming needs a
    new grant in the dialog. A remembered VERIFY issues no BIND while Locked;
    it runs at its next trigger after unlock, and the lock does not count as
    a failure.
  - **Sign-out** UNBINDs the profile's lanes like removal (the lock rule plus
    no later resume in this session). With a bound lane, the trusted sign-out
    flow first says: "Er loopt nog een back-up naar {label}. Als je je
    afmeldt, stopt die. Back-ups die al klaar zijn, blijven bewaard." ("A
    backup to {label} is still running. If you sign out, it stops. Backups
    that already finished are kept.") and offers "Wachten" (Wait) and "Toch
    afmelden" (Sign out anyway). Shutdown and a forced sign-out skip the
    question, never the UNBIND. At the next sign-in, the backup view shows:
    "De back-up naar {label} is gestopt omdat je je afmeldde." ("The backup
    to {label} stopped because you signed out.") An export that did not SEAL
    is never shown as a backup.
- **-28 `NOT_AUTHENTICATED` (B, Q5-5).** With the ID fixed at BIND, the SEAL
  path no longer checks a session: SEAL without a bound export lane is
  already `Access` -5, and the dialog issues no BIND without an Active
  session. S therefore records -28 as unused by the destination service in
  this design. The allocation stays H's; S requests no change to it.

**Change against the earlier wording.** [S09-CATALOG-V2.md](S09-CATALOG-V2.md)
section 7 and B's answer on #564 say "the portal passes the ID in SEAL". This
design moves the hand-over from the portal (export lane) to the trusted
dialog (control lane, BIND). The trust property B and U fixed is unchanged:
the ID still comes only from the authenticated session, and an app still
cannot set it. The ID now moves into the component that already decides
every other field of the grant, and the portal no longer handles it. (The
dialog holds the control lane, which carries more destination authority than
a portal lane; the gain is fewer components touching the ID, not fewer
rights.) U agreed (Q5, [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321)); B gave GO (Q5), replacing item 2 of B's #564 answer.
Items 1 (issuer), 3 (unowned value) and 5 (equality only) of that answer
stand.
The section 7 sentence is aligned in a later catalog-v2 edit once this
draft is accepted, so that the two files do not diverge in flight.

## 4. Wire changes at feature level 2 *[S decision]*

The wire version stays 1. A portal or dialog uses these forms only when INFO
reports feature level 2 ([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 3.4). A v1
service answers the longer forms `Invalid` -1 at check 2, because its field
rules require the v1 lengths.

| Op | v1 form | Feature level 2 form |
|---|---|---|
| 9 BIND | `length` 16: destination ID | `length` 16 or 32. With 32: destination ID (0..16), then owner ID (16..32). A `length` 16 BIND has owner ID all-zero |
| 2 LIST | `length` 0 | `length` 0 or 16. With 16: owner filter (control lane only; on an operation lane `length` 16 is `Invalid` -1) |
| 13 META | — | as LIST |
| 12 DELETE | — | `length` 16: requester owner ID; `count` = origin 1, 2 or 3 (section 6) |

The check-2 field-rule table of
[S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 2.2 gains these
lengths; no other field changes.

## 5. Access checks *[S decision]*

All owner checks are operation checks after check 7, like DELETE's existing
owner check ([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4). They issue no
device request and change no state when they refuse.

**BIND.** The owner refusal comes after the existing BIND refusals
(`Stale`, `NoDevice`, `NotFound`, `Busy`):

- an export BIND (operation 1) records the owner ID and checks nothing more;
- a verify or restore BIND (operations 2, 3) returns `Access` -5 when the
  bound owner ID differs from the entry's owner ID;
- outside the explicit test profile (O4 (c), `DEST:ID:TEST-ONLY`), a BIND
  whose owner ID is all-zero returns `Access` -5 for every operation.

Consequences:

- A profile can verify or restore only its own entries.
- In a production build, an unowned entry (v1 or migrated) can never be
  verified or restored. It can be removed only by DELETE (section 6).
- In the test profile, a `length` 16 BIND binds owner zero. Zero equals the
  owner of every unowned entry, so the single-profile R5 and R6 fixtures keep
  their v1 behaviour unchanged.

**Operation lanes: LIST and META.** An operation lane already sees only its
bound entry ([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 2.3,
LIST row). That entry has the bound owner (BIND above), so the scoping
already holds and needs no new rule.

**Control lane: LIST and META.** With a 16-byte owner filter, LIST and META
return only records whose owner ID equals the filter. The cursor rule is
unchanged: a cursor is a record index, and filtered records are skipped like
records that are not visible. Without a filter, the control lane sees all
records, as in v1 (for LIST only in the test profile, see below). The
trusted dialog always sends the requesting profile's
filter.

- **No unfiltered LIST in production (B, Q2-3; S decision).** LIST is the
  only form that carries labels. Outside the explicit test profile
  (`DEST:ID:TEST-ONLY`), the service refuses a control-lane LIST without a
  filter with `Access` -5, as an operation check after check 7. The
  administrator view uses META, which has no label field (section 6). An
  unfiltered META stays permitted. The service refusal is chosen over a
  dialog-only rule, so that the property does not depend on dialog code.

The control-lane holder is the trusted dialog, so the service filter is
defence in depth, not the trust boundary. What stays visible across profiles
on a shared destination is listed below; labels, times and verify state of
another profile's entries are not visible.

- The cursor values are record indices. Gaps between returned indices
  reveal that other entries exist.
- INFO reports the number of sealed entries and the free sectors of the
  whole destination.

## 6. DELETE and the administrator *[S decision on the wire; right GO by U and B, Q2]*

DELETE carries the requester's owner ID in its 16 data bytes. Its owner check
closes the open item of [S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4 and runs
last in DELETE's refusal order, after the bound-lane `Busy`:

| Origin | Meaning | Owner check | V6 guard (section 6 of catalog v2) |
|---|---|---|---|
| 1 | user confirmed this entry in the trusted dialog | entry owner = requester, else `Access` -5 | not refused; the dialog warns |
| 2 | retention policy | entry owner = requester (the profile whose rule runs), else `Access` -5 | applies: refuses the requester's last verified `sealed` record |
| 3 | administrator space management *[GO, Q2]* | requester owner ID must be all-zero, else `Invalid` -1; any entry owner | not refused; the dialog warns |

- Origin 3 is the dialog's claim, issued only after the administrator
  password prompt in the trusted system window (PROFILES-AND-USERS.md,
  "Administrator actions"). Like the origin of catalog v2 section 6, it
  protects against wrong policy code, not against a compromised dialog.
- An all-zero requester with origin 1 or 2 is `Invalid` -1, so origin 3 is
  the only route to unowned or orphaned entries.
- The administrator view uses META without a filter. It shows entry ID, time
  and state, never labels. LIST without a filter is not offered to the
  administrator (U, Q4), and the service refuses it in production
  (section 5, B Q2-3). This follows the administrator rule
  of [PROFILES-AND-USERS.md](PROFILES-AND-USERS.md): the administrator may
  wipe a user and their data, but may not read content or document names.
  U agreed on the user meaning (Q2, [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321)). B gave GO on the trust side
  (Q2): origin 3 stays inside the administrator's right to wipe a user and
  remove NAS copies, so it is not a broadening.
- **Origin 3 is the only administrator route (B, Q2-1).** The administrator
  gets no RESTORE, VERIFY or READ, and no label or document name, over
  another profile's entries or any orphaned class.
- **Fresh elevation per confirmation (B, Q2-2).** Each origin-3 DELETE
  confirmation follows its own administrator prompt in the trusted system
  window and lists the entries it removes by entry ID, time and class. There
  is no standing, remembered or session-wide origin-3 permission.
- **Owner notice (U requirement, before R8).** An entry that an
  administrator removed is never shown to its owner as if it never existed.
  The owner's next backup view says that an administrator removed N
  backups, without names. This needs no wire change; section 6.2 defines
  the mechanism.
- **Honest limit (B, Q2-4).** Origin 3 with an all-zero requester is the
  dialog's claim; the service cannot tell an administrator from a
  compromised dialog. The owner notice is a transparency property towards
  the owner. It is not a guarantee against an administrator who controls the
  device and can also erase the registry, and no document may present it as
  one.

### 6.1 Classes in the administrator view *[decided by U, Q4]*

The service distinguishes only all-zero from nonzero. The dialog derives the
class from the profile registry of this device:

- **How the dialog learns the class without an owner field *[S decision]*.**
  META carries no owner field ([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4).
  The administrator view first reads META without a filter for the set of
  all entry IDs. It then reads META with the all-zero filter (*unowned*) and
  with each tombstoned ID of the registry (*removed*). The entry IDs left
  over are *unknown*. Entries of a live profile of this device are not
  classified as orphaned; they are omitted from the orphaned classes, which
  needs one filtered META per live ID. Every pass restarts at cursor 0 and
  pages to the end. If INFO's sealed-entry count changes between the first
  and the last pass, or a DELETE ran in between (REMOVE moves indices,
  catalog v2 5.4 "Cursors"), the dialog discards the result and starts
  again. This needs no wire change; the cost is one META pass per known ID,
  with at most 16 entries per destination.

| Class | Condition | Copy (Dutch; English for the record) |
|---|---|---|
| unowned | owner ID all-zero | "Back-up zonder eigenaar (oude of testversie)" ("Backup without an owner (old or test version)") |
| removed | owner ID tombstoned in this registry | "Back-up van een verwijderd account" ("Backup from a removed account") |
| unknown | nonzero owner ID that this registry does not know (a reinstall without the recovery key, or a destination moved from another device) | "Back-up van een account dat niet op dit apparaat bestaat" ("Backup from an account that does not exist on this device") |

- All three classes appear only in the administrator view (META without a
  filter: entry ID, time and state, never labels). Only DELETE is offered,
  after the administrator prompt. A standard user never sees another
  profile's entries or orphaned entries.
- The DELETE confirmation for *removed* and *unknown* says: "Deze back-up
  hoort bij een account dat hier niet (meer) bestaat. Verwijderen kan niet
  ongedaan worden." ("This backup belongs to an account that does not (or
  no longer) exist here. Deleting cannot be undone.") Because of Q1-4 the
  user meaning of both classes is the same (U,
  [#610](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7384041891)).
  Only in a build with the implemented recovery route (section 8, Q1-5)
  does it add, for both classes: "Iemand kan deze back-up nog terugzetten
  met de herstelsleutel van dat account." ("Someone may still restore this
  backup with that account's recovery key.") *Unowned* keeps the ordinary
  irreversible-delete warning.
- Unowned entries are never restorable in a production profile. Activation
  is TEST-only until the B02 cold-rollback anchoring (#743), so no production
  profile has legitimate v1 entries.

### 6.2 Owner notice mechanism *[S decision; user meaning decided by U, Q2]*

The notice is kept by the trusted dialog in the profile registry of this
device, not by the destination service.

- **Record before DELETE.** Before it sends an origin-3 DELETE for an entry
  of a profile that is live on this device (the entry appears in that
  profile's filtered META pass of 6.1), the administrator flow adds a
  notice record `{destination ID, entry ID}` to that profile's registry
  record. The records form a set keyed by that pair: a record is added only
  if it is absent, acknowledged or not, so an origin-3 DELETE retried after
  `Unknown`, or resumed on a `deleting` entry, is counted once (B n1 on
  #811). Entries of the *unowned*, *removed* and *unknown* classes have no
  live owner here, so no notice is recorded for them.
- **Count on view.** The owner's next backup view for that destination reads
  META with the owner's filter. A notice record counts once towards N when
  its entry ID is absent, or present in state `deleting`: from MARK onward
  the entry can no longer be bound and its bytes may already be zeroed
  (catalog v2 5.6 steps 1 and 2), and a `deleting` record never returns to
  `sealed` (catalog v2 5.3, UPGRADE refused). The view shows "an
  administrator removed N backups", without names, and the owner
  acknowledges it. An acknowledged record whose entry is absent is then
  removed. An acknowledged record whose entry is still `deleting` stays in
  the set, marked acknowledged: it no longer counts towards N, it keeps the
  pair present so that a resumed origin-3 DELETE of that entry adds no
  second record, and it is removed silently once a later view finds the
  entry absent. A notice record is dropped silently only when its entry is
  present in state `sealed` (the DELETE failed before MARK or never ran),
  because nothing was removed. A notice record is never dropped while its
  entry is `deleting` (B C1 on #811). Whether the view words a `deleting` entry differently
  from an absent one is user meaning and U's decision; until U decides,
  both count as removed.
- **Own DELETE.** When the owner's own origin-1 DELETE of an entry succeeds,
  the dialog drops that entry's notice record, if any, so that the view never
  attributes the owner's own removal to an administrator (B n2 on #811).
- **Why record first.** If the device stops after the MARK commit (catalog
  v2 5.6 step 1) and before any later step, the notice survives. Recording
  after the DELETE could lose it; counting on view never reports an entry
  that is still `sealed`.
- **Not covered.** A notice for a destination that is not attached when the
  owner looks is counted at the next view with that destination attached.
  The recovery route of section 8 does not carry notice records. As section
  6 (Q2-4) states, an administrator who controls the device can also erase
  the registry, so the notice is a transparency property, not a guarantee.

## 7. Remembered VERIFY *[S decision within 3.3]*

The remembered permission record already names an owner
([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 3.3 item 1).

- A BIND issued under a remembered VERIFY permission carries that record's
  owner ID.
- The dialog issues such a BIND only while that profile has an Active session.
- A remembered permission whose owner ID has been tombstoned is void. The
  removal order of section 2 revokes it before the tombstone exists.

## 8. Restore after loss of the owner profile *[direction accepted by B, Q1; route closed]*

This is the constraint that drives the design. After a reinstall, or after
the profile store is lost, a new profile has a new ID. Every entry of the old
profile is then orphaned exactly when the backup is needed.

- **Direction (B, Q1: YES).** The owner ID is part of the profile state that
  the recovery key restores ([PROFILES-AND-USERS.md](PROFILES-AND-USERS.md),
  "Recovery"). A reinstall plus the recovery key re-instates the same ID from
  the recovery record, and BIND then succeeds for that profile's entries.
  B's conditions bind any design or implementation of the route:
  - **Q1-1. Re-instate, never recompute.** The issuer rules of section 2
    stand. The ID is read back from a record authenticated under the
    recovery secret; it is never derived from a key, password or the TPM,
    and never used as KDF input.
  - **Q1-2. Entitlement from the recovery secret, not from the ID.** The ID
    is not a secret and the v1 destination stores it in plaintext. The route
    never accepts an ID from the destination (owner table, catalog, INFO or
    META), a dialog field, the administrator or another device's registry. A
    record that opens under a presented secret is not enough either: the
    route must prove possession of the secret that was bound to that ID
    before the loss (FR-S02 applied to the owner ID).
  - **Q1-3. Record location open.** Where the record survives once the
    profile store is gone, and its verifier, are part of B's per-user key and
    recovery design. Any catalog field that design needs is S's interface.
  - **Q1-4. One live holder.** The route refuses an ID that the target
    registry holds as live or as tombstoned. Residual accepted by B: a
    reinstall also loses the registry and its tombstones, so a recovery-key
    holder can re-instate a removed account's ID on a fresh installation and
    regain the entries that nobody DELETEd. These are that account's own
    backups; origin-3 DELETE removes them.
  - **Q1-5. No claim before the route exists.** Until the route is
    implemented with negative tests, no document, dialog or evidence claims
    restore after profile loss.
  - **Q1-6. No other claim route.** No administrator re-assignment, no import
    of a foreign ID and no escrow.
- **Route closed.** Per-user key state does not exist yet. B01 has two fixed
  key domains, and B02 holds one `master[32]` per volume
  ([PROFILES-AND-USERS.md](PROFILES-AND-USERS.md), status table). The route
  therefore stays closed until B's per-user recovery design exists. This is
  not an owner item unless that design needs a holder other than the user's
  own devices or media.
- **P04 B6 is separate.** The cross-installation identity is the owner ID,
  re-instated only through this route. The kernel `user_id` is unique only
  within one installation (A03 6); P04 B6 (a retained NAS `NOSUSER1` record
  matched by `user_id`) stays a P open item.
- **TEST label.** In every current profile the recovery secret is a public
  TEST constant ([B01-KEYRING-LOCK.md](B01-KEYRING-LOCK.md) 4, F2). Any
  native evidence of this route in a TEST profile carries that label and
  claims no confidentiality.
- **Reinstall hint (U, Q4 item 4).** If a profile has no own entries on a
  destination whose INFO reports sealed entries, the restore dialog says:
  "Op deze bestemming staan back-ups die niet bij dit account horen." It
  reveals no count, label or time of other entries. Until the route above is
  implemented (Q1-5), the dialog says only that these backups cannot be
  restored with this account. The sentences "Heb je Baryon opnieuw
  geïnstalleerd? Herstel dan je account met je herstelsleutel om je eigen
  back-ups weer te zien." ship only with the implemented route.
- **Without recovery.** If the recovery key is lost too, the entries stay
  orphaned. They can only be removed by the administrator (origin 3). This
  matches the no-escrow rule of
  [ENCRYPTED-OBJECT-STORAGE.md](ENCRYPTED-OBJECT-STORAGE.md) 5.

## 9. Open questions (answers on #610)

- **B, Q1.** Answered by B: YES as the direction, with conditions Q1-1 to
  Q1-6; the route stays closed until B's per-user recovery design exists
  (section 8).
- **B with U, Q2.** Answered: U GO with the owner notice; B GO with Q2-1 to
  Q2-4 (sections 5 and 6).
- **U, Q3 (C2).** Answered by U: section 3, identity source.
- **U, Q4.** Answered by U: section 6.1 and the reinstall hint of section 8.
- **B and U, Q5.** Answered: U GO with the named-account condition; B GO
  with Q5-1 to Q5-5 (sections 2 and 3).
- **U, after B's answers.** Decided by U: *removed* gets the same DELETE
  warning as *unknown*, without the recovery-key sentence until the route
  exists (section 6.1); lock follows ACTIVATION-CONSENT 8.1, and sign-out
  UNBINDs with a sign-out warning and a stop notice (section 3).

## 10. Negative test matrix (proposed rows)

The rows use a document-local prefix, as in catalog v2, so that they do not
collide with the N rows of the destination service.

| Row | Case | Expected |
|---|---|---|
| N-O12-1 | verify and restore BIND by owner B of an entry sealed by owner A | `Access` -5; no binding; the lane stays unbound; the high-water generation is unchanged |
| N-O12-2 | production build: BIND with `length` 16, and with `length` 32 and an all-zero owner, for each operation | `Access` -5 for every operation |
| N-O12-3 | test profile: `length` 16 BIND to an unowned entry | Ok; same result as the v1 fixture |
| N-O12-4 | export by A, SEAL, reboot, then META with filter A and with filter B | the entry appears under A only; the owner table holds A after the reboot |
| N-O12-5 | control-lane LIST with filter B over a catalog with A, B, A, B records | only B's records; cursors skip A's indices; no label of A in any reply |
| N-O12-6 | DELETE origin 1 and 2 by B of A's entry; origin 3 with a nonzero requester; origin 1 with a zero requester | `Access` -5, `Access` -5, `Invalid` -1, `Invalid` -1; no device request |
| N-O12-7 | operation lane: LIST or META with `length` 16 | `Invalid` -1 at check 2 |
| N-O12-8 | v1 service: BIND `length` 32, LIST `length` 16 | `Invalid` -1 at check 2 |
| N-O12-9 | dialog acting for session A passes session B's `user_id` | the owner ID of A is bound, or the request is refused; B's ID is never bound (dialog and session-service model) |
| N-O12-10 | requesting session Locked, Suspended or signed out | no owner ID; no BIND is issued; no all-zero fallback outside the test profile |
| N-O12-11 | administrator view over unowned, removed and unknown entries | each shows its class copy and only DELETE; *removed* and *unknown* share the "niet (meer) bestaat" confirmation; the recovery-key sentence appears for *removed* and *unknown* only in a build with the recovery route, and for no class in a build without it; no label or document name appears for any class |
| N-O12-12 | recovery with secret S_B and a record that names A's ID *[pending B's recovery design]* | no ID is re-instated; no BIND for A's entries follows |
| N-O12-13 | recovery of an ID that the registry holds as live or as tombstoned *[pending B's recovery design]* | refused; the registry is unchanged |
| N-O12-14 | BIND with `length` 16 or 32 on an operation lane | `Access` -5 at check 6; no binding; the owner table is unchanged |
| N-O12-15 | export lane bound for A; A is removed; the lane then sends SEAL | `Access` -5 because the lane is unbound; no record carries A's ID |
| N-O12-16 | production build: control-lane LIST without a filter | `Access` -5; no reply data; an unfiltered META is still answered without labels |
| N-O12-17 | administrator view over unowned, removed, unknown and live entries; a DELETE runs between two META passes | each entry lands in exactly one class or is omitted (live); the changed count or DELETE makes the dialog discard and restart; no class is derived from a field the reply does not carry |
| N-O12-18 | administrator origin-3 DELETEs, in two fixtures because catalog v2 5.2 allows at most one `deleting` record. Fixture 1, three of A's entries: (1) completes; (2) fails before MARK; (3) the device stops after MARK and before REMOVE; the DELETE of (1) retried after an `Unknown` reply; A's view; A acknowledges; the administrator resumes the DELETE of (3), which completes; A's view again. Fixture 2, one of A's entries: (4) the erase fails (`Io` or `Unknown`, 5.6 step 2) and the record stays `deleting`; A's view; A acknowledges; the administrator retries the DELETE of (4) and it fails again; A's view. Separately, A's own origin-1 DELETE of an entry with a notice record | fixture 1: three notice records exist before the DELETEs and neither retry adds one; the first view reports N = 2 (the absent entry (1) and the `deleting` entry (3)); the record of the still-`sealed` entry (2) is dropped without a report; after the acknowledgement only (3)'s record remains, marked acknowledged; the second view reports N = 0 and removes it; fixture 2: the first view reports N = 1; after the acknowledgement (4)'s record remains, marked acknowledged; the retry adds none; the second view reports N = 0 and keeps the record while (4) is `deleting`; A's own DELETE drops its record and adds nothing to N; no notice for unowned, removed or unknown entries |

All rows are host-model rows first. Native rows follow the catalog-v2 route
([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 10).

## 11. Route

1. B answered Q1, Q2 and Q5 on #610 and U answered Q2–Q5; U's two open
   items of section 9 remain.
2. S aligns [S09-CATALOG-V2.md](S09-CATALOG-V2.md) section 7, the 5.4
   DELETE row, and the 2.2 field-rule table of
   [S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) with the accepted
   answers, including the 4.1 row "Selection (dialog): LIST (all)", which
   needs the owner filter in production (section 5; B nit on
   [#610](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7384043803)).
3. The catalog-v2 codec and service implementation carry these checks in
   the single v2 migration (V1).
4. R7 and the R8 activation stay blocked on this design, as before
   ([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 8.2).
