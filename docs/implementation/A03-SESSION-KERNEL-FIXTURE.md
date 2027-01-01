# A03 session principal: kernel ABI and TEST fixture (K1c)

Status: implementation contract for GOLF K-KERNEL box K1c (A03 box 3). It
implements the kernel part of `docs/handoffs/A/A03-SESSION-PRINCIPAL-SPEC.md`
(K, U and B GO on `3a55f66c`; K GO on revision 4, `8f26c73b`). TEST-only: the session service is a labelled
probe, and "authenticated" is the kernel bootstrap opening the first session.
Single-CPU only; the SMP retirement path (asynchronous step 3) is not built.

## Syscalls (`test-session-principal`)

Every unused argument must be 0 (else `Invalid` -1). Errors are the
`capability_core::Error` codes; success returns `rax = 0` and the value in
`rdx`.

| No. | Call | Arguments | `rdx` on success |
|---|---|---|---|
| `0xD0` | `session_of` | `observe_handle, pid, out_ptr` | 0; writes 40 bytes |
| `0xD1` | `session_query` | `observe_handle, key, out_ptr` | 0; writes 40 bytes |
| `0xD2` | `session_open` | `issue_handle, user_id` | new key |
| `0xD3` | `session_set_state` | `issue_handle, key, state` (1 Active, 2 Locked) | `unlock_epoch` |
| `0xD4` | `session_retire` | `issue_handle, key` | number of bound processes ended |

The 40-byte output is five little-endian `u64` words `[key, user_id, state,
unlock_epoch, switch_epoch]`. `switch_epoch` advances for every other live
session whenever a session becomes `Active` (revision 4). It never wraps: a
session whose `switch_epoch` would overflow is retired instead and its
processes are reaped before `session_open`/`session_set_state` returns; the
activation itself proceeds (spec 4.1, N13a; host-tested). The kernel validates the complete writable output range
before reading the engine; a refused call writes nothing. Refusals:
`BadHandle` -4 (no such handle), `Type` -6 (wrong object type, or an unbound
PID for `session_of`), `Access` -5, `Closed` -9 (PID not live), `Revoked` -10
(stale, retiring, retired or forged key), `Quota` -7, `Fault` -3 (bad output
pointer). `session_retire` ends every bound process through the kernel's
non-SMP termination path before it returns. When the `SESSION_ISSUE` holder
itself ends, its sessions become `Retiring` in the same teardown and the
kernel's session reap (run before the fixture's acceptance poll) ends their
processes, mirroring orphan reaping.

Runtime wrappers (`sdk/runtime/src/native.rs`, behind no feature):
`session_of(observe: u64, pid: u64) -> Result<[u64; 5], Error>`,
`session_query(observe: u64, key: u64) -> Result<[u64; 5], Error>`,
`session_open(issue: u64, user: u64) -> Result<u64, Error>`,
`session_set_state(issue: u64, key: u64, state: u64) -> Result<u64, Error>`,
`session_retire(issue: u64, key: u64) -> Result<u64, Error>`.
Older profiles return `NoSys` -2.

### `0xD5 assist_of` (`test-session-assist` and a product with a sign-in; U04 S3b)

`0xD5 assist_of(observe_handle, pid, out_ptr)` implements item 5 of
ADR-U04-ASSIST-RIGHTS-20261209. It writes five words, `[assist_mask, key,
state, unlock_epoch, switch_epoch]`. The mask holds only `ASSIST_READ` and
`ASSIST_ACT`, and the record never carries the user ID. Argument rules and
refusals are those of `0xD0`. After the engine has accepted the handle and
PID, the kernel also answers `Access` -5 unless exactly one `SESSION_OBSERVE`
holder with one node exists. This is the native census of item 5, and only a
valid observer learns its result. The `test-session-assist` manifest grants A one
`ASSIST_READ`, and O checks the record in steps 3, 5 and 6 (Active, Locked,
the new epoch after unlock, and `Closed` after retire). A checks that neither
a forged handle nor its own ASSIST handle is accepted as `SESSION_OBSERVE`.
In a product with a sign-in the compositor is the one holder. There `0xD0` and `0xD1`
answer `NoSys` for everybody, because they carry the user ID. The compositor does learn
the session key, from `0xD5`; a key opens nothing without `SESSION_ISSUE`.
Every other profile routes `0xD5` to the reserved range, which answers `NoSys`
-2 before argument validation. The plain `test-session-principal` probe
asserts that answer, for malformed calls as well. The kernel's session
`CALLS` and `NOSYS` counters do not count `0xD5` yet (open item F5).
`test-session-assist-census`
also gives S a second `SESSION_OBSERVE`. There O expects `Access`, with
nothing written, for every otherwise valid query, and the runner case
`census` requires `SESSION:CENSUS:PASS`. Runtime wrapper:
`assist_of(observe: u64, pid: u64) -> Result<[u64; 5], Error>`. Runner:
`tools/run_session_principal.py --case assist`, which also requires
`SESSION:ASSIST:PASS`.

## Fixture manifest (`kernel/src/m2/m3/session_fixture.rs`)

Four processes from one probe ELF (`session-probe`), role in DATA word 0:

| Slot | Role | Binding | Rights |
|---|---|---|---|
| 0 | S: session service (labelled TEST) | unbound | `SESSION_ISSUE` |
| 1 | O: observer (broker stand-in) | unbound | `SESSION_OBSERVE` |
| 2 | A: app | session K (user 7) | none |
| 3 | H: helper | unbound | none |

Kernel bootstrap opens session K for user 7 on S's behalf (FIXTURE: stands in
for sign-in after authentication) and registers A into it. Endpoints: S owns
`s_recv`; O and A hold `SEND` to it. O owns `o_recv`; S holds `SEND` to it.
A owns `a_recv` (never sent to; A blocks on it). H owns `h_recv`; O holds
`SEND` to it.

DATA words written by the kernel (all other words in 32..512 are 0):

| Offset | S | O | A | H |
|---|---|---|---|---|
| 0 | role 0 | role 1 | role 2 | role 3 |
| 56 | issue handle | observe handle | 0 | 0 |
| 64 | key K | key K | 0 | 0 |
| 72 | A's PID | A's PID | S's issue handle value (forged) | S's issue handle value (forged) |
| 80 | send to O | send to S | send to S | 0 |
| 88 | `s_recv` | `o_recv` | `a_recv` | `h_recv` |
| 96 | 0 | H's PID | 0 | O's PID |
| 104 | 0 | own PID | 0 | 0 |
| 112 | 0 | send to H | 0 | 0 |

Probe result words: 240 = last step reached, 248 = 1 only when every check
passed. Exit code 0 on success, otherwise the failing step number.

## Protocol

Message tags (one `u64` payload word where noted): `1` A_READY, `2`
O_READY, `3` LOCKED, `4` UNLOCKED, `5` RETIRED, `6` NEWKEY(key), `7` ACK.

1. **A:** `session_open(forged, 7)` and `session_of(forged, A)` are refused
   with `BadHandle` or `Type` (the copied value names nothing, or one of A's
   own unrelated objects; which one depends on A's slot layout); send A_READY to S; then block on `a_recv` with no deadline
   (it is ended by step 6).
2. **H:** `session_open(forged, 7)` and `session_query(forged, K)` are
   refused with `BadHandle` or `Type`; wait for ACK from O (so H is live and unbound during O's
   check); exit 0.
3. **O:** `session_of(A)` = `[K, 7, 1, 0, 0]`; `session_query(K)` equal;
   `session_of(H)` = `Type`; `session_of(own PID)` = `Type`;
   `session_of(0xFFFF)` = `Closed`; `session_query` of `0`, `K + 1`,
   `K ^ (1 << 32)`, `2 | 1 << 32` = `Revoked`; `session_open(observe, 7)` =
   `Type`; raw `0xD0` with a nonzero 4th argument = `Invalid`; raw `0xD0`
   with `out_ptr = 0` = `Fault`. Send ACK to H, then O_READY to S.
4. **S:** receive A_READY and O_READY (any order); `session_of(issue, A)` =
   `Type`; `session_open(issue, 0)` = `Invalid`; `session_set_state(K, 9)` =
   `Invalid`; `session_set_state(K, Locked)` = 0; send LOCKED; await ACK.
5. **O:** on LOCKED: `session_of(A)` = `[K, 7, 2, 0, 0]`; ACK. **S:**
   `session_set_state(K, Active)` = 1; send UNLOCKED; await ACK. **O:**
   `session_of(A)` = `[K, 7, 1, 1, 0]`; ACK.
6. **S:** `session_retire(K)` = 1 (A ended); `session_retire(K)` again =
   `Revoked`; send RETIRED; await ACK. **O:** `session_of(A)` = `Closed`;
   `session_query(K)` = `Revoked`; ACK.
7. **S:** `session_open(issue, 7)` = `K2` with `K2 == 2 << 32` (slot 0,
   generation 2); send NEWKEY(K2); await ACK. **O:**
   `session_query(K2)` = `[K2, 7, 1, 0, 0]`; `session_query(K)` = `Revoked`;
   ACK; write results; exit 0. **S:** write results; exit 0.

## Kernel acceptance (`poll`)

PASS only when S, O and H exited with code 0 and word 248 = 1, A was ended by
exactly one `session_retire` and never exited or faulted on its own, any other
exit or fault fails, `check_invariants` holds after S's exit retired K2, the
engine holds no process, handle, node, endpoint or queued message, and all
frames return to the baseline. Markers:
`SESSION:MANIFEST:PASS`, `SESSION:RETIRE:KILLED=1`, `SESSION:PRINCIPAL:PASS`;
any failure prints `SESSION:FAIL:<reason>` and the run never exits 33.
