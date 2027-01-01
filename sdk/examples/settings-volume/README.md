# Native settings over the volume service (U05-N1)

This `no_std` example persists the typed settings of `sdk/settings-core`
through the M6e v6 volume service. Two app instances run, one per volume
domain. Each holds only a send/reply endpoint pair to the service and receives
no block, file, network or administrative right. This is a bounded native
persistence path, not U05 acceptance. It has no UI, account scope, per-user
encryption or rollback protection.

## Adapter (`src/lib.rs`)

`VolumeMedia` implements `SettingsMedia`. Settings slot `i` is volume object
`i` of the app's own domain: objects 0/1 for domain 0 and 8/9 for domain 1,
named `settings-a`/`settings-b`. The domain and epoch come from kernel startup
words, never from the app.

- **read:** STAT, then READ of the current version. The reported length is
  untrusted: anything other than 96 bytes is an I/O error. The bytes must also
  match the FNV sum that STAT reported. `NotFound` reads as an all-zero slot.
  Masking consequence: if both objects are deleted, the store looks blank and
  `initialize` becomes possible again. Deletion requires the domain's own
  endpoint, so this is not a cross-domain path, but this adapter does not
  detect it.
- **write:** STAT for the expected revision, then BEGIN, one 96-byte APPEND
  and COMMIT against that revision. Only a validated COMMIT reply with
  `Io` confirms that the volume service aborted before publishing the table.
  The SET still fails. Recovery rereads the committed record and the user
  may explicitly try again. No automatic resend occurs.
- **flush:** The service flushes before acknowledging COMMIT. After a
  confirmed abort the previous record remains recoverable. Other failures
  block later writes and flushes for this instance, including transport
  `Io`, malformed replies and `Unknown` after an uncertain table write.
  Cleanup of a possibly staged upload is best effort. A later successful
  save does not clear the kernel's failed-I/O accounting for power actions.

Report words written by the app: 480 = generation, 488 = canonical 8-byte
settings encoding as a little-endian `u64` (bit 32 = high contrast), 496 = status, then 40 = 1 and exit 0.

| Status (word 496) | `settings_core::Error` |
|---|---|
| 0 | success |
| 1 | InvalidValue |
| 2 | RecoveryRequired |
| 3 | NotInitialized |
| 4 | NotBlank |
| 5 | Corrupt |
| 6 | UnsupportedVersion |
| 7 | NoPrevious |
| 8 | GenerationExhausted |
| 9 | Media(Io) |
| 10 | Media(Full) |
| 11 | ReadbackMismatch |

## Native cases

Both cases first repeat the volume-docs block-denial probes. Kernel startup
word 112 selects the case.

- **23 `settings` (writable).** Recover. On blank storage, `initialize(S1)`
  then `set(S2)`. On an existing record, verify S2, then `revert` (a new
  generation holding S1). Then check that `Settings::new` refuses scale 301
  and 74 without changing the generation, and that a fresh store recovers the
  same state. The domain-1 instance also checks that STAT of domain-0 object
  0 returns `Access`.
- **24 `settings-recover` (read-only mount).** Recover only. A refusal is
  reported in word 496 and is not an app failure. The kernel mounts the image
  read-only and fails on any broker write or flush.

Per-domain values: domain 0 uses S1 = Light/100 %/motion/standard contrast and
S2 = Dark/150 %/reduced motion/high contrast. Domain 1 uses S1 = System/125 %/
motion/high contrast and S2 = Light/200 %/reduced motion/standard contrast.

## Runner and oracle

`tools/run_settings.py` performs six cold QEMU boots on one image chain.
`tests/test_settings_oracle.py` checks the BOSSET01 decoder, the recovery
selection and the damage helpers on synthetic images without QEMU. The damage
helpers edit settings bytes and then repair the volume's FNV sums in both table
copies, so settings-core's SHA-256 and version checks are what is exercised.

Step 4 differs from the original brief. The brief expected the newest-slot
fallback to give gen 1 = S1, but step 3's revert has already overwritten gen 1
(slot 0 holds gen 3 = S1 and slot 1 holds gen 2 = S2). The reachable and
checked result is therefore gen 2 = S2.

## Commands

```sh
cargo +1.101.0 test --locked --manifest-path sdk/examples/settings-volume/Cargo.toml --target-dir "$PWD/target"
cargo +1.101.0 clippy --locked --manifest-path sdk/examples/settings-volume/Cargo.toml --target-dir "$PWD/target" --all-targets -- -D warnings
cargo +1.101.0 fmt --manifest-path sdk/examples/settings-volume/Cargo.toml --all -- --check
python3 -B sdk/examples/settings-volume/build.py            # x86_64-unknown-none ELF
python3 -B sdk/examples/settings-volume/build.py clippy
python3 -B sdk/examples/settings-volume/build.py --bin settings-service   # resident service ELF
NOS_BUILD_DIR=build/s python3 -B tools/build.py --kernel-feature test-volume-settings
NOS_BUILD_DIR=build/r python3 -B tools/build.py --kernel-feature test-volume-settings-recover
python3 -B tools/run_settings.py --settings-build build/s --recover-build build/r
```

The stages are deliberately absent from `tools/test_volume.py` PLAN, so the
workflow stage-count pins stay unchanged. No CI workflow runs this example yet.

## Shared wiring

The shared wiring lives in `kernel/Cargo.toml` (features
`test-volume-settings` and `test-volume-settings-recover`) and in
`kernel/src/m2/m3/volume.rs`. In that file, cases 23/24 are added to `case()`,
24 is added to `read_only()`, and the markers `SETTINGS`/`SETTINGS_RECOVER`
are new. Slot B's words 488/496 are printed only for cases 23/24.
`tools/build.py` adds `VOLUME_SETTINGS_CASES` and the settings-app ELF
override. `run_settings.py` refuses to run and names the missing edit when any
part is absent.

## Resident service protocol (SET1)

`settings-service` (`src/service.rs`) is the resident counterpart of
`settings-app`; `proto` holds its host-tested wire protocol and handler. The
product window session (kernel feature `native-window-session-settings`, enabled
by `native-window-session-net`) launches it in the last slot on volume slot 3,
the system domain of volume table v4 (`kernel/src/m2/m3/window_settings.rs`,
issue #1198 part D). The kernel rebuilds the compositor link with every group
construction and changes startup word 192; the service then re-reads words 72,
80 and 184. The service answers only once the volume has mounted, so the
compositor re-issues an expired GET until a record is confirmed. An exit, fault
or invalid return of the service ends only that slot (`WINDOW:SETTINGS:ENDED`):
the compositor keeps its local defaults and nothing restarts the service.
Native evidence so far is the compositor's connect GET
(`WINDOW:SETTINGS:SERVED`) and a local start-up exit injection; no native SET
on the system domain and no native group restart with the service have run yet.

Messages are 96 bytes (INP1 layout), tag `0x424f535345540001`: magic `SET1`,
version 1, op u16 (reply = op | `0x8000`), id, epoch, status (0 in requests),
value at 32..40, remaining bytes zero, except four bytes of a reply: byte 40 is 1 when the
volume may miss the last saved change, byte 41 is the correction of the clock in
quarter hours (signed, −56 to 56), and byte 42 is the number of the keyboard layout. Without
a readable record both are 0. When the record is whole but of a later schema, the answer is
DEFAULTED with byte 43 at 2, and `value` and bytes 41 and 42 are what that record tells; every
change is refused. Byte 43 of a DEFAULTED reply is 1 when the store is not empty and cannot be
read. `value` is the full `Settings` report-word
encoding (theme bits 0–7, reduced motion bit 8, time zone 9–14, no motion
bit 15, text scale 16–31, contrast bit 32, the high bits of the time zone 33–35, no document names on the desktop bit 39, pointer size 40–47, keep-visible
bit 48, right primary button bit 49, blank timer 50–52, lock timer 53–55,
language 56–62 and sticky keys bit 63). None sets both motion bits.
Bit 15 alone is invalid. SET1 and the [slot schema](../../settings-core/README.md)
use the same eight-byte value codec. It rejects unknown values and any set
unused bit. The stored schema version depends on the current and
previous values, on the correction and on the keyboard layout.

| Op | Request | Reply |
|---|---|---|
| 1 GET | value 0 | status + current value |
| 2 SET | encoded `Settings` | status + value |
| 3 CORRECT | the correction in the low byte, other bytes zero | status + current value |
| 4 KEYBOARD | the number of the layout in the low byte, other bytes zero | status + current value |

| Status | Meaning |
|---|---|
| 0 COMMITTED | `value` is the committed record (SET, CORRECT and KEYBOARD: confirmed durable) |
| 1 DEFAULTED | blank or corrupt store; `value` is the defaults (shell shows a notice) |
| 2 UNAVAILABLE | media read error; `value` 0 |
| 3 REJECTED | SET, CORRECT or KEYBOARD value invalid; nothing written |
| 4 FAILED | SET, CORRECT or KEYBOARD not confirmed; `value` is the record still reported |

Requests from any sender other than the configured compositor PID, with
capabilities, or failing any exact check get no reply and change no state; they
are only counted. A SET, CORRECT or KEYBOARD on a blank store initializes it; a corrupt store is
never reformatted.

TEST only: `build.py --bin settings-service --test-write-fault` (cargo feature
`test-write-fault`) fails the first COMMIT while serving with `Io` before it is
sent, after BEGIN and APPEND; the adapter then sends ABORT and the service
replies FAILED, and report word 40 becomes 2. `tools/build.py` builds it only for
the TEST kernel feature `test-window-session-net-settings-fault`
(`tools/run_window_session_net.py --case settings-write-fail`), never for the
product feature `native-window-session-net`.

## Sign-in records (SIR1)

`records` stores the O2 record sets of the sign-in service (AUTH) in the system
domain: side A is object 19 (`sign-in-a`), side B object 20 (`sign-in-b`). A side
is one object of at most 4096 bytes, so one COMMIT stores a whole set. The service
does not interpret the bytes; `keyring_core::o2::side` packs them. The native
adapter receives the kernel-configured AUTH endpoint and PID and validates the
sender before handling a request.

Messages are 256 bytes, tag `0x5349474e494e0001`. Bytes 0..32 are laid out as in
SET1, with magic `SIR1`; then revision, total and offset (u64 each), side and data
length (u8 each), zeros up to byte 64, and up to 192 bytes of data.

| Op | Request | Reply |
|---|---|---|
| 3 read side | revision and total 0, then those of the first reply | revision, total and data; total 0 is an absent side |
| 4 write side | expected revision, total and data | TAKEN, and after the last part the result |
| 5 delete side | expected revision | the new revision |

| Status | Meaning |
|---|---|
| 0 DONE | read, or stored durably |
| 1 TAKEN | part of a write received; nothing stored yet |
| 2 STALE | not at the expected revision; this request changed nothing |
| 3 REJECTED | does not continue the running read or write, which has ended; this message changed nothing |
| 4 FAILED | not readable now, or certainly not stored |
| 5 UNCERTAIN | may or may not be stored; read the side again |
| 6 DAMAGED | read only: stored, but the bytes are damaged; `revision` is the one with which a write replaces the side |
| 7 PENDING | read only: initial storage is unpublished or its read timed out; neither side is known absent |
| 8 NEWER | read only: a newer release wrote the volume, or a side longer than this version has; nothing replaces it |

AUTH retries a pending initial read with a new request identity on its existing
readiness cadence. Both sides must be read successfully before first use is
offered. Definitive failures and malformed replies remain unavailable; mutation
outcomes retain their existing `UNCERTAIN` handling.

A repeated request can get STALE, and a repeated last part REJECTED, although the
first one was stored. Reading the side shows which revision it has.

A read or write that is not finished ends when AUTH sends any other valid request,
when AUTH ends, or after 400,000 service turns. Messages from any other sender,
and malformed ones, get no reply and change no state.
