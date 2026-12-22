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
| Screen: pages and their flow | compositor shell | `SessionFlow` and `AuthBroker` in `ui/native/src/session.rs`; pages Lock, Users, Auth, Password and Unlocking in `sdk/examples/window-session/src/shell.rs`; `Page::Login` in `ui/native` | Orbital v2 presentation of every state in section 3, first use (section 4), accessibility | UI workstream |
| Broker adapter: `AuthBroker` over AUTH1 | compositor shell | `UnavailableBroker`; `PrincipalBroker`, which starts the session identity inside `activate` | the adapter | Builder |
| Authentication service | `window-auth` | sans-IO core and AUTH1 wire in `services/auth`; a process that only queries the lock epoch, in one opt-in profile | the service loop, its endpoint, the verifier, the record store, the kernel signal | Builder |
| Verifier | inside `window-auth` | `protector.rs` on a draft branch: enrolment and unlock through the TPM, which compares, counts and locks out | one typed system call for its TPM operations, held by this service only | Builder |
| Record store | settings service, volume domain 2 | the domain keeps one version and wipes freed space (pull request 1598) | the records of an account as one object, two sides in turn | Builder |
| Keys | Key Service | one `SUPPLY_SECRET` per instance; `LOCK` (system call `0x92`) ends the instance and scrubs it | a fresh instance at every unlock, from the service table; the kernel gates T5f-1 and T5f-2 have no caller yet | Builder |
| Session management | init | lock revokes input, queues and clipboard of every app | start at the screen instead of the desktop; lock and unlock as one counted transition | Builder |

One writer per file. The UI workstream writes `ui/native/src/session.rs`, the
login pages of `ui/native`, and the pages in `shell.rs`. Builder writes
`services/auth`, the adapter, `principal.rs`, `auth.rs`, init, the kernel and the
Key Service. A change that crosses this line goes to the other writer as a
request, not as a commit.

## 2. Rules

1. **The password exists in three places only:** the entry buffer of the screen,
   one AUTH1 message, and the secret buffer of the service. Each is erased after
   use. It is never logged, drawn, spoken, copied, kept for a retry or stored.
2. **The screen holds no key, record or TPM handle.** A ticket is opaque, valid
   for 30 seconds and for one attempt.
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

The screen talks only to `AuthBroker`. The adapter turns AUTH1 results into the
values below; the screen never reads AUTH1.

| The screen receives | Meaning | The screen must |
|---|---|---|
| `BrokerReply::granted` | the password was accepted; keys are not live yet | call `activate` at once and show that the desktop opens |
| `activate` returns `Ok` | keys are live, the session identity is started | show the desktop |
| `AuthFailure::Denied` | not accepted | say so in plain words, empty the field, keep the focus in it; show no count |
| `AuthFailure::TemporarilyLocked(policy)` | a wait until `policy.retry_at_ms()` | disable entry until then, show the time that is left, announce it once |
| `AuthFailure::TimedOut` | no reply within 30 seconds, or the ticket ran out | return to entry and say that it took too long |
| `AuthFailure::Cancelled` | the person or a lock withdrew the request | return to entry without a message |
| `AuthFailure::Unavailable` | no sign-in until the machine restarts | say so; offer restart and shut down only |
| `AuthFailure::HardwareUnavailable`, `HardwareRemoved` | the TPM cannot be used | as `Unavailable`, with the reason in plain words |
| `AuthFailure::ServiceFailure`, `InvalidReply` | the service failed or sent a wrong reply | stay locked, say that sign-in failed, allow one new attempt by the person; never retry by itself |

Limits the screen may rely on: a password of 1 to 128 bytes at sign-in and 8 to
128 bytes at first use; an account name of 1 to 32 bytes of UTF-8; at most 8
accounts, listed 5 at a time; methods Password and LocalPin.

Every state has a name and a role for assistive technology, works with the
keyboard alone, and announces a change once. The field reports that characters
were typed, never which. Motion follows the motion tokens and has an equal
outcome with reduced motion.

## 4. First use

The service creates the first account in two exchanges, because the person must
copy the recovery key before the account exists
(ADR-O2-RECOVERY-20261210, item 5).

1. The screen sends a name and a password. The service answers with the recovery
   key as text: 32 symbols in 8 groups of 4.
2. The screen shows the key and asks the person to type it. It may mark the
   first symbol that differs.
3. The screen sends the typed copy. The service compares it, stores the records
   and answers with the account. Until that answer the account does not exist,
   and leaving the page creates nothing.

AUTH1 has one enrolment message today, without a recovery key; the two messages
are Builder's to add. `AuthBroker` has no call for the account list, for first
use, for a lock by the person, or for withdrawing a request. The UI workstream
adds these to the trait, with a default that refuses, so that every existing
broker still compiles; Builder reviews the signatures as the owner of the
interface. No call returns or keeps a password or a recovery key.

## 5. Who calls whom

**Start (to build).** Init starts the authentication service and the screen. The
screen opens on the account list, or on first use when no account exists. No
Key Service instance holds a secret.

**Sign-in.**
1. Screen: `begin(request, password)`. Adapter: AUTH1 `VERIFY`.
2. Service: the verifier asks the TPM. Accepted: `GRANTED` with a ticket.
3. Screen: `activate(request, ticket)`. Adapter: AUTH1 `ACTIVATE`.
4. Service: signals the kernel (system call `0x93`, first latch), passes the
   first gate, supplies the secret of the account to the fresh Key Service
   instance, which signals the second latch; the second gate opens the keys.
5. Reply `GRANTED` with the lock epoch. `PrincipalBroker` starts the session
   identity. The screen shows the desktop.

**Lock.** The person, the idle time or init asks. The adapter sends AUTH1 `LOCK`,
init calls `0x92`, the kernel ends the Key Service instance, scrubs it and
advances the lock epoch. Apps lose input at the request, not at the end.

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
