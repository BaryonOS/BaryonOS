# S09 — Owner binding of backup entries (O12) (design specification, draft)

**Status:** revision 1, design draft only. Revision 1 folds in U's answers to
Q2–Q5 of [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321); B's answers to Q1, Q2 and Q5 are pending. Nothing in this document is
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
  replace it. Without an authenticated session nothing is sealed (B: -28
  `NOT_AUTHENTICATED`, allocated by H).
- **Equality only.** The service compares the ID for equality (V6, V8). The
  ID confers no authority on its own.
- **Removal order.** Revoke remembered VERIFY consent for the ID at the
  destination first, then tombstone the ID. A missing or unconfirmed
  revocation is never presented as completed.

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
  [S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4: no owner field in SEAL.

**Change against the earlier wording.** [S09-CATALOG-V2.md](S09-CATALOG-V2.md)
section 7 and B's answer on #564 say "the portal passes the ID in SEAL". This
design moves the hand-over from the portal (export lane) to the trusted
dialog (control lane, BIND). The trust property B and U fixed is unchanged:
the ID still comes only from the authenticated session, and an app still
cannot set it. The trusted component that touches the ID is now one with
fewer rights. U agreed (Q5, [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321)); B's confirmation is pending.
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
records, as in v1. The trusted dialog always sends the requesting profile's
filter; the unfiltered form is for the administrator view only (section 6,
Q2).

The control-lane holder is the trusted dialog, so the service filter is
defence in depth, not the trust boundary. What stays visible across profiles
on a shared destination is listed below; labels, times and verify state of
another profile's entries are not visible.

- The cursor values are record indices. Gaps between returned indices
  reveal that other entries exist.
- INFO reports the number of sealed entries and the free sectors of the
  whole destination.

## 6. DELETE and the administrator *[S decision on the wire; right proposed, Q2]*

DELETE carries the requester's owner ID in its 16 data bytes. Its owner check
closes the open item of [S09-CATALOG-V2.md](S09-CATALOG-V2.md) 5.4 and runs
last in DELETE's refusal order, after the bound-lane `Busy`:

| Origin | Meaning | Owner check | V6 guard (section 6 of catalog v2) |
|---|---|---|---|
| 1 | user confirmed this entry in the trusted dialog | entry owner = requester, else `Access` -5 | not refused; the dialog warns |
| 2 | retention policy | entry owner = requester (the profile whose rule runs), else `Access` -5 | applies: refuses the requester's last verified `sealed` record |
| 3 | administrator space management *[proposed, Q2]* | requester owner ID must be all-zero, else `Invalid` -1; any entry owner | not refused; the dialog warns |

- Origin 3 is the dialog's claim, issued only after the administrator
  password prompt in the trusted system window (PROFILES-AND-USERS.md,
  "Administrator actions"). Like the origin of catalog v2 section 6, it
  protects against wrong policy code, not against a compromised dialog.
- An all-zero requester with origin 1 or 2 is `Invalid` -1, so origin 3 is
  the only route to unowned or orphaned entries.
- The administrator view uses META without a filter. It shows entry ID, time
  and state, never labels. LIST without a filter is not offered to the
  administrator (U, Q4). This follows the administrator rule
  of [PROFILES-AND-USERS.md](PROFILES-AND-USERS.md): the administrator may
  wipe a user and their data, but may not read content or document names.
  U agreed on the user meaning (Q2, [#610 (U)](https://github.com/BaryonOS/BaryonOS/issues/610#issuecomment-7383201321)); B's trust answer is
  pending.
- **Owner notice (U requirement, before R8).** An entry that an
  administrator removed is never shown to its owner as if it never existed.
  The owner's next backup view says that an administrator removed N
  backups, without names. This needs no wire change. S defines the
  mechanism before R8 production activation; it does not block this design.

### 6.1 Classes in the administrator view *[decided by U, Q4]*

The service distinguishes only all-zero from nonzero. The dialog derives the
class from the profile registry of this device:

| Class | Condition | Copy (Dutch; English for the record) |
|---|---|---|
| unowned | owner ID all-zero | "Back-up zonder eigenaar (oude of testversie)" ("Backup without an owner (old or test version)") |
| removed | owner ID tombstoned in this registry | "Back-up van een verwijderd account" ("Backup from a removed account") |
| unknown | nonzero owner ID that this registry does not know (a reinstall without the recovery key, or a destination moved from another device) | "Back-up van een account dat niet op dit apparaat bestaat" ("Backup from an account that does not exist on this device") |

- All three classes appear only in the administrator view (META without a
  filter: entry ID, time and state, never labels). Only DELETE is offered,
  after the administrator prompt. A standard user never sees another
  profile's entries or orphaned entries.
- The DELETE confirmation for *unknown* adds: "Iemand kan deze back-up nog
  terugzetten met de herstelsleutel van dat account. Verwijderen kan niet
  ongedaan worden." ("Someone may still restore this backup with that
  account's recovery key. Deleting cannot be undone.") *Removed* and
  *unowned* keep the ordinary irreversible-delete warning.
- Unowned entries are never restorable in a production profile. Activation
  is TEST-only until the B02 cold-rollback anchoring (#743), so no production
  profile has legitimate v1 entries.

## 7. Remembered VERIFY *[S decision within 3.3]*

The remembered permission record already names an owner
([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 3.3 item 1).

- A BIND issued under a remembered VERIFY permission carries that record's
  owner ID.
- The dialog issues such a BIND only while that profile has an Active session.
- A remembered permission whose owner ID has been tombstoned is void. The
  removal order of section 2 revokes it before the tombstone exists.

## 8. Restore after loss of the owner profile *[proposed; B Q1]*

This is the constraint that drives the design. After a reinstall, or after
the profile store is lost, a new profile has a new ID. Every entry of the old
profile is then orphaned exactly when the backup is needed.

- **Proposal.** The owner ID is part of the profile state that the recovery
  key restores ([PROFILES-AND-USERS.md](PROFILES-AND-USERS.md), "Recovery").
  A reinstall plus the recovery key re-creates the same ID, and BIND then
  succeeds for that profile's entries. There is no other claim route in v1:
  no administrator re-assignment, and no import of a foreign ID.
- **Dependency.** Per-user key state does not exist yet. B01 has two fixed
  key domains, and B02 holds one `master[32]` per volume
  ([PROFILES-AND-USERS.md](PROFILES-AND-USERS.md), status table). This route
  therefore needs B's profile-recovery design. Until then the recovery
  scenario is open, and no document may claim restore after profile loss.
- **TEST label.** In every current profile the recovery secret is a public
  TEST constant ([B01-KEYRING-LOCK.md](B01-KEYRING-LOCK.md) 4, F2). Any
  native evidence of this route in a TEST profile carries that label and
  claims no confidentiality.
- **Reinstall hint (U, Q4 item 4).** If a profile has no own entries on a
  destination whose INFO reports sealed entries, the restore dialog says:
  "Op deze bestemming staan back-ups die niet bij dit account horen. Heb je
  Baryon opnieuw geïnstalleerd? Herstel dan je account met je herstelsleutel
  om je eigen back-ups weer te zien." It reveals no count, label or time of
  other entries. If B answers Q1 "no", the second and third sentences are
  dropped, and the dialog says only that these backups cannot be restored
  with this account.
- **Without recovery.** If the recovery key is lost too, the entries stay
  orphaned. They can only be removed by the administrator (origin 3). This
  matches the no-escrow rule of
  [ENCRYPTED-OBJECT-STORAGE.md](ENCRYPTED-OBJECT-STORAGE.md) 5.

## 9. Open questions (answers on #610)

- **B, Q1.** Is the owner ID part of the state the recovery key restores
  (section 8)? Proposed: yes.
- **B with U, Q2.** Does the administrator get only DELETE (origin 3) over
  another profile's entries, never labels, RESTORE or VERIFY? U: GO, with
  the owner notice of section 6. B: pending.
- **U, Q3 (C2).** Answered by U: section 3, identity source.
- **U, Q4.** Answered by U: section 6.1 and the reinstall hint of section 8.
- **B and U, Q5.** The hand-over moves from the portal (SEAL) to the trusted
  dialog (BIND) in section 3. U: GO, with the named-account condition.
  B: pending.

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
| N-O12-11 | administrator view over unowned, removed and unknown entries | each shows its class copy and only DELETE; only the *unknown* DELETE confirmation carries the recovery-key warning; no label or document name appears for any class |

All rows are host-model rows first. Native rows follow the catalog-v2 route
([S09-CATALOG-V2.md](S09-CATALOG-V2.md) 10).

## 11. Route

1. B answers Q1, Q2 and Q5 on #610 (U answered Q2–Q5).
2. S aligns [S09-CATALOG-V2.md](S09-CATALOG-V2.md) section 7, the 5.4
   DELETE row, and the 2.2 field-rule table of
   [S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) with the accepted
   answers.
3. The catalog-v2 codec and service implementation carry these checks in
   the single v2 migration (V1).
4. R7 and the R8 activation stay blocked on this design, as before
   ([S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) 8.2).
