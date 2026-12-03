# S09 — Per-user activation consent through the trusted dialog (design specification)

**Status: design specification, revision 0 (2 December 2026). Nothing in this
document is implemented, built or tested. The route is TEST-only.** It
specifies the consent flow that the project owner assigned to U in
ADR-S09-R8-REVIEW-ACTIVATION-20261202 (owner decision S09-R8, issue #610,
issuecomment-7349434468): opt-in activation per user through the trusted
dialog, with no silent or automatic activation, and with consent that is
explicit, scoped, revocable and understandable for consumers worldwide.

It is written against **ADR-S09-CONSENT-ROUTE-20261202**, which is *proposed*
on draft PR #743 (head `e2ba92a0`) and not yet accepted. Until that ADR is
accepted, every rule here that depends on it is a proposal. Production
activation stays an owner-only decision (section 12).

**Owner and review.** U owns this document and the dialog-facing behaviour. S
owns [S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) and the
consent-store anchor contract (its section 3.4, on draft PR #747, head
`0d0283ad`); U proposes changes there as review comments only. B reviews
sections 5, 6, 7 and 8; K reviews sections 4 and 7; S reviews sections 3, 5,
6 and 11. A review by another AI session is not a human audit.

Markers: *[decided]* names its decision record; *[proposed]* is a proposal of
this document; *[open]* is unresolved and listed in section 13;
*[unproven]* is an assumption without evidence.

## 1. Sources and precedence

Sources, in order of precedence where they disagree:

1. ADR-S09-CONSENT-ROUTE-20261202 (PR #743 at `e2ba92a0`), including the owner
   decision on its item 6 (PR #743, issuecomment-7351439231).
2. B's binding review of that ADR (PR #743, issuecomment-7351473606, corrected
   in issuecomment-7351491538), conditions 1–5. These are folded into ADR items 3, 4, 5, 7 and 8 at
   `e2ba92a0`; on any difference, B's conditions apply.
3. S09-DESTINATION-SERVICE.md section 3.4 and rows N39–N44 (PR #747 at
   `0d0283ad`), the consumer contract of the cold-freshness anchor.
4. [S09-DESTINATION-SERVICE.md](S09-DESTINATION-SERVICE.md) on `main`
   (`341b732f`): sections 3.1–3.3, 4.1, 4.3, 6 and the decided owner items O1,
   O11, O12, O13 and O17 in 8.1.
5. [S09-CATALOG-V2.md](S09-CATALOG-V2.md) sections 5.4, 5.6, 6 and 7.
6. [A03-SESSION-PRINCIPAL-SPEC.md](../handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md)
   revision 5, section 5 (session checks), and the A03 dialog route
   specification on draft PR #717 (frozen; not used by this route, section 4).
7. [LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md) sections 1, 2.4
   and 3; [PROFILES-AND-USERS.md](PROFILES-AND-USERS.md);
   [DESKTOP-SHELL.md](DESKTOP-SHELL.md) section 2;
   [DESIGN-SYSTEM.md](../design/DESIGN-SYSTEM.md) sections 10 and 11.1
   (prototype only).

## 2. Consent layers

Three layers stay separate. A lower layer never implies a higher one.

| Layer | Meaning | Who sets it | Persisted |
|---|---|---|---|
| **L0** production activation | The production destination boundary may start at all | Project owner only, by a written GO recorded as an ADR after every precondition of section 12. Never software, never an agent. | Build or profile gate |
| **L1** per-user opt-in (activation) | The backup feature is available to this user for this destination | The user, in the trusted dialog (section 9.1) | Consent store (section 5) |
| **L2** per-operation grant | One export, verify, restore or format | The user, in the trusted dialog, for each operation (O1) | Never, except a remembered VERIFY (section 3) |

- Without L0, the L1 entry point does not exist (AC15). In TEST profiles L0 is
  replaced by a labelled TEST gate, and every surface that shows L1 states
  "TEST build" *[proposed]*.
- **L1 grants nothing by itself.** It makes the portal and the dialog
  available to that user for that destination. Export, restore and format
  always need a fresh L2 grant *[decided: O1; ADR item 5]*.
- **Key.** L1 and every counter are keyed per (owner profile, destination ID)
  *[ADR item 2]*. The owner profile comes from the trusted user and session
  facility, never from an app *[decided: O12 package 2]*. The destination ID
  is not authenticated (S09-DESTINATION-SERVICE.md 5.4), which is why export
  is never remembered.

## 3. State model

States of L1 for one (owner profile, destination):

| State | Entered by | Consent store |
|---|---|---|
| `Off` (default) | — | no L1 record |
| `Asking` | A user gesture in a trusted surface (Settings > Privacy and security > Backups, or the shell). Settings only *requests* the dialog; it carries no authority. | none; volatile pending entry |
| `Confirming` | Explicit allow in the dialog, followed by re-authentication (section 6.1) and the session re-check (section 4.2) | commit in progress; not yet effective |
| `On` | The commit is effective: in production only after its last anchor extend (section 5) | L1 record with its revocation generation |
| `Revoking` | The user chooses "Turn off" (section 7) | revocation in progress; in-boot effects already applied |
| `Off` after revocation | The revocation is effective (after its last extend in production) | revocation recorded; generation advanced |
| `DenyAll` | Startup or in-boot check fails (section 5.3) | store ignored; every destination treated as revoked |

Transitions that are **never** allowed:
- any state to `On` without an explicit allow in the dialog by the session
  user (I1);
- `DenyAll` to `On` without the recovery action of section 5.4 *and* a new
  opt-in;
- `Revoking` to `On` within the same boot: a revocation that fails stays off
  for the rest of the boot (section 7);
- an automatic deny, a timeout, a dialog exit or a session change to anything
  except `Off` or `DenyAll` (I2).

**Remembered VERIFY.** A remembered permission
`{owner, principal = backup portal, destination ID, operations ⊆ {verify},
revocation generation}` may exist only while L1 is `On`. The option is shown
only for VERIFY and is unchecked at every opening *[decided: O1]*. It lives in
the same consent store (section 5) *[agreed by S; item C3]*.

## 4. Route: the dialog acts on the S09 control lane

### 4.1 Route (b)

The S09 trusted dialog acts directly on the S09 control lane
(S09-DESTINATION-SERVICE.md 4.3: the dialog holds the roots; BIND then SEND
transfer to the portal; UNBIND, wait for `Ok`, then revoke). It does **not**
use the A03 `OP_ASK` route. The frozen A03 dialog route (#717) is unchanged,
and its D10/D11 refusal of `RIGHT_EXPORT` stays as a regression test (AC21)
*[ADR item 1; B GO; S GO]*. No A03 right is widened.

**Consent facility** *[agreed by S and U; PR #747 3.4 rule 1]*: one system
process, the *S09 consent facility*, holds the control-lane SEND root, the
operation-lane roots, the control-reply endpoint, the consent store and the
only capability on anchor domain 2 (section 5), and one `SESSION_OBSERVE`
handle from kernel bootstrap, the only source of the session key it checks in
4.2 *[K review on #748, issuecomment-7352363085]*. The lane roots carry SEND, TRANSFER and REVOKE: BIND
needs TRANSFER and the revoke in section 7 needs REVOKE, so the R5 manifest
grants all three (the existing bootstrap precedents grant SEND only). It holds
no destination block
handle, volume handle, network capability or portal intake. The shell draws
its trusted surface. Keeping one holder avoids a further IPC hop inside the
trust boundary. Apps, the portal, the destination service and the volume
service hold none of these (N18, N44).

### 4.2 Checks on every decision

1. **Sender pin, check 4c** *[ADR item 3; B condition 1; K review on #748, issuecomment-7352363085]*. The
   start manifest writes the consent facility's PID into the destination
   service's start context. Start-context words are ordinary writable process
   data; the kernel guarantees only that no other process writes them. The
   service therefore copies the word **once** at start and never reads it
   again (service discipline, as in the keyring service); no IPC message can
   set or change the copy. A control request whose kernel-stamped
   `sender_pid` differs receives `Access`, changes no state and gets no reply.
   A pin of 0 fails closed by construction, because the kernel never stamps
   PID 0; a pin equal to the portal's PID also fails closed. In both cases
   **every** control request receives `Access` with no reply. No other wrong
   value can be detected locally. A restarted facility gets a fresh PID, so
   the pin never matches again in that boot: control requests are refused
   until the next boot. PID non-reuse within one boot is confirmed by K (P1).
   Capability ownership stays the primary control; the pin is defence in
   depth. **Not implemented:** on `main` the CONTROL lane has no sender check
   and replies on CONTROL are not suppressed, so AC5 and AC6 need code first.
2. **Session re-check** *[ADR item 4; B condition 2]*. When the dialog opens,
   the facility records the result of `session_query` (named in K's kernel
   contract; this document uses no syscall number). Before it commits any
   decision (L1 change, BIND, remembered VERIFY), it calls `session_query`
   again and requires `Active` with the same key, user, `switch_epoch` and
   `unlock_epoch`. Any difference refuses the decision: no BIND, no store
   change, not counted (AC13).
3. **Owner scope.** The decision applies only to the session user's own
   profile. The dialog never shows another profile's L1 state, remembered
   permissions, backups or counters (AC12) *[decided: O12; design open with S]*.
4. **Grant generation.** Each BIND carries a grant generation above the
   maximum that INFO reports for that lane; a stale or repeated generation is
   refused (S09-DESTINATION-SERVICE.md 2.3, 4.3; AC7).
5. **Counting.** Explicit allows and explicit denies are both counted per
   (owner profile, destination). The A03 cool-down rule (three explicit denies)
   is kept per that key *[ADR item 2; B review, D18]*. Automatic denies are
   never counted and are never consent *[B review, D21]*.

## 5. Consent store and rollback anchoring

### 5.1 Record

The consent store holds, per user: the L1 activation, remembered VERIFY
permissions, and the revocation generation and revocation records per
destination (S09-DESTINATION-SERVICE.md 3.4, PR #747).

- **Integrity** uses B02's existing key hierarchy: no new key, no new trust
  boundary, no new cryptography *[B condition 3]*.
- **Binding.** The store is bound to the profile and owner contract (O12). A
  store from another profile, a replayed store or a rolled-back store is
  refused. Missing, invalid or unverifiable means not active (fail closed).
- **The owner ID confers no authority and is never key material**
  (S09-CATALOG-V2.md 7).

### 5.2 When a change counts as done

In production, an activation, a remembered permission or a revocation is
effective, and is reported as done to the dialog and the user, **only after
its last anchor extend succeeds** (PR #747, 3.4 rule 3). Before that, the
dialog reports it as not done (section 9.5). In TEST profiles without the
anchor, "done" means the authenticated commit succeeded, and the surface says
"TEST build" (section 2).

### 5.3 Deny-all

At startup, `Stale`, `Foreign`, any anchor error, and a missing or
unauthenticated store give **deny-all**: no activation, no remembered
permission, every destination treated as revoked, and the production
destination boundary does not start. It never falls back to the store's own
generation, another copy, or a network or NAS source (PR #747, 3.4 rule 4).

**First use** *[S delta review on #748; anchor details are B's]*. Where no
consent store was ever committed, the state is `Off` for every destination;
there is nothing to deny. In production, an anchor domain 2 that is not yet
provisioned returns `Unavailable`: the state stays `Off`, no opt-in can become
effective (section 5.2), and the dialog says that backups cannot be turned on
yet. A missing store after an earlier commit is not first use and gives
deny-all as above.

Within one boot, a generation regression of the consent store (a store with a
lower generation than the one this boot has seen) also fails closed to
deny-all for the rest of the boot *[B condition 3; AC18]*. Only the anchor can
prove "no revival" across restarts; until it exists the limit stays named and
the route stays TEST-only.

### 5.4 Recovery after deny-all

Recovery is "give consent again", and only by an explicit user action in the
trusted dialog with the user present. The facility then commits a new
**empty** store: nothing is carried over from a refused store. On a `read()`
error nothing is committed and deny-all stays (PR #747, 3.4 rule 5). The
dialog then offers the normal opt-in of section 9.1.

### 5.5 Separation from user data

The consent store is never in an export, VERIFY or restore payload (PR #747,
3.4 rule 6). Activation and consent records are never restorable user data.
Restoring user data always leaves activation in its current state, and on a
new or reinstalled system it is `Off` and needs a fresh opt-in *[B condition
3; owner decision item 2; AC17]*.

## 6. Authentication

### 6.1 Activation

Activation (L1 `Off` to `On`) needs fresh re-authentication of the session
user in the trusted dialog, because it widens what may leave the device
*[B recommendation; accepted by U as a familiar pattern, so not an owner
item]*. The native route needs the B01 authentication path (O8, open). QEMU
TEST profiles use the TEST session fixture and say so.

Per-operation grants (L2) rely on the session re-check of section 4.2, not on
re-authentication *[proposed]*.

### 6.2 Revocation

Revocation needs only the session principal (`Active`, same user). It is
never harder than consent, and an authentication failure never blocks it
*[ADR item 5; B constraint 1; AC11]*.

## 7. Revocation

Revocation applies to one (owner profile, destination), or to every
destination of the profile on profile removal.

**Binding order** *[decided: B ruling on #748, issuecomment-7352207183; reconciles ADR item 5 with PR #747
3.4 rule 3; S agreed with R1 applied]*. PR #747 3.4 rule 3 prevails on any
difference:

1. **In-boot generation.** The facility advances the in-memory revocation
   generation, so no new BIND under the old generation is issued or accepted.
2. **Intent extend** (production): **I**, `extend(read(), D(intent))` with a
   revocation-intent record. From here no pre-revocation store can be
   accepted after a cut (PR #747, 3.4 rule 3).
3. **UNBIND** on every live lane bound to that destination; wait for `Ok`;
   repeat on a lost reply; `Io`, `Corrupt`, kernel `Revoked` or `Closed` also
   permit step 4 (S09-DESTINATION-SERVICE.md 4.3). UNBIND is required: a
   kernel revoke does not cancel requests the portal already queued, because
   they carry no capability. Letting `Io` and `Corrupt` proceed is safe only
   while `Failed` and `Corrupt` stay terminal states of the destination
   service (it reaches `Mounted` only by boot mount or by FORMAT from
   `Blank`); a change there reopens this step *[K review on #748, issuecomment-7352363085]*.
4. **Kernel revoke** of the lane nodes, **plus** the separate volume-side
   revoke of the portal's bindings (the R4 mechanism,
   S09-DESTINATION-SERVICE.md 4.1). A lane revoke alone does not reach block
   handles: derived and transferred nodes keep the parent's object, and
   `revoke` marks only descendants *[K review on #748, issuecomment-7352363085]*.
5. **Commit** the new store (A1), then **extend** (X).
6. Report **revoked** only after X (production) or after the commit (TEST).

Steps 1, 3 and 4 are kernel and in-boot state and happen regardless of the
persistent steps, while the facility runs (a facility crash is the open
residual F1 below) (PR #747, 3.4 rule 3). They never wait on step 2: they run
whether I succeeds, fails or is still outstanding *[B R1]*. A completed SEAL stays sealed;
revocation never undoes a completed operation.

**Extend budget.** Each revocation costs two extends (I and X). The facility
reserves two extends per boot for revocations: activations and grants never
consume the last two (PR #747, 3.4 rule 3).

**Partial failure** *[S review R1 on #748, issuecomment-7351746128; PR #747
3.4 rule 3, "Failed intent extend"]*. The in-boot revocation (steps 1, 3 and
4) holds in every case below except a facility crash, which is an open
residual (F1). The dialog never shows the destination as on
*[B constraint 4: "revoked, cleanup pending", never "active"; S: "not done"
until the last extend]*. What the user is told depends on which step failed:

- **I failed** (`Unavailable`, `Corrupt`, or a lost response
  that a new `read()` does not settle): the chain has not moved, so the
  pre-revocation store would be accepted at the next startup. The facility
  holds deny-all for that destination for the rest of the boot and retries I
  only through a new `read()`. The dialog says: "Turned off for now. This PC
  could not save the change, so backups to {label} may be on again after a
  restart. Try again before you restart." The revocation is never reported as
  done (AC24). I is one bounded call, and no retry of I runs before UNBIND
  *[B R1]*. A `Conflict` on I, as on any domain-2 extend, gives whole-store
  deny-all (every destination) for the rest of the boot and no further extend
  in that boot *[B R4]*.
- **I refused with `RateLimited`** (the per-boot reserve is spent, reported by
  the anchor or by the facility's own reserve check before I): the same
  in-boot revocation and deny-all apply, but a retry cannot succeed in this
  boot, so the dialog never says "Try again before you restart". It says:
  "Turned off until this PC restarts. This PC cannot save more changes now, so
  backups to {label} will be on again after a restart until you turn them off
  again." *[B R5 (a); AC28]*. Revocations requested while one is pending may be folded
  into a single I, A1 and X *[B R5 (b)]*.
- **Facility crash during a revocation: open residual, TEST only**
  *[B condition F1 on #748, issuecomment-7352539865, option (b)]*.
  `Engine::exit` revokes the capabilities the facility issued or held, but
  that alone does not complete the in-boot revocation: a kernel revoke does
  not cancel requests the portal already queued (step 3), and a lane revoke
  does not reach the volume-side bindings (step 4). If the crash comes before
  steps 3 and 4 have completed on every lane, for that lane no UNBIND or no
  volume-side revoke runs and its bindings have no specified end, so a queued
  request, a SEAL included, could still commit after the user revoked. This
  document therefore makes no in-boot guarantee for this case. The residual
  blocks production activation (section 12, item 7) until PR #747 4.3
  specifies that the destination service treats loss of the facility as an
  UNBIND of every lane, with the volume-side bindings ended by the lane
  revoke, and a negative test shows that no SEND or SEAL commits after such a
  crash (B's option (a)). For the persistent chain: a crash before I has the
  outcome of a failed I, with no dialog until the next consent surface; after
  I, A1 or X, the outcomes of N40 (a)–(c) apply *[S delta review on #748,
  issuecomment-7352403645; K review on #748, issuecomment-7352363085]*.
- **I succeeded, A1 or X failed:** the chain has moved past every
  pre-revocation store, so the next startup gives deny-all or rolls the new
  store forward (section 5.3). The dialog says: "Turned off for now. This PC
  could not finish saving the change; it will ask for your consent again after
  a restart."

**Profile removal.** The L1 record and every remembered VERIFY are revoked and
confirmed first; only then may the issuer tombstone the profile ID
(S09-CATALOG-V2.md 7; AC20).

**What revocation does not do.** It does not erase copies on the destination.
Deletion is a separate user action through the explicit DELETE route of
S09-CATALOG-V2.md 5.4 and 5.6 (O3), confirmed in the trusted dialog.

**O13 write latch.** No consent, re-consent, rebind or new grant clears the
O13 kernel write latch for the destination scope *[decided: O13; K; AC16]*.

## 8. Lock, and destination class

### 8.1 Lock

On a screen lock *[ADR item 7; B condition 4; ADR-KEYRING-LOCK O2, O5, O8]*:
- no new SEND;
- pending and queued units are cancelled;
- the current atomic unit may finish **only if** it needs no further key use
  or source read after the lock event; otherwise it aborts;
- then UNBIND;
- no automatic resume.

Lock does not revoke L1. After unlock the user sees "Backup stopped when the
screen locked" (section 9.5). Resuming needs a new L2 grant in the dialog,
because export is never remembered *[U decision; not weaker than B]*.

### 8.2 Plaintext and destination class

The v1 route stores backups **unencrypted** at the destination
(S09-DESTINATION-SERVICE.md 3.2, 3.3). This is acceptable only for the O11 v1
destination class: a separate local storage device under the user's physical
control *[decided: O11; B condition 5]*. NAS destinations (own, friend's or
family's) and external providers receive no plaintext; they need client-side
end-to-end encryption under LOCAL-PRIVACY-CONTRACT.md sections 1 and 2.4 and
[ENCRYPTED-OBJECT-STORAGE.md](ENCRYPTED-OBJECT-STORAGE.md). The service refuses
them by destination class, and the dialog does not offer them for this route
(AC19). **Consent cannot waive this**: it is part of the Security Floor.

## 9. Dialog content contract

All text below is source English for one string table. Wording stays within
about 120 words per dialog (DESIGN-SYSTEM.md 11.1, MF-6). Values in braces come
from the kernel-held request and the destination service, never from app
text *[B constraint 3]*.

### 9.1 Opt-in (L1)

- **Heading:** "Turn on backups to {label}?"
- **Facts** (each one line):
  - "Your documents ({documents} documents, {collections} collections) are copied to {label} ({capacity})."
  - "Backups on this drive are not encrypted. Anyone who has the drive can read them."
  - "Use a drive that you keep yourself. Network and online storage are not offered for this kind of backup."
  - "You are asked each time before a backup starts."
  - "Other people who use this PC cannot see or restore your backups." *[open: depends on the O12 design with S]*
  - "Turning backups off later does not delete copies already on the drive."
- **Buttons:** "Turn on backups" and "Not now", equal weight (section 9.6).
- **Then:** re-authentication (section 6.1).

### 9.2 Per-operation grant (L2)

Content as in S09-DESTINATION-SERVICE.md 3.2, with these additions:
- Export: "Back up now to {label}?", with the source counts, the destination's
  free space and existing backup count, and "Not encrypted" as a fact line.
- Restore: "Existing documents are never overwritten. Conflicts are listed by
  name."
- Format: offered only for a blank device: "{label} becomes a backup drive."
- Times appear only with a trusted source; otherwise "Date unknown" (O5).
- VERIFY only: a checkbox "Remember for checks on this drive", unchecked at
  every opening (O1).

### 9.3 Revocation

- **Entry point:** Settings > Privacy and security > Backups, one row per
  destination with "Turn off" and, for a remembered VERIFY, "Forget", in the
  `.ds-grants` pattern (DESIGN-SYSTEM.md 10). Changes are announced in the
  live region.
- **Heading:** "Turn off backups to {label}?"
- **Facts:** "New backups stop at once. A backup in progress stops." /
  "Remembered checks for this drive are forgotten." / "Copies already on
  {label} stay there. This PC cannot erase them from a distance. They are not
  encrypted, so anyone with the drive can read them."
- **Buttons:** "Turn off" and "Cancel". No re-authentication (section 6.2).

### 9.4 Scope words

"Scoped" means one user, one destination, one operation, one entry. The
dialog never says "all devices", "always" or "automatic".

### 9.5 Status and failure messages

| Situation | Message |
|---|---|
| Change not yet effective (section 5.2) | "Saving your choice…"; on failure: "Your choice was not saved. Nothing changed." |
| Revocation, intent extend I failed (section 7) | "Turned off for now. This PC could not save the change, so backups to {label} may be on again after a restart. Try again before you restart." |
| Revocation, intent extend I refused with `RateLimited` (section 7) | "Turned off until this PC restarts. This PC cannot save more changes now, so backups to {label} will be on again after a restart until you turn them off again." |
| Revocation, I succeeded but a later step failed (section 7) | "Turned off for now. This PC could not finish saving the change; it will ask for your consent again after a restart." |
| Deny-all at startup (section 5.3) | "Backup permissions were reset because this PC could not confirm they are current. Turn on backups again to continue." |
| Lock interrupted a backup (section 8.1) | "Backup stopped when the screen locked. Backups that finished before that are kept. Start again?" |
| Destination class refused (section 8.2) | "This drive type needs encrypted backup, which is not available yet." |
| TEST profile | "TEST build: backups are not active for normal use." |

### 9.6 Interaction, accessibility and anti-spoofing

- `alertdialog`, labelled by the heading and described by the facts; the
  background is inert; initial focus on the heading.
- Two buttons of equal visual weight in a fixed order, allow first, then the
  alternative; no preselection; no countdown pressure; "More time" announced
  20 s before any deadline (A03 dialog route section 6 pattern).
- **Esc** *[decided: C1, B ruling on #748, issuecomment-7352207183, under R6]*:
  - on the opt-in (L1) and grant (L2) dialogs, Esc is an explicit deny,
    counted like "Not now"; it never allows and never remembers;
  - on the revocation dialog, Esc means "keep as is": nothing changes and
    nothing is counted;
  - Esc counts only as a fresh key-down on the trusted input path, while the
    dialog holds focus, after the dialog is shown; a key held from before the dialog, and key repeat, are
    ignored (AC25);
  - a close by lock, switch, retire, timeout, teardown or parse failure is
    never counted (AC26).
- Tab and Shift+Tab move through the controls; Space toggles the checkbox.
- The dialog survives 200 % scaling and high contrast.
- **Untrusted text** (device labels) is inserted as text, never as markup, in
  a first-strong isolate with visible delimiters (R7; DESIGN-SYSTEM.md 11.1
  OQ-6).
- The shell draws the dialog in a layer apps cannot draw over or pre-fill; an
  app cannot confirm it (DESKTOP-SHELL.md 2; B constraint 3).
- **Localisation:** one string table with plural and number formatting and
  mirrored RTL layout. A native localisation framework does not exist yet
  *[open]*.

## 10. Security invariants

- **I1** L1 becomes `On`, or a BIND for export, restore or format is issued,
  only after an explicit allow by the session user in the trusted dialog,
  re-authentication for L1, a passing session re-check (4.2 item 2), and a
  control request from the pinned sender (4.2 item 1).
- **I2** A timeout, a dialog exit, a session change, a parse failure or any
  other abnormal outcome never activates and is never counted as consent.
- **I3** Export, restore and format are never served from a remembered record
  (O1).
- **I4** Consent binds to the kernel session principal and owner profile,
  never to app-supplied data.
- **I5** Revocation is never blocked by authentication and never reported as
  done before it is effective; the dialog never shows a revoked destination as
  on.
- **I6** No consent revives after a store rollback (production: anchor;
  TEST: in-boot regression check only, and the limit is named).
- **I7** No plaintext to a NAS or provider destination, whatever the consent.
- **I8** No consent, rebind or grant clears the O13 latch.
- **I9** No L0 without the owner's written GO.

## 11. Acceptance cases (AC, TEST profile, native QEMU, raw exit 33)

These cases prove protocol and state only, not wording or usability. They
complement S's N22 and N39–N44 and do not duplicate them; where a case needs
the anchor, it is a production-activation precondition and runs with swtpm.

| ID | Case | Expected | Needs |
|---|---|---|---|
| AC1 | Opt-in: allow, TEST re-authentication | L1 `On` only after the commit; allow counted once for (owner, destination) | R5 profile |
| AC2 | Export request with L1 `Off` | no export prompt; no BIND; only the opt-in entry point | R5 |
| AC3 | Opt-in: "Not now" or Esc | `Off`; deny counted; no record | R5 |
| AC4 | Opt-in: timeout, dialog exit, session change, parse failure | `Off`; not counted; no BIND | R5 |
| AC5 | Control request from a process other than the pinned facility (test injection with a SEND capability) | `Access`; no state change; no reply (check 4c; beside N22) | R5 + K pin |
| AC6 | Start-context PID missing, zero, malformed, or equal to the portal's PID | every control request `Access`, no reply | R5 + K pin |
| AC7 | BIND with a stale or repeated grant generation | refused | R5 |
| AC8 | Second export after AC1; and a cloned catalog presenting a remembered destination ID | a fresh L2 prompt each time; no export without it | R5 |
| AC9 | Remembered VERIFY, then "Turn off" | in-boot generation advanced; BIND under the old generation refused; live lane `Revoked` (N6 style); "revoked" reported only after the commit | R5 |
| AC10 | Turn off during an export at 50 %, UNBIND reply dropped once | UNBIND repeated; no revoke before a reply; no SEAL after UNBIND; earlier sealed entries verify | R5 |
| AC11 | Turn off while the authentication service is failing | revocation completes | R5 + TEST auth fixture |
| AC12 | User B while user A has L1 `On` | B sees none of A's state, entries or counters; zero prompts about A's destinations | R5 + O12 design |
| AC13 | Dialog open, then (a) lock and unlock, (b) switch A→B→A, (c) a different session key; then allow | decision refused at commit; no BIND; not counted | R5 + `session_query` wiring |
| AC14 | Lock during an export | no new SEND; queued units cancelled; the current unit finishes only without further key use or source read, else aborts; UNBIND; L1 stays `On`; no automatic resume | R5 + session wiring |
| AC15 | Profile without L0 (no TEST gate) | no opt-in entry point; BIND refused | R5 |
| AC16 | O13 latch set, then opt-in, rebind and a new grant | WRITE to the destination scope still refused; READ and the remount FLUSH still work | R5 + O13 latch (N38) in the K5 per-device broker |
| AC17 | Restore user data on a fresh store | activation `Off`; fresh opt-in needed (see also N43) | R5 |
| AC18 | Consent store replaced by an older generation within one boot | deny-all for the rest of the boot | R5 |
| AC19 | Destination of a NAS or provider class (fixture) | no plaintext opt-in offered; service refuses by class | R5 + class fixture |
| AC20 | Profile removal with a remembered VERIFY not yet revoked | tombstone refused until revocation is confirmed | R5 + O12 design |
| AC21 | Regression | A03 D10 and D11 stay green | M4 profile |
| AC22 | Startup with `Stale` or `Foreign` store (N39, N42 setup) | deny-all; the dialog offers only "give consent again"; recovery only on a user action | anchor (production precondition) |
| AC23 | Three explicit denies for (owner, destination X) | cool-down applies to X only; destination Y unaffected | R5 |
| AC24 | "Turn off" with the intent extend I failing (`Unavailable`), then a reboot (see N40 (d)) | in the same boot: in-boot revocation holds, deny-all for that destination, "may be on again after a restart" shown, never "revoked"; I retried only after a new `read()`; activations cannot use the two reserved revocation extends | anchor (production precondition) |
| AC25 | Esc held down before an opt-in dialog appears, then key repeat, then one fresh Esc key-down; separately, an Esc while the dialog does not hold focus, and an Esc injected outside the trusted input path | held key, repeat, unfocused and injected Esc ignored, dialog stays open, nothing counted; only the fresh focused key-down gives `Off` with one deny counted | R5 + trusted input path |
| AC26 | Opt-in or grant dialog closed by lock, switch, retire, timeout, teardown or parse failure | state unchanged; no deny and no allow counted; no BIND | R5 + session wiring |
| AC27 | Revocation dialog for an `On` destination, then Esc | stays `On`; nothing counted; no revocation step runs | R5 |
| AC28 | Domain-2 extend budget at its minimum (5) and already spent, for example one grant and two revocations, then a third revocation, so I is refused as `RateLimited` by the anchor or by the facility's own budget check before I (N40 (e)) | in-boot revocation and deny-all hold; the `RateLimited` message is shown, never "Try again before you restart" and never "revoked" | R5 + anchor fixture |

**Mutation controls** (each turns the named case red): allow commit without
the session re-check → AC13; sender pin removed → AC5; pin fallback to "accept
all" when missing → AC6; generation check removed → AC7, AC9; export honoured
from a remembered record → AC8; revoke before the UNBIND `Ok` → AC10;
authentication required for revocation → AC11; owner filter removed → AC12;
auto-resume after unlock → AC14; L0 gate removed → AC15; latch cleared on BIND
→ AC16; consent store included in a restore → AC17; in-boot regression
accepted → AC18; class check removed → AC19; abnormal outcome counted as allow
→ AC4; "revoked" reported after a failed I, or I retried without a new
`read()` → AC24; Esc counted on a held key, key repeat, without focus or
off the trusted path → AC25; a non-user close counted → AC26; Esc on the revocation dialog changes state or
counts → AC27; "Try again before you restart" shown on `RateLimited` → AC28.

**Not native evidence** (browser prototype and UI checks only): wording, equal
weight, focus order, accessible names, bidi isolation, 200 % scaling, high
contrast, RTL. A user study is needed before any claim that the consent is
understandable.

## 12. Preconditions for production activation

All of these are required; none is fully met today. Parts of item 4 are on
`main`: the O13 latch with native N38 slice 1 (cases a, b, c, e) and slice 2
(case f) under `test-volume-o13-latch` *[K review on #748, issuecomment-7352363085]*.

1. **ADR accepted.** ADR-S09-CONSENT-ROUTE-20261202 accepted after B's
   protected-file GO and K's sender-pin verification (PR #743).
2. **B02 anchoring, bounded** *[owner decision, PR #743,
   issuecomment-7351439231, items 1–4]*:
   1. *Bounded dependency.* The concrete anchor contract and its tests are in
      S09-DESTINATION-SERVICE.md 3.4 and N39–N44 (PR #747); per B's scope
      statement: B02 box (2), box (3) generation binding for anchor domain 2,
      and box (4) cases rollback, replay and lost revocation. Boxes (1), (5)
      and (6) are not preconditions.
   2. *No revival.* An older disk image plus a restart does not revive a
      revoked activation or consent (N39, N40); user data stays restorable
      without old authorisations (N43, AC17).
   3. *Development continues.* Until then this route is TEST-only and
      labelled as such.
   4. *Interface collision.* Session calls are named, never numbered, here; K,
      A and B resolve the canonical numbers on #687.
3. **Kept conditions** *[owner decision item 5]*: the independent human
   security review, explicit per-user opt-in (this document), every R8
   condition of S09-DESTINATION-SERVICE.md 8.2, and the owner's separate
   written activation GO.
4. **K:** a `SESSION_OBSERVE` handle and `session_query` wiring for the R5
   profile (single-CPU only after #687; R5 needs its own bootstrap wiring
   after the A03 kernel PR); the control-lane pin (check 4c) implemented and
   tested (AC5, AC6); N38 case (d), the re-grant behind AC16's "new grant",
   and cases (g)–(l); destination-range registration outside test profiles;
   AC16 itself.
5. **B01 authentication path** for native re-authentication (O8).
6. **Native trusted surface** in the shell that apps cannot draw over (the
   current native dialog stub shows nothing).
7. **Facility-crash residual closed** *[B condition F1 on #748,
   issuecomment-7352539865]*: PR #747 4.3 specifies loss of the facility as an
   UNBIND of every lane, with the volume-side bindings ended by the lane
   revoke, and its negative test (crash during a revocation with a request
   already queued; no SEND or SEAL commits afterwards) passes natively. Until
   then the section 7 facility-crash case is an open residual and this route
   stays TEST-only. Option (a) is proposed to S on #747,
   issuecomment-7352671157.
8. **R4 native mapping** *[B, non-blocking note on #748]*: B ruling R4 (a
   `Conflict` on any domain-2 extend gives whole-store deny-all and no further
   extend in that boot) needs a native case; none is recorded here. Separately,
   the volume-side revoke in section 7 step 4 relies on route step R4
   (`docs/implementation/VOLUME-ENDPOINT-BINDINGS.md`), whose N19 and N20 must
   pass natively, not only on the host (S09-DESTINATION-SERVICE.md, R8); no
   native evidence for them is recorded here.

## 13. Resolved and open items

| ID | Item | State |
|---|---|---|
| G1 | A03 `OP_ASK` refuses `RIGHT_EXPORT` | Resolved by route (b): S GO, B GO (PR #743, issuecomment-7351473606); K pin pending |
| G2 | Is the S09 trusted dialog the A03 dialog service? Who is the consent facility? | Resolved: one S09 consent facility, separate from A03 (4.1); S agreed (#748 issuecomment-7351746128; PR #747 3.4 rule 1) |
| G3 | Requester identity with no app requester | Resolved: key (owner profile, destination), ADR item 2 |
| G4 | No persisted grant duration in `task-grant-core` | Resolved: the consent store of 3.4 holds remembered VERIFY; S agreed (#748 issuecomment-7351746128) |
| G5 | No allow counter | Resolved: allows counted, ADR item 2 |
| G6 | No native trusted window | Open: precondition 12.6 |
| C1 | Esc: counted deny (A03 route) versus cancel (prototype) | Resolved: B ruling on #748, issuecomment-7352207183 (GO under R6). Explicit deny counted like "Not now" on L1 and L2; "keep as is" and not counted on the revocation dialog; fresh key-down only; non-user closes never counted (section 9.6; AC25–AC27) |
| C2 | `user_id` u64 versus 16-byte profile ID | Open: O12 design with S |
| C3 | Remembered VERIFY in the consent store | Resolved, with G4 |
| C4 | A remembered deny (D2) versus O1 | Open: this route remembers no deny; the cool-down is volatile *[proposed]* |
| P1 | PID non-reuse within one boot | Resolved as a kernel item: confirmed by K (K review on #748, issuecomment-7352363085); the pin itself is open (4.2, AC5, AC6) |
| P2 | Plaintext per destination class | Resolved: O11 local class only (B condition 5) |
| P3 | Revocation order with the anchor | Resolved: binding order in section 7 (B ruling on #748, issuecomment-7352207183; full ruling with R1–R6 on #747, issuecomment-7352206038). PR #747 3.4 rule 3 prevails. The two-extend reserve is a requirement on B's S7 domain-2 constant (≥ 5 per boot) |
| P4 | Lock with an in-flight unit | Resolved: B condition 4 plus the U UX rule |
| P5 | Native localisation, RTL, IME | Open |
| F1 | Facility crash during a revocation before UNBIND: queued requests and volume-side bindings have no specified end | Open, TEST only: B condition F1 on #748, issuecomment-7352539865, option (b) taken; option (a) proposed to S for PR #747 4.3 (#747 issuecomment-7352671157); blocks production activation (precondition 12.7) |

## 14. Evidence limits

- This is a design document. No code was written, built or run for it.
- The ADR is proposed; PR #747 and PR #717 are unmerged.
- DESIGN-SYSTEM.md 11.1 is a prototype and not enforced.
- There is no native trusted window, accessibility tree, screen reader or
  localisation framework.
- QEMU first; physical hardware needs separate H evidence.
- AI reviews are not a human audit, and there is no user study.
