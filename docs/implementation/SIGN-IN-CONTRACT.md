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
| Screen: pages and their flow | compositor shell | `SessionFlow` and `AuthBroker` in `ui/native/src/session.rs`; pages Lock, Users, Auth (password entry at sign-in) and Unlocking in `sdk/examples/window-session/src/shell.rs`; `Page::Password` there is the choice of a password at first use; `Page::Login` in `ui/native` | Orbital v2 presentation of every state in section 3, first use (section 4), a list of up to 8 accounts (the Users page shows 3 today), accessibility | UI workstream |
| Broker adapter: `AuthBroker` over AUTH1 | compositor shell | `UnavailableBroker`; `PrincipalBroker`, a test-profile broker that wraps a fixture and binds a kernel session inside `activate` | the adapter | Builder |
| Authentication service | `window-auth` | sans-IO core and AUTH1 wire in `services/auth`; a process that only queries the lock epoch, in one opt-in profile | the service loop, its endpoint, the verifier, the record store, the kernel signal | Builder |
| Verifier | inside `window-auth` | `protector.rs` on a draft branch: enrolment and unlock through the TPM, which compares, counts and locks out | one typed system call for its TPM operations, held by this service only | Builder |
| Record store | settings service, volume domain 2 | the domain keeps one version and wipes freed space (pull request 1598) | the records of an account as one object, two sides in turn | Builder |
| Keys | Key Service | one `SUPPLY_SECRET` per instance; `LOCK` (system call `0x92`) ends the instance and scrubs it | a fresh instance at every unlock, from the service table; the kernel gates T5f-1 and T5f-2 have no caller yet | Builder |
| Session management | init | lock revokes input, queues and clipboard of every app; init is the only holder of the right to issue a kernel session, in a test profile | start at the screen instead of the desktop; bind the session on the word of the authentication service; lock and unlock as one counted transition | Builder |

One writer per file. The UI workstream writes `ui/native/src/session.rs`, the
login pages of `ui/native`, and the pages in `shell.rs`. Builder writes
`services/auth`, the adapter, `principal.rs`, `auth.rs`, init, the kernel and the
Key Service. A change that crosses this line goes to the other writer as a
request, not as a commit.

## 2. Rules

1. **The password exists in these places only:** the entry buffer of the screen,
   at first use also its confirmation buffer, one AUTH1 message, and the secret
   buffer of the service. Each is erased after use. It is never logged, drawn,
   spoken, copied, kept for a retry or stored.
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
   no bypass after a failure and no second way in.
6. **The screen shows limits; it does not decide them.** Failure counts, delays
   and lockout come from the service and the TPM. A screen that is replaced or
   restarted gains no attempt.
7. **A sign-in needs a TPM that the loader verified.** Every other class starts
   the limited state of ADR-B03-PRODUCT-TPM. A sign-in without a TPM is not
   decided here.
8. **The recovery key is shown once**, at first use, on the screen only. It is
   not spoken unless the person asks, never copied, and never part of a capture
   of the screen.

## 3. What the screen receives and what it must do

The screen drives `SessionFlow` and talks only to `AuthBroker`. The adapter turns
AUTH1 results into the values below; the screen never reads AUTH1. After every
call and every tick of its clock (`advance_time`) the screen first reads
`phase()`, then `last_failure()`.

| `phase()` | The screen shows |
|---|---|
| `AccountSelection` | the accounts, or first use when none exists |
| `CredentialEntry` | entry for the chosen account, with the message of the last failure if any |
| `Authenticating` | that the password is being checked; entry is closed; the person may withdraw |
| `SessionStarting` | that the desktop opens; the screen calls `activate` in the same turn as the granted reply and waits for no app and no person |
| `Desktop` | the desktop |
| `Locked` | the lock page, never an entry field with content |
| `Unavailable` | that sign-in is not possible until a restart; restart and shut down only |

`Unavailable` is final. The flow enters it when a reply is malformed in a way
that cannot be a refusal (a wait that already ended), when the clock moves back,
when the table of waits is full or when a counter is spent. No call leaves it.

A failure arrives as `Error::Auth(failure)` from `submit`, `apply_reply`,
`activate` or `advance_time`. Except where the phase became `Unavailable`, the
flow is back in `CredentialEntry` with an empty field.

| Failure | Meaning | The screen must |
|---|---|---|
| `Denied` | not accepted | say so in plain words, keep the focus in the field; show no count |
| `TemporarilyLocked(policy)` | a wait until `policy.retry_at_ms()` on the screen's clock | disable entry until then, show the time that is left, announce it once; `submit` during the wait returns the same value and sends nothing |
| `TimedOut` | no reply within 30 seconds of `submit` | say that it took too long; the person may try again |
| `Unavailable` from `submit` | this method cannot be used for this account now (`method_available` is false) | say so; offer another method if one exists; this is not the final phase |
| `Unavailable` from a reply or from `activate` | the service has stopped for this boot | say so; offer restart and shut down only |
| `HardwareUnavailable`, `HardwareRemoved` | the TPM cannot be used | as the line above, with the reason in plain words |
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
| `GRANTED` to `ACTIVATE` | `activate` returns `Ok`, after init has bound the session (section 5) |
| `DENIED` | `Denied` |
| `THROTTLED` | `TemporarilyLocked`; the wire carries the wait as a duration, the adapter adds the screen's clock at receipt |
| `LOCKED` to `ACTIVATE` | `ServiceFailure`: a step of the unlock failed and the session stayed locked |
| `UNAVAILABLE` | `Unavailable`; AUTH1 has no reason field yet, so the two hardware values wait for one (Builder) |
| `INVALID`, `BUSY` | `ServiceFailure`; the adapter sends one request at a time, so neither is expected |
| a reply with another request number, size or sender | dropped; the 30 seconds then end in `TimedOut` |

A ticket that ran out is answered with `DENIED` and counts as a failed attempt
at the service. That is why the screen calls `activate` at once. `activate` is
one call that returns when the keys are live or the unlock failed; the adapter
bounds it with the ticket's 30 seconds and returns `TimedOut` after them.

Limits the screen may rely on: a password of 1 to 128 bytes at sign-in and 8 to
128 bytes at first use, no byte below 32 and not 127; a PIN of ASCII digits; an
account name of 1 to 32 bytes of UTF-8; at most 8 accounts, which the service
lists 5 at a time; methods Password and LocalPin.

Every state has a name and a role for assistive technology, works with the
keyboard alone, and announces a change once. The field reports that characters
were typed, never which. Motion follows the motion tokens and has an equal
outcome with reduced motion.

## 4. First use

The service creates the first account in two exchanges, because the person must
copy the recovery key before the account exists
(ADR-O2-RECOVERY-20261210, item 5).

1. The screen sends a name and a password. The service makes the records, keeps
   them in memory without the password, and answers with the recovery key as
   text: 32 symbols in 8 groups of 4, 39 bytes with the 7 hyphens.
2. The screen shows the key and asks the person to type it. Case, spaces and
   hyphens do not count.
3. The screen sends the typed copy. The service compares it. A difference is
   answered with the number of the first group, 1 to 8, that differs or is
   incomplete; the screen marks that group and the person corrects it, as often
   as needed. A match stores the records and is answered with the account.
4. Until that answer the account does not exist. Leaving the page, a lock, a
   restart of the screen or of the service, or 10 minutes without a match
   discards the records; the screen then starts first use again.

The shell has a provisional `ProfileEnrolment` with one call, `create`, and
`EnrolFailure` with `Unavailable` and `Rejected`. The two exchanges replace
`create` by a call that returns the key text, a call that sends the typed copy,
and a call that abandons; `EnrolFailure` gains a value that carries the group
number. The UI workstream writes these in the shell; Builder reviews the
signatures as the owner of the interface and adds the two AUTH1 messages, which
do not exist: AUTH1 has one enrolment message today, without a recovery key and
without a method. What the screen must do: `Unavailable`, say that an account
cannot be made on this machine now, restart and shut down only; `Rejected`,
say that nothing was made and start first use again.

`AuthBroker` has no call for the account list, for a lock by the person or for
withdrawing a request at the service. The UI workstream adds these to the
trait, with a default that refuses, so that every existing broker still
compiles. No call returns or keeps a password. Only the first reply of first
use carries the recovery key, and nothing stores it.

## 5. Who calls whom

**Start (to build).** Init starts the authentication service and the screen. The
screen opens on the account list, or on first use when no account exists. No
Key Service instance holds a secret.

**Sign-in (to build, except the flow in the screen).**
1. Screen: `submit`, which calls `begin(request, password)`. Adapter: AUTH1
   `VERIFY`.
2. Service: the verifier asks the TPM. Accepted: `GRANTED` with a ticket.
3. Screen: `activate`, which calls `activate(request, ticket)`. Adapter: AUTH1
   `ACTIVATE`.
4. Service: signals the kernel (system call `0x93`, first latch), passes the
   first gate, supplies the secret of the account to the fresh Key Service
   instance, which signals the second latch; the second gate opens the keys.
5. Service: reports the account to init, which binds the kernel session. The
   screen never names an account to init. Reply `GRANTED` with the service's
   count of unlocks in this boot. The screen shows the desktop.

**Lock.** The person, the idle time or init asks. Apps lose input at the
request, not at the end, and the lock never waits for the service: init calls
`0x92`, the kernel ends the Key Service instance, scrubs it and advances its
lock epoch. The adapter sends AUTH1 `LOCK`. During a pending `VERIFY` or
`ACTIVATE` the service answers `LOCK` and `CANCEL` with `BUSY` today; until the
service accepts both while it waits (Builder), the adapter sends them when the
pending reply has arrived or its 30 seconds are over, and drops that reply.

**Unlock (to build).** As sign-in, with purpose `Unlock`. The kernel starts a
fresh Key Service instance from the service table. Today a lock is final until
the machine restarts.

## 6. Order of work

- The UI workstream can start now, against `AuthBroker` with a test broker that
  returns each value of section 3. Nothing in the screen waits for Builder.
- Builder: record store, the TPM call, the service loop and the adapter, a Key
  Service instance per unlock, the start at the screen.
- A step is accepted natively only: a wrong password never opens the desktop,
  a restart of the screen or of the service leaves the session locked, and keys
  are gone after a lock.

## 7. Not decided here

Sign-in without a TPM. Fingerprint and the recovery method as ways to sign in.
Several people signed in at once. Lockout that survives a restart is the TPM's;
the count of the service is per boot.
