# Sign-in contract: screen, authentication service, keys and session

**Status:** contract by Builder, 22 December 2026. It fixes the parts, their
interfaces and their owners so that the screen and the services can be built at
the same time. It is no evidence that sign-in works: the product image opens the
desktop without a sign-in today. "Exists" means read in the source of `main` at
`a87d61b44`; "to build" means that no code does it yet.

Related: [B01-KEYRING-LOCK](B01-KEYRING-LOCK.md),
[PROFILES-AND-USERS](PROFILES-AND-USERS.md),
[SERVICE-STATE-CONTRACT](SERVICE-STATE-CONTRACT.md),
[ADR-O2-RECOVERY-20261210](../decisions/ADR-O2-RECOVERY-20261210.md),
[ADR-B03-PRODUCT-TPM-20261217](../decisions/ADR-B03-PRODUCT-TPM-20261217.md).
Acceptance: FR-S01 and FR-S02 in [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md).

## 1. Parts and owners

| Part | Process | Exists | To build | Writer |
|---|---|---|---|---|
| Screen: pages and their flow | compositor shell | `SessionFlow` and `AuthBroker` in `ui/native/src/session.rs`; pages Lock, Users, Auth (password entry at sign-in) and Unlocking in `sdk/examples/window-session/src/shell.rs` and its directory `shell/`; `Page::Password` there is the choice of a password at first use; `Page::Login` in `ui/native` | Orbital v2 presentation of every state in section 3, first use (section 4), a list of up to 8 accounts (the Users page shows 3 today), accessibility | UI workstream |
| Broker adapter: `AuthBroker` over AUTH1 | compositor shell | `UnavailableBroker`; `PrincipalBroker`, a test-profile broker that wraps a fixture and binds a kernel session inside `activate` | the adapter | Builder |
| Authentication service | `window-auth` | sans-IO core and AUTH1 wire in `services/auth`; the service loop in `sdk/examples/window-session/src/auth_service.rs`, tested on the host only; a process that only queries the lock epoch, in one opt-in profile | the adapters of the loop: its endpoints, the record store, init, the clock and the TPM call; the kernel signal | Builder |
| Verifier | inside `window-auth` | `protector.rs` on a draft branch: enrolment and unlock through the TPM, which compares, counts and locks out | one typed system call for its TPM operations, held by this service only | Builder |
| Record store | settings service, volume domain 2 | the domain keeps one version and wipes freed space (pull request 1598) | the records of an account as one object, two sides in turn | Builder |
| Keys | Key Service | one `SUPPLY_SECRET` per instance; `LOCK` (system call `0x92`) ends the instance and scrubs it | a fresh instance at every unlock, by a start of its own that the kernel does not count; the kernel gates T5f-1 and T5f-2 have no caller yet | Builder |
| Session management | init | lock revokes input, queues and clipboard of every app; init is the only holder of the right to issue a kernel session, in a test profile | start at the screen instead of the desktop; bind the session on the word of the authentication service; lock and unlock as one counted transition | Builder |

One writer per file. The UI workstream writes `ui/native/src/session.rs`, the
login pages of `ui/native`, and the pages in `shell.rs` and `shell/`. Builder writes
`services/auth`, the adapter, `principal.rs`, `auth.rs`, init, the kernel and the
Key Service. A change that crosses this line goes to the other writer as a
request, not as a commit.

## 2. Rules

1. **The password exists in these places only:** the entry buffer of the screen,
   at first use also its confirmation buffer, one AUTH1 message, and the secret
   buffer of the service. Each is erased after use; at first use the service
   keeps its buffer until the recovery key is confirmed or the attempt ends
   (section 4). It is never logged, spoken, copied, kept for a retry or stored,
   and it is not drawn, with one exception: in its own field on the trusted
   sign-in page, only while the person asks for it, and for one attempt. It is
   hidden again at submit, lock, a change of page, a blank screen, any loss of
   focus and in a new display process. The pixels are painted over in the frame
   that hides it. The semantic tree and the log never carry it, and no app
   surface is on screen or receives that frame.
2. **The screen holds no key, record or TPM handle**, with one exception: the
   text of the recovery key at first use, from the reply that carries it until
   the account exists or the person leaves the page; then the screen erases it.
   A ticket is opaque, valid for 30 seconds and for one use.
3. **Fixed peers.** The service accepts requests only from the process that the
   kernel launched as the screen. The adapter accepts replies only on the
   endpoint it received at launch. Neither is chosen by a message.
4. **Locked means no app input.** From lock until keys are live, no app receives
   input, a queue or the clipboard, and nothing of an app is drawn.
5. **No answer is a refusal.** A service that is silent, absent or restarted
   leaves the session locked. There is no default account, no stored password,
   no bypass after a failure and no second way in: the guest entry of the
   disposable VM profile exists only in a build without this service, whatever
   the account and whether or not the service answers (`guest_allowed`).
   A screen that starts, also as a replacement after a failure, starts locked.
   It opens the desktop only when
   init says at launch that the kernel session is bound and not locked (Builder).
6. **The screen shows limits; it does not decide them.** Failure counts, delays
   and lockout come from the service and the TPM. A screen that is replaced or
   restarted gains no attempt.
7. **A sign-in needs a TPM that the loader verified.** Every other class starts
   the limited state of ADR-B03-PRODUCT-TPM. A sign-in without a TPM is not
   decided here.
   An account is made only in an ordinary start. It opens with its password in an
   ordinary start and in a trial start, before and after the kernel confirms the
   trial: PCR 13 then holds one of three values (`Branch::pcr13`). First use signs an
   approval of each, because the first start after an update is a trial. Any other
   start, also one for recovery or the installer, needs a value of its own there. The
   loader gives a recovery image such a value (`P_RECOVERY`), and first use never
   signs an approval of it: no password opens an account in a recovery start.
   Before the first command of the service the kernel reads PCR 13 from the TPM itself.
   In a recovery start only the recovery environment (kernel feature
   `native-window-session-recovery`) keeps the TPM call, and in every other start only
   the other kernels do. The refused one gets `Access` from then on. Without an answer
   of the TPM nothing is sent for the service, and the next request reads again.
   The recovery environment has the screen, the input, the volume, the record store and
   this service. Of the TPM operations it has five: reading the PCRs and an epoch counter,
   sealing, `Renew` and `Check` ([TPM2-CRB](../contracts/TPM2-CRB.md), O2 operations). It starts no network service and leaves the network card alone, it has
   no Key Service, and its kernel opens no session. It makes no key and no epoch index
   and removes none, so it makes no account. The screen and init are made for at least
   two apps: the kernel gives them two that never run an instruction, and ends those
   when both know them. The word of the start is 4 there.
   Whoever later signs an approval for a state signs all three branches of that state
   and stores them in the same write. Approvals of another state stay beside them until
   the counter revokes them (ADR-O2-RECOVERY-20261210, item 4). The records of an
   account are one object, so no power cut leaves a part of them.
   In a trial start the kernel keeps the update only after a sign-in that reached the
   desktop (ADR-B03-KERNEL-TRIAL-CONFIRM-20261222, amendment of 30 December 2026).
   The service tells it in one word whether people can sign in: 0 no, 1 yes, 2 yes
   and there is no account.
   Until somebody signed in, every reply of the service in a trial start has the flag
   `UPDATE_TRIAL` (4). It only tells the screen to say that the computer started after an
   update and that signing in keeps it; it permits nothing. The card beside the form is
   left out when there is no room for it or when it would cover a reason or a warning,
   for example with large letters. The line above the name then says it, unless a low
   screen has no room for that either; a screen reader still gets that line.
   Limits: the kernel keeps the update 10 seconds after the desktop came. Who locks or
   shuts down sooner sees no card at the lock page, and the next start tries again. If the
   service itself starts again within those seconds, the card can come back; it is still
   true then. The
   card does not promise that the previous version comes back, because the loader does
   not tell whether that one can still start.
   When neither copy of the installed system can start (`NO_VALID_SLOT`), the recovery
   copy starts (issue 1845). For that reason only, the kernel then gives the service the value 3 in place of the two values of an
   ordinary and a trial start, and every reply has the flag `RECOVERY_COPY` (8). At the
   first reply, which comes after the lock page, the screen puts one page in the place of all others: what happened, that
   nobody can sign in here, that this start did not change files, and Restart and Shut
   down. The value is for that page only. With another value, or none, the ordinary
   pages stay and the TPM refuses the password all the same: PCR 13 holds `P_RECOVERY`.
   A recovery start for another reason, such as a cleared TPM, does not mean damage. The
   recovery environment then shows the pages for a new password (below), and any other
   recovery copy keeps the ordinary pages.
   The kernel does not give the value 3 yet, because the loader does not tell it this
   start. Until then such a start shows the accounts and refuses the password.
   The kernel can confirm a trial during a later sign-in: it ends the running operation of
   the TPM, or the approval no longer fits. The service then reads PCR 13 again, and
   tries once more only when that went from the value of a trial start to the third one
   and nothing withdrew the sign-in. Once the TPM gave its verdict on the password, the kernel lets
   that operation end first, so one wrong password costs one try of the TPM. It can
   cost two when the TPM also stops answering, or the operation runs out of time, at
   that moment. When the kernel ends the first read of PCR 13, the service
   cannot know what the value was: the screen gets `LOCKED`, and the person tries again.
8. **The recovery key is shown once**, at first use, on the screen only. It is
   not spoken unless the person asks, never copied, and never part of a capture
   of the screen: an image that can capture the screen shows no recovery key
   until the capture leaves out that page. The semantics carry the key and the
   typed copy, because a person who cannot see the screen has to copy it too;
   before a reader outside the screen process gets them, they need a mark that
   keeps them from being spoken or logged unasked. The page also warns never to
   tell anyone the key, because a person may ask for it to get in. The page where
   a forgotten password is replaced has no room for that warning.

## 3. What the screen receives and what it must do

The screen drives `SessionFlow` and talks only to `AuthBroker`. The adapter turns
AUTH1 results into the values below; the screen never reads AUTH1. After every
call and every tick of its clock (`advance_time`) the screen first reads
`phase()`, then `last_failure()`.

| `phase()` | The screen shows |
|---|---|
| `AccountSelection` | the accounts; first use when the service answered that none exists; when the list could not be read, that message with a new attempt, restart and shut down, never first use |
| `CredentialEntry` | entry for the chosen account, with the message of the last failure if any |
| `Authenticating` | that the password is being checked; entry is closed; the person may withdraw |
| `SessionStarting` | that the desktop opens; the screen calls `activate` in the same turn as the granted reply and waits for no app and no person; it keeps drawing until the outcome arrives |
| `Desktop` | the desktop |
| `Locked` | the lock page, never an entry field with content; `unlock()` leads back to entry, or to the accounts when none was chosen |
| `Unavailable` | that sign-in is not possible until a restart; restart and shut down only |

`Unavailable` is final. The flow enters it when a reply is malformed in a way
that cannot be a refusal (a wait that already ended), when the clock moves back,
when the table of waits is full or when a counter is spent. No call leaves it.
The phase decides that, never the failure `Unavailable`: a method that cannot be
used returns the same value from `submit` and leaves the phase at
`CredentialEntry`. `Unavailable` from a reply enters the phase; `SessionFlow`
returns to entry there today, and the UI workstream changes that.
`select_account` starts entry for an account, `retry_policy()` gives a wait that
is still running, and errors that are no `Error::Auth`, such as `EmptyPassword`
and `WrongPhase`, never reached the service and count as no attempt.

Restart and shut down work on every page, also before a sign-in and while
locked; they need no account and reach init on the way they have today.
The cover over the desktop stays after `Desktop` until the frames are complete;
`activate` does not wait for it.

Times are milliseconds of the clock that the screen gives to `advance_time`,
which counts from the start of the machine. The adapter gives a wait that ends
after the moment of its reply. The adapter also gives the two numbers of
`AuthContext` at launch; until it exists they stay 1 and 1. The screen sets the
purpose: `Unlock` when it was locked, otherwise sign-in.

A failure arrives as `Error::Auth(failure)` from `submit`, `apply_reply`,
`activate` or `advance_time`. Except where the phase became `Unavailable`, the
flow is back in `CredentialEntry` with an empty field.

| Failure | Meaning | The screen must |
|---|---|---|
| `Denied` | not accepted | say so in plain words, keep the focus in the field; show no count |
| `TemporarilyLocked(policy)` | a wait until `policy.retry_at_ms()` on the screen's clock | close only the button until then; the field keeps the focus and can be typed in; show the time that is left, announce it once; `submit` during the wait returns the same value and sends nothing, and the end of the wait never submits by itself |
| `TimedOut` | no reply within 30 seconds of `submit` | say that it took too long; the person may try again |
| `Unavailable` from `submit` | this method cannot be used for this account now (`method_available` is false) | say so; offer another method if one exists; this is not the final phase |
| `Unavailable` from a reply or from `activate` | the service has stopped for this boot | say so; offer restart and shut down only |
| `HardwareRemoved`, `StartChanged` | this computer has no TPM, or this start is not approved | as the line above, with the reason in plain words |
| `HardwareUnavailable`, `ChipLocked`, `DriveUnavailable`, `RandomUnavailable` | the TPM or the disk did not answer, or the TPM is locked out, or a source of random bytes is missing or fails | say which, put the focus in the field and take the next attempt without a restart. The password is cleared. The service waits 20 seconds for the disk at a sign-in, so that this reason comes before the 30 seconds of the screen. The 20 seconds are for the disk alone, not for a TPM that is slow as well. For a lockout, name the minutes after which one attempt comes back, if the TPM told them, and ask not to restart: a restart can cost an attempt. For a silent TPM, name the restart too: the kernel gives a TPM up until a restart when it also does not end the cancelled command, and the screen cannot tell that from a slow one |
| `RecordsDamaged` | the records are damaged or belong to another TPM | say both, and claim nothing about the files |
| `RecordsNewer` | a newer version of the system wrote the records or the volume, for example after a return to an older version | say that, with the wording of Files; offer no repair, reset or new account, and write nothing |
| `ServiceFailure`, `InvalidReply` | the service failed, refused the request as malformed, or sent a wrong reply | stay locked, say that sign-in failed, allow a new attempt by the person; never retry by itself |
| `Cancelled` | the adapter withdrew the request | show entry without a message |

`cancel()` by the person goes to `AccountSelection`, and `lock()` goes to
`Locked`; neither produces `Cancelled`. Both make a reply that arrives later
stale (`Error::StaleReply`), which the screen ignores.

What the adapter makes of AUTH1 (Builder's part, listed so that a test broker
can copy it):

| AUTH1 status | Value for the screen |
|---|---|
| `GRANTED` to `VERIFY` | `BrokerReply::granted` with the ticket |
| `GRANTED` to `ACTIVATE` | a reply to the same request that says that the session is open, after init has bound it (section 5); `BrokerReply` has no such outcome today, the UI workstream adds it |
| `DENIED` | `Denied` |
| `THROTTLED` | `TemporarilyLocked`; the wire carries the wait as a duration, the adapter adds the screen's clock at receipt |
| `LOCKED` to `VERIFY` or `ACTIVATE` | the reason of the byte below, or else `ServiceFailure`: a lock or a failed step ended the attempt, or the disk, the random device, a record or the TPM did not work, the TPM is locked out, or this start has no approval (section 2, item 7). The service counts no attempt for these causes, except a wrong guess that a lock withdrew; the TPM may have counted. The next attempt waits at least a second. The session stayed locked. The recovery key can still work, except with a damaged record or one of a newer version |
| `UNAVAILABLE` | the reason of the byte below, or else `Unavailable` |
| `BUSY` to `VERIFY` | nothing yet: a withdrawn check still runs, and the adapter asks again within its 30 seconds |
| `INVALID`, other `BUSY` | `ServiceFailure`; the adapter sends one request at a time and withdraws after a timeout, so neither is expected |
| a reply with another request number, size or sender | dropped; the 30 seconds then end in `TimedOut` |

For first use and the list (section 4):

| AUTH1 status | Value for the screen |
|---|---|
| `GRANTED` to `ENROL`, to `CONFIRM`, to `LIST` | the text of the key; the account; the accounts, or none |
| `INVALID` to `CONFIRM`, with one byte | the number of the group |
| `LOCKED` or `UNAVAILABLE` to `CONFIRM` | the reason of the byte below, or else `Rejected`: read the list again. The key is of no use any more |
| `LOCKED` to `ENROL` | `Rejected`: a lock came before the key |
| `UNAVAILABLE` to `ENROL` | the reason of the byte below, or else `Unavailable` |
| `UNAVAILABLE` to `LIST` | not read, with the reason of the byte below when that is 6 or 7; the service reads the disk again after this answer, so another request can succeed |
| `BUSY` to `LIST` | nothing yet: the disk is being read, and the adapter asks again |

`UNAVAILABLE` to `CONFIRM`, `ENROL` and `LIST` is final only when the state in the same
reply is `Unavailable` (7).

A ticket that ran out is answered with `DENIED` and counts as a failed attempt
at the service. That is why the screen calls `activate` at once.

`activate` must not block the screen, which also draws and answers the check
that it is alive. Today the trait returns the outcome from the call; the UI
workstream changes that: `activate` sends and returns, the phase stays
`SessionStarting`, and the outcome arrives as a reply to the same request
through `apply_reply`, with the same 30 seconds as `submit`.

**After every timeout the adapter withdraws at the service.** The service does
not know that the screen stopped waiting: it can still have the request pending,
hold a ticket, or finish an unlock. The adapter sends `LOCK`, again after a
`BUSY`, and until `LOCK` is answered with `GRANTED` it refuses every `begin` with
`ServiceFailure` (`UNAVAILABLE` ends that wait too: the service has stopped for
this boot). In each other state that leaves the service at `Locked` without a
ticket, and a session that opened late is locked again. The adapter reports
`activate` as done only for a request that did not time out.

The same rule holds when the person withdraws or locks while a request is
pending or an unlock runs: the adapter sends `LOCK`, never only `CANCEL`,
because `CANCEL` does not close a session that has opened.

A sign-in for an account that disappeared after the list was read is answered as
`Denied`.

**Why something cannot be done now.** An `UNAVAILABLE` or `LOCKED` reply can carry
one byte after the snapshot, `Cause` in `services/auth/src/wire.rs`:

| Byte | Meaning | At sign-in | At first use |
| --- | --- | --- | --- |
| 1 | trial start of an update | not sent; `ServiceFailure` | `TrialStart` |
| 2 | this release finds no TPM that it can use: none, one that is off, or one with another interface than CRB | `HardwareRemoved` | `NoChip` |
| 3 | the TPM does not answer | `HardwareUnavailable` | `ChipSilent` |
| 4 | this start is not approved | `StartChanged` | `StartChanged` |
| 5 | the TPM is locked out | `ChipLocked` | `ChipLocked` |
| 6 | the records are damaged, or belong to another TPM | `RecordsDamaged` | `Rejected`, or `Unavailable` before the key is shown |
| 7 | the disk does not answer | `DriveUnavailable` | `DriveUnavailable` |
| 8 | the computer does not give the random bytes that a key needs | `RandomUnavailable` | `RandomUnavailable` |
| 9 | a newer version wrote the records or the volume | `RecordsNewer` | `Newer` |
| 10 | an account was opened since the start, so the kernel gives no enrolment right before the next one | not sent; `ServiceFailure` | `RestartFirst` |

Byte 5 has two more bytes, a u16 LE: the minutes after which the TPM takes one attempt again, at most, rounded
up (the TPM does not tell how many have passed), or 0 when it did not say. The service reads them right after the refusal, with the operation
`Interval` of `0x94`, which needs no enrolment right and does not exist in a recovery environment.
Nobody signs that answer of the TPM, so the number is only a text: the waits of the service and the
kernel do not use it.

`DENIED` never has the byte. No byte may tell whether the password was right:
after the TPM has accepted a password, any later failure of that `VERIFY` is a `LOCKED`
with byte 3, as from a TPM that gives no verdict. `GRANTED` itself says that the password
was right; an activation that fails after it is a `LOCKED` without the byte. Limit: when a
record or the TPM always fails after the unseal, a wrong password gives `DENIED` and the
right one gives `LOCKED`, so the two still differ. Each guess counts in the TPM.

**Attempts.** The TPM counts, not the service, and a power cut during an unlock costs an
attempt too. The number of attempts that are left is not shown. The loader of the test
profile pins 32 attempts and 600 seconds for each; the product keeps the values of the TPM. A
person who mistypes once and then switches off or restarts loses two attempts, not one
(`docs/contracts/TPM2-CRB.md`, "Orderly stop"). Each use of the TPM, also reading the minutes, can
make the kernel send `TPM2_Shutdown` again, which writes the memory of the TPM; the kernel
limits how often (same section).

Limits the screen may rely on: a password of 1 to 128 bytes at sign-in and 8 to
128 bytes at first use, no byte below 32 and not 127; a PIN of ASCII digits; an
account name of 1 to 32 bytes of UTF-8; methods Password and LocalPin. No account has
a PIN yet: the service refuses that method. The wire also has the method Recovery, with
the 32 symbols of the key without spaces and hyphens; an ordinary start refuses it too.

**A replaced screen** gets a new endpoint. The service answers only when the process that
the kernel names as the screen is the one that asked, so no answer to an earlier screen
reaches a later one.

**One account for now.** The wire has room for 8 accounts, listed 5 at a time.
Each account has its own epoch index in the TPM, so a second enrolment leaves the
first account able to open with its own password. The record store has room for one
account. Until it has more, the service must refuse an enrolment when any record of an
account exists, and the screen offers no way to add one.

Every state has a name and a role for assistive technology, works with the
keyboard alone, and announces a change once. The field reports that characters
were typed, never which. Motion follows the motion tokens and has an equal
outcome with reduced motion.

## 4. First use

The service creates the first account in two required exchanges. The person must
copy the recovery key before the account exists
(ADR-O2-RECOVERY-20261210, item 5).

The service starts it only when it has read both places of the record store and
found them empty. A place that cannot be read is answered as a failure of the
list, never as an empty list: the epoch index of an account whose records were not
read would look free, and an enrolment would replace it.

1. The screen sends a name and a password. In a trial start the service refuses here,
   before it shows a key: a release that is not confirmed yet makes no lasting
   records. Otherwise the service keeps both in memory,
   makes the recovery key and answers with it as text: 32 symbols in 8 groups
   of 4, 39 bytes with the 7 hyphens. The symbols are the digits and the capital
   letters without I, L, O and U. Before it makes the key, it reads the PCRs once: a TPM
   that is absent or silent, or a start that cannot make an account, is refused here with
   its reason, and nobody copies a key for nothing. A TPM that is locked out shows that
   only after the copy. A lock or a cancel during this reading ends first use. The disk is
   not touched yet.
2. The screen shows the key and asks the person to type it. Case, spaces and
   hyphens do not count.
3. The screen sends the typed copy. The service compares it. A difference is
   answered with the number of the first group, 1 to 8, that differs or is
   incomplete; the screen marks that group and the person corrects it, as often
   as needed. That is acceptable only here, because the person just saw the key:
   no answer about a password or a later recovery tells where the difference is.
   After a match the service reads the disk again, makes the records, unlocks
   once with the password and once with the recovery key, erases the password,
   stores the records, reads them back and answers with the account. When the answer of
   the disk is lost, it reads and never writes again. Until that answer comes an empty
   disk proves nothing, so the list stays `UNAVAILABLE` and first use stays closed: a
   second enrolment would replace the counter that the first record needs.
4. Until the records are stored the account does not exist. Leaving the page, a
   lock, a restart of the screen or of the service, or reaching the copy
   deadline erases the name, the password and the recovery key. The initial
   deadline is ten minutes from receipt of `ENROL`.
   After the match a lock, a cancel or another screen ends the work before the next
   operation of the TPM. The lock is answered then, and the typed copy gets no answer.
   Once the write was sent, it completes, and the account exists.
5. After success the screen erases the recovery key and goes to entry for the
   new account; first use opens no session. After a timeout, a lost reply or
   `Rejected` it reads the list again: the account exists when the list shows
   it, and first use starts again only when the service answers that none does.

In the shell, `ProfileEnrolment` has `begin` with the name and the password,
`confirm` with the typed copy and `abandon`. All three only send, because the
screen keeps drawing while the service works. The answer goes to
`Shell::enrolment_reply` as `EnrolReply`: the key text, the account, or an
`EnrolFailure`, which is `Unavailable`, `Rejected`, a reason of section 3 or the
number of a group.
The adapter gives each `begin` and `confirm` a number and drops an answer with an
older number; `abandon` ends everything before it. The screen waits 60 seconds
for the key, 10 minutes for a matching copy and 345 seconds for the save after it.
The initial check for empty records, the save and the read-back each have up to
105 seconds. This leaves 30 seconds for other enrolment work. A wrong copy
does not change the deadline, and a copy sent just before their end still gets
its 345 seconds. When the save has no answer or ends with `Rejected`, the screen says
that the outcome is not known until the list is read; only an empty list means that
no account was made. A clock that steps back ends first use. The two required AUTH1 messages are
`ENROL` (6), with the name and the password, and `CONFIRM` (8), with the length
and at most 64 bytes of the typed copy. What the screen must do: `Unavailable`,
say that an account cannot be made on this machine now, restart and shut down
only; `Rejected`, read the list again and say that the account was not made only when
the list is empty. After `CONFIRM`, `DriveUnavailable` means the same as `Rejected`: the
save may still land. The other reasons come only before the save, so nothing was made.

For #1257 the service also accepts an optional `EXTEND` (9) while the key
awaits a copy. The screen must offer this only on explicit user action in
the last minute. The body is the original `ENROL` request ID (u64, little
endian). Each extension uses a request ID higher than the original and
every previously granted extension. For the same screen, offer and lock
epoch, the service adds 600 seconds to the existing deadline at most ten
times. The `GRANTED` reply adds nine bytes after the snapshot, the new count
(u8) followed by the absolute monotonic deadline in ticks (u64, little
endian). The key reply is unchanged. The screen must keep its old deadline
until a matching grant arrives. An early request, replay or exhausted
allowance gets `INVALID`. A missing or expired offer gets `LOCKED`.
A queued grant is checked again before delivery. No extension stores
records, opens a session or changes the save timeout. The prompt and
screen reader announcement require separate interaction evidence.

`AuthBroker::list_accounts` asks for the accounts and only sends too. The answer
goes to `Shell::accounts_reply` and has three outcomes: the accounts, none, or
not read, which includes a service that is not ready or silent for 30 seconds. When
the reply has the byte 6 or 7, `Shell::accounts_unknown` gets that reason and the screen
says it.
With the accounts comes a wait that is still running, so that a replaced screen
shows it without an attempt. The screen shows at most three accounts.
The adapter drops an answer to a list from before a lock or from before a newer
request. While the screen waits
for `SESSION_OPEN`, it shows the pages of first use only when the list was read
and has no account.
`AuthBroker::lock` tells the service that the person locked the screen or left a
request. A broker without a list answers `Unavailable`, and its `lock` does
nothing. No call returns or keeps a password. Only the first reply of first use
carries the recovery key, and nothing stores it.

## 5. Who calls whom

**Start (to build).** Init starts the authentication service and the screen. The
screen opens on the account list, or on first use when no account exists. No
Key Service instance holds a secret.

**Sign-in (to build, except the flow in the screen).**
1. Screen: `submit`, which calls `begin(request, password)`. Adapter: AUTH1
   `VERIFY`.
2. Service: reads the lock epoch of the kernel once and keeps that value for
   this sign-in; the verifier asks the TPM. Accepted: `GRANTED` with a ticket.
3. Screen: `activate`, which calls `activate(request, ticket)`. Adapter: AUTH1
   `ACTIVATE`.
4. Service: signals the kernel with the kept epoch (system call `0x93`, first
   latch; the kernel refuses an older epoch), passes the
   first gate, supplies the secret of the account to the fresh Key Service
   instance, which signals the second latch; the second gate opens the keys.
   Init sends the sealed key state with the epoch of the attempt for which it was
   read. The service drops a state of another epoch than the kept one: it belongs
   to an attempt that a lock ended, and the own state still comes.
5. Service: reports the account and the kept epoch to init. Init binds the
   kernel session only when that is still the current epoch, so a report that
   was under way during a lock binds nothing. The screen never names an account
   to init. Reply `GRANTED` with the service's
   count of unlocks in this boot. The screen shows the desktop.

**Lock.** The person, the idle time or init asks. Apps lose input at the
request, not at the end, and the lock never waits for the service: init calls
`0x92`, the kernel ends the Key Service instance, scrubs it and advances its
lock epoch, in the same system call and at every lock that succeeds, also when the
session was locked already. The kernel answers -8 while a request of the Key Service for random
bytes is under way; init then calls again on its next turns, and apps stay without
input meanwhile. It discards an unread message of the Key Service and does not wait for its reader.
The adapter sends AUTH1 `LOCK`. The service asks init for the same lock; init
calls `0x92` again, which succeeds without an instance, because a failure there
would leave the service at `Unavailable` for the rest of the boot. The service
accepts `LOCK` and `CANCEL` also during a pending `VERIFY` or `ACTIVATE`: the
first ends in `Locked` at once, the second asks init for the lock. A late outcome
of the withdrawn request opens nothing, but a wrong guess still counts. The TPM
does one check at a time: until that outcome is in, `VERIFY` gets `BUSY`. A right
guess that was withdrawn, or one withdrawn before the comparison, changes no counter, and the next `VERIFY` waits as long as
after a wrong one; after a check without a verdict it waits at least a second. The count of failures in every reply still differs, as after a
guess that was not withdrawn. `BUSY` remains otherwise only during an enrolment or
while another lock runs.
The adapter of the service reports an outcome for every check, also after an error
of the TPM or its deadline; without one, `VERIFY` stays at `BUSY`. It runs an
enrolment and a withdrawn check one after the other. A new instance starts its first
check only when the TPM is free, because it does not know of a check of the old one.
A lock that init starts itself ends the attempt in the service as well, and a
`VERIFY` or `ACTIVATE` that waits is then answered with `LOCKED`. The notice of
such a lock can be late. The service reads the lock epoch from the kernel then: when
its sign-in began in that epoch, the lock came first, and it ignores the notice.
All messages from init to the service go through one queue in order, because the
notices of a lock and of an open session carry no epoch. When that queue is full,
they wait, and none overtakes another. Init acts on a lock that succeeded in the
same turn, before it reads another message: a request to start that it reads in
between gets no answer, and the sign-in would hang until the person cancels.
Every unlock that fails takes the same way, also before the Key Service got the
secret, because only the lock ends that instance: `ACTIVATE` is answered when that
lock is complete.

**Unlock (to build).** As sign-in, with purpose `Unlock`. The kernel starts a
fresh Key Service instance, and a later lock ends that instance too. Until this is
built, a lock is final until the machine restarts.

A start for an unlock is not a replacement of the service table and uses none of
its attempts; otherwise a person who locks often would be shut out. Two other
things limit it: the first gate, which needs a password accepted in the current
lock epoch, and the TPM, which counts wrong passwords and locks out. The service
table counts only a replacement after the Key Service itself failed.

## 6. Order of work

- The UI workstream can start now, against `AuthBroker` with a test broker that
  returns each value of section 3. Nothing in the screen waits for Builder.
- Builder: record store, the TPM call, the service loop and the adapter, a Key
  Service instance per unlock, the start at the screen.
- A step is accepted natively only: a wrong password never opens the desktop,
  a restart of the service leaves the session locked, a restarted screen starts
  locked and opens the desktop only on the word of init, and keys
  are gone after a lock.

**A session without keys (first version).** Until the Key Service has its place in
this chain, the service opens a session after `ACTIVATE` without a key: it tells init the
account and the kept epoch, and no reply says that keys live. Such a sign-in decides who
gets the desktop. **It encrypts no file**, and no text in the product may say so.
The service sees that a lock is complete by the epoch of the kernel, so init must
raise that at every lock, also without a Key Service. After 30 seconds without a new
epoch `LOCK` gets `UNAVAILABLE` and nobody signs in until a restart; the service keeps
asking init for the lock, once a second. Init completes a lock before it starts the
service again, because a new service takes the session for locked. `ACTIVATE` gets
`GRANTED` only after init said that it bound the session. A refusal, 30 seconds without an
answer or another screen end the attempt through a lock, because init can still bind it.

**What a changed disk can do.** The records are not signed. Whoever can write the disk of
a computer that is switched off can replace all of them, and then sign in with a password
or a key of their own. A foreign recovery record beside the untouched records of the
password is refused, because the recovery key must also open the epoch secret of that set.
Until files are encrypted with keys that depend on the sign-in, a sign-in protects a
running computer and not its disk.

**Sign-in with the recovery key.** There is none in an ordinary start. Only the
recovery environment accepts the key (`ADR-O2-RECOVERY`, item 5). `VERIFY` with that
method is answered `INVALID` before any work on the key and without counting a failure.
The service opens a recovery record in one case: at first use it checks the record that
it just made.

**A new password in a recovery start.** The state machine of the service has this part
(`Service::for_recovery`), and the recovery environment starts it. The service checks the
key and stores the new records (`auth_service.rs`). Every reply in such a start has the flag
`RECOVERY_START` (16), and with it the screen asks for the recovery key by itself, then for the new
password, and then for a restart; no other page opens and nobody signs in.
`protector::renew` makes the records in which the
new password opens the same account. The TPM loads the new sealed object and verifies the new
approvals, and then one commit writes them on the other side. From then on the new records
are the ones that count. The older side stays until the first sign-in with the new password
in an ordinary start: that sign-in moves the epoch counter, so the TPM refuses the old password from then
on, also with a restored copy of the old records, and the service deletes the older side.
Before that sign-in a restored copy of the old records still opens with the old password. A
person who forgets the new password before that uses the recovery key again: the new records
are made from the older side then and replace the unused ones. In that start:

1. `VERIFY` takes the recovery key only. A password, `ACTIVATE`, first use, `CONFIRM` and
   `EXTEND` are answered `INVALID`, so no session opens.
2. Every failure makes the next try wait at least 2 seconds, and later ones as long as a
   wrong password does. The right key does not shorten a wait: during it `VERIFY` is
   answered `THROTTLED` and the key is not examined. A right key does not reset the count.
   A check that the screen withdrew waits as long as a wrong key; it counts as a failure
   only when the key was wrong.
3. A wrong key, an account that does not exist and a computer without an account get the
   same answer: `DENIED` without a reason. `protector::check_key` does the same work with the
   key in each case, also without records, and reports each as a wrong secret and not as a
   fault of the records. A disk that does not answer and records of a newer version are
   reported as such, before the key is examined. So are records that are damaged.
4. The right key gives a ticket for 600 seconds, the time to choose a password. `RENEW`
   uses it once: `ticket[32] | secret_len u16 | secret (8..=128)`. A wrong ticket ends the
   attempt and counts as a failure.
5. `GRANTED` to `RENEW` means that the new password counts. Until that is known every
   request except the first lock or cancel gets `BUSY`. `UNAVAILABLE`, with a reason where there
   is one, means that the old password still counts. So does `LOCKED`: a lock came first.
6. A lock, a cancel, another screen or 600 seconds without a `RENEW` erases the opened
   secret at once. A renewal that runs has no deadline. When the disk does not answer
   after the write, nobody knows which password counts, so the service says nothing until
   the disk does; every request gets `BUSY`, and the page has to say that the computer waits
   for its disk. A write that was already sent completes; the lock is answered after it,
   and that answer does not tell which password counts.

**The request for a recovery start.** `RECOVER`, without a body, is only for an ordinary
start in which nobody is signed in; otherwise the service answers `INVALID` without asking the
kernel. It needs no secret, so it counts as no attempt and waits for none. The kernel refuses
while it does not know from the TPM that the start is an ordinary one, so the service first reads
the PCRs once. Then it calls `0x95 ASK_RECOVERY` once for each message:

| Kernel | Reply | Meaning |
| --- | --- | --- |
| 0 | `GRANTED` | the disk holds the request, and said so after a flush and a new read |
| -8 | `BUSY` | not known yet: the screen sends the same request again; a lock comes first |
| other | `UNAVAILABLE` | nobody knows that the disk holds it; the request can be there all the same |

The computer does not stop during a question. So the kernel takes no new one once init ended for a
stop or a restart, and at most eight in one start of the computer; a question that runs may end.
Computed from the time limits, not measured: on a very slow disk one question takes up to 100 seconds
and all eight about 12 minutes. Meanwhile the desktop drops a stop after 5 seconds and says that the
storage is busy.

The screen offers it below the password of a chosen account, but not in the trial of an update,
in the recovery copy or in a recovery start. It explains first, asks only after a second action
of the person, and then restarts. It never says that the next start is a recovery start: the
loader decides that. A recovery start that nobody wants, also after a lock while the request was on its way, ends with Restart, and the start after it
is an ordinary one.

**Rules for later changes of the records.** They keep room for several users,
administrators and companies without a change of the format now.

1. Whoever changes the format of any of the four records also raises the version of the
   set (`services/keyring/src/o2/side.rs`). Only then does an older release, for example
   after a failed update, see records that are newer and leave them alone. Otherwise it
   takes them for damaged.
2. The one recovery record of an account holds the personal recovery key and never a key
   of a company: whoever has that key opens the personal files too. Recovery by a company
   belongs to the key of its own storage area.
3. The account number is local to the computer. It is no staff number and no identity on
   a network. A link to an organisation is a separate, signed record.
4. An account without a role, or with one that cannot be read, is an ordinary user. The
   fields of the records are not authenticated, so a role never stands in them alone: it
   needs a value that is bound to a key or to the TPM. No role opens the files of another
   account.

## 7. Not decided here

Sign-in without a TPM. Fingerprint as a way to sign in. Several people signed in at once. Lockout that survives a restart is the TPM's;
the count of the service starts at 0 each time the service starts.
