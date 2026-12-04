# S09 R5 step 1: the native `dest-format` stage (design note)

**Status:** design only, read against `main` `c672beff`. Nothing here is
implemented except the host pass rule (section 7). Specialist K reserved
`test-volume-dest-format` and the `test-volume-dest-*` prefix on 3 December
2026 (HANDOFF K), with three conditions: B's GO on the new grants next to K's
kernel review, with the sector bounds exact and fail-closed; a build-list
entry and a native raw 33 for every stage plus one red control; and the
`DEST:IO:*` and `DEST:HANDLES=` lines are read-only evidence that grants
nothing. Parent: `S09-DESTINATION-SERVICE.md` section 7 ("New stages",
"Evidence lines") and 8.2 R5. Refs #610.

## 1. Purpose and scope

`dest-format` is the first native R5 stage: on a blank disk 1, the destination
service runs FORMAT once and leaves two byte-identical catalog copies with
sequence 1, and writes no other sector (section 7). This note fixes the
profile, the binaries, the kernel grants and counters, the runner, the markers
and the host oracle check for that one stage. The other R5 stages
(`dest-export`, `dest-export-2`, `dest-restore`, `dest-grant-once`) reuse the
same profile family and follow in later steps.

## 2. Preconditions as they stand on `main`

| R5 precondition (8.2) | State at `c672beff` |
|---|---|
| O4 (a)–(c) | decided by the owner on 24 November 2026 (8.1); `dest-format` takes O4 (c) option (b), the deterministic test destination ID |
| Production archive verifier linked | done on the host (PR #505) |
| R3 cross-check and reverse differential in a hosted gate | **done**: `host-quality` step "S09 R3 destination oracle" (`.github/workflows/ci.yml` lines 205–228) runs both directions fail-closed, pinned by `test_s09_destination_cross_check_runs_both_directions_fail_closed`. The R5 status line of 8.2 is stale on this point |
| P10 lint of the non-test library build | **done**: `ci.yml` line 203 (`clippy -p destination-core --lib --no-default-features --target x86_64-unknown-none -D warnings`) |
| K5 broker contract, F1/F2 fixtures | the M6e `PLAN` stage `k5` (`tools/test_volume.py` line 82) |
| Test profile with `monotonic-clock` | **open**: this note, section 3 |
| Destination service binary, dialog driver | **open**: sections 4 and 5 |
| `DEST:*` kernel counters | **open**: section 5 |

## 3. Kernel profile (reserved by K)

```toml
# S09 R5 dest-format: destination service on a blank device-1 disk,
# deterministic test destination ID (O4 (c) option (b)); test-only.
test-volume-dest-format = ["test-volume-archive-device", "monotonic-clock"]
```

- **Name.** `test-volume-dest-format`; later R5 stages use the same prefix
  (`test-volume-dest-export`, `-export-2`, `-restore`, `-grant-once`).
- **Base.** `test-volume-archive-device` gives the test-only second virtio-blk
  disk at `00:06.0` and inherits the `compile_error!` that forbids
  `native-system` (`kernel/src/m2/m3/volume.rs` line 15). `monotonic-clock`
  supplies the -8 bound of 2.7, which R5 requires and which no volume-fixture
  profile enables today. Whether this feature combination builds is
  unchecked.
- **Exclusions.** A `compile_error!` against `test-volume-k5`,
  `test-volume-o13-latch` and `test-volume-o13-latch-0x44`, as `k5` already
  has (`volume.rs` line 736).
- **Case number.** 34 in `case()` (`volume.rs` line 807 ends at 33).

## 4. Ring-3 binaries

| Binary | Source (proposed) | Role | Build feature |
|---|---|---|---|
| destination service | new crate `services/destination-native` (`no_std` ring-3 entry around `destination_core::service`); `destination-core` keeps `#![forbid(unsafe_code)]` | the service of 2.1: one control lane, the operation lanes, the disk-1 scope | `test-dest-id`: FORMAT writes a fixed 16-byte ID, holds no `Entropy` handle, and prints `DEST:ID:TEST-ONLY` as its own line before the FORMAT evidence lines (each numbered line once, as `tools/dest_format_check.py` reads them). Off by default; `tools/build.py` enables it only for a `test-volume-dest-*` profile build and refuses it for every other profile (a ring-3 crate cannot see kernel features, so the build tool is the gate, with a host test of that refusal) |
| dialog driver | test-only ring-3 app `dest-dialog` | the scripted control-lane client of R5 (4.3) | none: this app is test-only and is never part of a product profile |

`tools/build.py` builds both with their own target directories, like the
portal app (`build.py` lines 448–464), and passes `NOS_DEST_SERVICE_ELF` and
`NOS_DEST_DIALOG_ELF`.

**Dialog script for `dest-format`:**
1. INFO: expect `NotFound` -19 (blank candidate, 2.6).
2. FORMAT: expect `Ok`.
3. INFO: expect `Ok`, with 0 entries, `next_free` 16 (formatted minus free
   sectors) and formatted count 2040. INFO carries no catalog sequence, so
   sequence 1 is checked through the disk oracle (section 7) and the
   service's kernel-formatted `DEST:CATALOG:SEQ=` word, not through INFO.
4. Exit. A failed reply latches the script (B's T2): no later step runs.

The driver sends no BIND in this stage.

## 5. Kernel grants and counters

- **Destination service:** BLOCK READ, WRITE and FLUSH on the disk-1 scope,
  RECV on the control lane, and SEND on the driver's reply endpoint (B's
  design GO c7386559783, SG1–SG4: no DERIVE, no TRANSFER, built only on the
  `test-volume-dest-format` manifest path). It holds no `Entropy` handle.
- **Dialog driver:** SEND on the control lane and RECV on its own reply
  endpoint, nothing else. Both endpoints carry data-only messages: a reply
  with an attached handle is refused (SG4).
- **Masks.** `DEST:HANDLES:*` prints the rights mask of every dest handle:
  the service's block READ|WRITE|FLUSH, control RECV and reply SEND; the
  driver's control SEND and reply RECV; and a handle count per process,
  proven with `stats`/`process_usage` after the originals are closed (SG2).
- **Scope.** Disk-1 sectors 4..2044 (2040 sectors), so 2.6's formatted count
  is 2040. Sectors 0–3 and 2044–2047 are canaries that the runner checks are
  unchanged. This mirrors device 0's `FIRST_SECTOR` 4.
- **Counters.** The broker counts `DEST:IO:READS|WRITES|FLUSHES`, keyed by the
  destination object key, the way `archive_ops` keys `VOLUME:ARCHIVE` today.
  It also records the sequence of writes and flushes. The `Engine` emits
  `DEST:HANDLES=` per process. These are kernel counts, not service
  self-reports (section 7).

## 6. Markers and pass rule

The pass needs every one of these, plus the raw QEMU exit code 33:

| Marker | Expected | Source |
|---|---|---|
| `DEST:ID:TEST-ONLY` | present | service, its own line before the FORMAT evidence |
| `DEST:CATALOG:SEQ=` | 1 | service report, checked against the oracle |
| `DEST:ENTRIES=` | 0 | service report, checked against the oracle |
| `DEST:NEXT_FREE=` | 16 | service report, checked against the oracle |
| `DEST:IO:WRITES=` and the write/flush sequence | exactly FORMAT's commit order of 2.7, over sectors 0–7 of the scope only | kernel broker |
| `DEST:IO:READS=` | FORMAT's full-scope blank scan (2.6) | kernel broker |
| `DEST:HANDLES:*` | service and driver hold exactly the grants of section 5 (masks 97/2/1 and 1/2, counts 3 and 2, 14 escape probes refused) | kernel `Engine` |
| `DEST:DENIALS=` | 0 | service report (supports only, 7) |
| `DEST:CASE:dest-format:PASS` | present | runner |

## 7. Host oracle check

Implemented as `tools/dest_format_check.py` (`check_output`, `check_image`,
`check_kernel` for the kernel-counted lines with the values of `KERNEL`;
the fixed test ID `DEST-TEST-ONLY\x00\x01`), with host tests in
`tests/test_volume_dest_format_check.py` covering one good run and each mutation
below. After the run, `tools/destination_disk.py` parses the disk-1 image with the
scope (4, 2040) taken from the profile. It requires:
- an all-zero input scope (2.6), so a reused or pre-formatted image fails;
- a mounted state, sequence 1, 0 records, `next_free` 16 and formatted count 2040;
- copies A and B byte-identical, and the destination ID equal to the fixed test ID;
- scope sectors 8–15 all zero;
- every scope sector from 16 to the end, and both canary ranges, byte-identical
  to the blank input image.

**Killing mutations**, each of which must fail the stage:
- FORMAT writes copy A only;
- FORMAT writes a byte into sector 8;
- a flush in FORMAT's sequence is skipped (the broker's sequence check);
- the service draws no fixed ID while the label is still printed, or prints
  no label with the fixed ID (the oracle's ID check against the label);
- a scope that starts at disk-1 sector 0 (canary check).

## 8. Runner and gate

- `tools/run_volume.py`: a fresh case `dest-format` with a writable disk 1
  of 2048 sectors, canaries around the all-zero scope (4, 2040), not in
  `DISK_CASES` or `DISK1_READ_ONLY`; it is judged by `tools/dest_format_check.py`.
  Measured on the first native run: READS 8224 = (2040 + 16) × 4 broker reads
  of 128 bytes, ORDER `0xF0123F4567F`. A red control with D1 bypassed (the
  relative sector used as absolute) ends with raw exit 35 and
  `VOLUME:FAIL:APP_RESULT`. No broker refuses the bypass (B R1 on #840): the dest
  object skips `auth.sector` and the lane checks only device capacity, so INFO's
  catalog read of relative 0 reaches the canary at disk-1 sector 0 and the dialog
  stops at step 0 with `DIALOG_FAILURE` 32, before FORMAT writes. `dest_scope::absolute`
  is therefore the only kernel scope layer for the dest object; the R5 product
  profile adds a second one.
- `tools/test_volume.py`: a `PLAN` entry `("dest-format", None)`. It needs a
  fresh disk 0 only so the boot reaches the service.
- The M6e stage count rises by one. The workstream moves its own stage-count
  pin atomically in the implementing PR (owner decision of 24 November 2026).

## 9. CI job spec (for Specialist CI)

There is no new hosted job. The R3 cross-check, the reverse differential
(C3) and the P10 lint already run in `host-quality` (section 2). The
implementing PR only:
1. adds `test-volume-dest-format` to the M6e native gate's profile list, and
   `dest-format` to its stage plan;
2. moves the M6e stage-count pin and the `ci-impact` catalogue entry for the
   new paths (`services/destination-native/**` and the dialog app), in the
   same PR.

CI is asked to confirm that the M6e gate's runtime budget allows one more
stage, and whether `services/destination-native/**` should trigger the native
M6e gate or only `host-quality`.

## 10. Order of work

1. K reserves `test-volume-dest-format` (and the `test-volume-dest-*` prefix),
   or proposes another name.
2. Build `services/destination-native` with `test-dest-id`, with host tests
   for the feature gate and the label. **Host part done:** the evidence
   writer, `TestId` and `tools/build.py` `dest_service_features`, pinned by
   `tests/test_volume_destination_native.py`; the ring-3 entry follows with step 4.
3. Build the `dest-dialog` app. **Host part done:** `destination_native::dialog`
   (only with `test-dest-id`, B's D3) scripts INFO, FORMAT, INFO and checks
   every reply; `services/destination-native/tests/dialog.rs` runs it against
   the real core on a RAM disk, including the boot FLUSH plus FORMAT's write
   and flush order and five reply mutations. INFO carries no catalog
   sequence, so sequence 1 rests on the service evidence and the oracle.
4. Make the kernel changes: profile, case 34, grants, `DEST:*` counters.
5. Add the runner case and the `PLAN` entry; run locally under QEMU TCG with
   raw exit 33 and the oracle check.
6. Open a draft PR with the pin moves; B reviews the Security Floor parts (the
   test-ID feature gate, the grants).
7. Landing record (R's five-field check for GOLF-2). Done in the step-4 PR:
   each M6e stage records `kernel_feature`, the kernel, loader and ring-3
   ELF SHA-256 values, and the gate summary carries `source_commit` next to
   `source_sha256`. M6e runs on `merge_group`, which binds the queue commit.
   The hosted red control is the M6e stage `dest-format-red` (kernel feature
   `test-volume-dest-format-red`, reserved by K). It bypasses only D1, the
   relative sector used as absolute. `run_volume.check_red` accepts the stage
   only with raw exit 35, `VOLUME:DEST:DIALOG_FAILURE` 32 with `VOLUME:APP_STEP` 0
   and `VOLUME:FAIL:APP_RESULT` (the pinned lines of `RED`, so a failure for
   another reason is refused), no pass marker and disk 1 unchanged, and the gate summary marks it `red_control`. A raw 33 there
   fails. The M6e plan is now 37 runs.
   Open, for the next code steps:
   - an R5 product profile, and the native N19/N20 stages (R5/R6 mapping of
     VOLUME-ENDPOINT-BINDINGS.md 5.1);
   - R5 native, R6 and R8 evidence with a committed record under a new
     `docs/verification/` child directory. Artifact and image retention stays
     with CI.

## 11. TEST-only reply-facility loss stages

The `dest-format-revoke` and `dest-format-closed` profiles use fresh blank
device-1 images and one INFO request before any loss. They use separate,
mutually exclusive kernel features and compile the dialog's loss sequence only
with `facility-loss-test`. Neither sends FORMAT, EXPORT, RESTORE or a block
write. The existing D1 scope and the ordinary `dest-format`/red-control paths
remain in force. The M6e plan and both hosted stage-count pins contain 39 runs.

The Revoked dialog exits after the INFO reply. Process exit revokes its issued
reply endpoint. The kernel attempts one actual `SEND` on the existing service
handle and requires `Revoked` (-10), before the service exits. An unexpected
successful SEND fails the TEST stage. No later client request runs the service's
`ReplyProbe`, and this stage makes no service-latch claim. Its final kernel
counters require 64 block READs, zero WRITEs, one boot FLUSH, one service
reply and one dialog request; the independent host oracle requires disk 0 and
disk 1 to be byte-identical to their pre-run images.

The Closed dialog closes its last reply RECV after the first INFO reply and
sends two later control requests without waiting for replies. The service
queries `IPC_WAIT` with deadline zero before handling each request. The first
failed probe must latch facility loss once, with `Closed` (-9); the later
requests return Access (-5). The service records both actual reply-SEND
refusals; the kernel requires both to be `Closed` (-9) and independently
attempts a SEND on the same handle. It checks the reported transition/status
and requires one service reply, three dialog
requests, 64 READs, zero WRITEs and one boot FLUSH. The host checks these
lines and both images. Terminal reply-send refusals after loss are restricted
to BadHandle, Closed and Revoked; no retry or queued payload follows loss.

These are bounded native TEST stages. They do not establish volume-side
binding teardown: neither stage creates a live operation-lane binding.
That assertion is **NOT RUN** until an R4-backed native stage seeds a real
binding and compares its state before and after the endpoint loss. A local
source mutation of the Closed probe and SEND-path mutations of Revoked and
Closed are recorded in the local receipt. No S09 criterion is accepted by
these stages alone.
