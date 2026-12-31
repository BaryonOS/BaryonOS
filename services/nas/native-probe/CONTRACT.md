# NAS-IPC-PROBE-1 — local native acceptance interface

This is a **separate P04 probe**, not the integrated release, an
interoperable NAS network protocol, authenticated device pairing or
E2EE client. The client sends recognizably synthetic opaque bytes,
no real documents or keys. P01–P04 remain open until their required
native evidence exists; an ELF build earns no point.

Source writer: NAS track, exclusively `services/nas/**`. Kernel manifest,
syscall selection, root build, QEMU runner and final evidence binding remain
with TL-REL. They are not set by this builder or these binaries.

## Artefacts and memory

Rust 1.90.0, `x86_64-unknown-none`, `no_std`, static ELF64, no allocator
or external package. The single `nas-probe.elf` contains three roles. The separate
process address spaces and their kernel grants determine authority, not the code
or a role field from a request. `nas-volume.elf` builds the **unmodified**
existing `sdk/examples/volume-docs/src/service.rs` with its own linker. Only
the two volume-fault stages build it with `--volume-fault` (cargo feature
`test-volume-fault`, declared only in this crate), which compiles in one
TEST-only fault path; every other stage, `volume-docs` and S09 build without
it, and `build-report.json` records each binary's feature set.

```sh
NOS_BUILD_DIR=build/nas-probe python3 -B services/nas/native-probe/build.py
```

Dedicated targets `target/nas-native/{nas-probe,nas-volume}`; inspected
ELFs and `build-report.json` under `build/nas-probe/users`. Binaries stay
out of Git. The builder uses the existing `inspect_user`, logging and
hash helpers; no second ELF loader or filesystem.

Both images keep startup data `0x40020000`, at most one RW/NX page.
The probe uses the same 64-KiB stack `0x7ffef000..0x7ffff000` and the existing
64-KiB private heap `0x60000000..0x60010000`. Only the NAS role places one
valid `Workspace` in the heap, without heap growth, allocator or second
user. The normal Rust constructor is used; no assumption that
all-zero bits form a valid Rust layout. Core/volume remain `unsafe`-free.
The native adapter has only the documented heap placement,
startup/intrinsics reuse and stack measurement as local unsafe.

The entry marks the pre-mapped stack before the first Rust frame.
On success startup word **448** yields the touched stack high-water mark.
For this only initialized, inactive stack memory below the
current RSP is read; no live Rust borrow, red zone or anyone else's memory.
This is **not** a formal upper bound for unused stack reservations or
error paths not yet executed. Native values remain open until QEMU execution.
The ELF footprint/hash and host measurements are in the accompanying evidence bundle.

## Processes, endpoints and rights

Proposed slots, still to be bound by the root integrator:

| Slot | Role / image | Only functional grants |
|---|---|---|
| 0 | NAS / `nas-probe.elf` | two RECV ingresses, two SEND replies, SEND/RECV to own volume domain, entropy source, `SESSION_OBSERVE` (P04 box 1) |
| 1 | administrator / `nas-probe.elf` | SEND to NAS admin ingress, RECV on own NAS reply, SEND/RECV to guest coordination |
| 2 | existing volume service / `nas-volume.elf` | scoped block READ/WRITE/FLUSH (cold READ-only), two own RECV ingresses and fixed SEND replies |
| 3 | guest / `nas-probe.elf` | SEND to NAS guest ingress, RECV on own NAS reply, SEND/RECV to admin coordination, SEND/RECV to volume domain 1 only (ADR-P02-GUEST-VOLUME-20261209), SEND to the queue-only Key Service's KEY1 `app` ingress, one shared RECV for the KEY1 reply and the blob (option b), SEND for the blob to the recovery principal |
| 4 | screen / `nas-probe.elf` (P04 box 2 stages only) | SEND only to the NAS overview ingress, RECV on own NAS reply; nothing else |
| 4 (5 in P04 box 2 stages) | queue-only Key Service / unmodified Key Service ELF | entropy source, RECV on the KEY1 `app` ingress (domain 0) and on a domain-1 ingress that no process can send to, SEND reply to the guest, RECV on the administrative ingress, SEND reply to the recovery principal |
| 5 (6 in P04 box 2 stages) | user-side recovery principal / `nas-probe.elf` | SEND to the Key Service's administrative ingress, RECV on its own reply, SEND/RECV blob pair with the guest; nothing else |

In the P04 box 2 stages the NAS (slot 0) also holds a third RECV ingress, the
overview ingress, and a SEND to the screen's reply endpoint.

Key custody (ADR-P02-GUEST-VOLUME-20261209 item 4): the queue-only Key
Service and the recovery principal follow the probe roles in every stage, so
the existing slots and PIDs keep their numbers; neither has a session and
neither exits, and the kernel reaps both after the stage like the volume
service. The guest is the Key Service's single manifest `app` PID and uses only
its domain-0 ingress for `SEAL_RECORD`/`UNSEAL_RECORD`. Only the recovery
principal holds the administrative KEY1 SEND (ADR-051 `EXPORT_PERSISTENT`/
`RESTORE_PERSISTENT`); give the NAS, administrator, volume service, guest and
screen no handle to that ingress. The recovery principal holds no NAS, volume,
network, launch, block or entropy handle. Its blob pair with the guest carries
only the wrapped 128-byte key-state blob. Before the session bootstrap the
kernel checks every process's complete handle set by its free-slot count and
both directions of this custody, and emits `NAS:KEY_CUSTODY:PASS`. In this
stage the recovery principal parks on the blob receive endpoint. A timer
expiry renews the wait. No custody operation is pending, so receiving a blob
closes any attached handles and fails the probe without logging its contents.
The wrapped relay, sealed round trip and persistent restore remain open.
The NAS may retry a busy entropy request only before a ticket is issued.
A hard failure, failed yield or exhausted retry budget refuses the operation.

Shared guest RECV (K/B option b, #592 addenda 2 and 4): the guest owns four
RECV endpoints, so the KEY1 reply and the blob arrive
on one guest RECV (word 528). Its only SEND holders are the Key Service (its
word 88) and the recovery principal (its word 72), two distinct processes; the
custody check counts them before the bootstrap. The guest learns both expected
PIDs only from the kernel-written words 536 and 560. Binding rules for the
step that first receives on it: demultiplex on the kernel-stamped sender PID
and the message shape only, never a payload field (B-P02-1); a message from
any other PID, or of the wrong shape for its sender, is dropped and counted,
never served; an entry is invalid once its process exits, and the guest then
fails closed until a fresh bootstrap record (B-P02-2); at most one blob per
custody operation, never echoed, logged or forwarded, and a second blob in
flight is dropped and counted (B-P02-3); the KEY1 reply is drained before a
blob, so a blob flood cannot starve it. Native negatives with that step: a
third-process spoof is dropped, a blob flood does not starve the KEY1 reply,
and the recovery principal exiting mid-operation fails closed with no partial
custody state (B-P02-4).

Only the trusted kernel manifest mints/delegates these existing
process-bound capabilities. No NAS/guest request can create capabilities.
Reply endpoints belong fixed to their actual receiver; there are no
reply capabilities or access rights in the wire. Every receive checks the
actual `Received.sender`, tag, length and absence of capability attachments.
A role field or PID in a payload grants no authority.

NAS owns volume domain 0, object 0. The second volume ingress remains
isolated; assign a different manifest PID and close unused delegated
SEND handles before start. Give the administrator no volume grant; give the
guest only the domain-1 volume pair; give neither a block, entropy, launch or
network grant. The Key Service alone holds an entropy source besides the NAS. Handles are slot/generation **within one process**; equal numbers
in different processes are no proof of identity or delegation.

For the guest, `LocalBinding` makes a public `BOSPROC1 + PID` principal
from the actually checked sender. Since P04 box 1 the administrator is the
A03 session principal `BOSUSER1 + user_id` instead (see below); a stored
`BOSPROC1` principal gives no administrator authority. This proves only local
process origin, **not** a cryptographic device identity or persistent
account identity. Manifest PIDs must stably denote the same
roles in the cold probe; product identity/restart delegation is not derived here.
Transport/TLS, peer pins and LAN/internet rights remain NET ownership.

Fixture limitation (ADR-P02-GUEST-VOLUME-20261209): volume domain 1 lives on
the same disposable disk as the NAS volume, because the probe runs on one
QEMU machine. It represents client-local storage. The NAS and the provider
never read it; the disk oracle checks that domain-0 objects 1..7 stay
untouched and that domain 1 is untouched (clock 0, no versions) until it can
validate the sealed record framing of the guest's checkpoint (K/B N3, #1025).

The volume service's domain-1 client identity (VOLUME word 168) is the guest
PID (K/B N3, #592 addendum 17). At boot the kernel requires that this PID
holds a SEND reaching the domain-1 ingress and differs from the domain-0
client (word 160), else `CLIENT_AUTHORITY` fails; the service still refuses
to start when both words are equal.

## Startup words

All offsets are bytes in the existing private startup page. Not listed:
zero. The existing volume service uses its **own unmodified** layout, except
that the kernel writes VOLUME word 112 in every stage (0, or the fault
stages' arm) and a `test-volume-fault` build alone reads it and writes word 200.

| Offset | Administrator (role 0) | NAS (role 1) | Guest (role 3) | Recovery principal (role 5) |
|---|---|---|---|---|
| 32 | 1 | 1 | 1 | 1 |
| 48 | 0 | entropy handle | 0 | 0 |
| 56 | NAS admin SEND | admin RECV | NAS guest SEND | KEY1 administrative SEND |
| 64 | own NAS reply RECV | guest RECV | own NAS reply RECV | own KEY1 reply RECV |
| 72 | guest coordination SEND | admin reply SEND | admin coordination SEND | blob SEND to the guest |
| 80 | guest coordination RECV | guest reply SEND | admin coordination RECV | blob RECV from the guest |
| 88 | 0 | volume SEND | domain-1 volume SEND | 0 |
| 96 | 0 | volume reply RECV | domain-1 volume reply RECV | 0 |
| 112 | normal 0, cold 1, interrupt 2, repair 3, offline 4, resume 5, revoke interrupt 6, revoke repair 7, purge fault 8, commit fault 9, admin unbound 10, admin locked 11, recover other user 12, overview 13, unbound overview 14, invite refusal 15 | same | same | same |
| 208 | 0 | repair: 1 after `finish_cleanup` | 0 | 0 |
| 248 | 0 | failed start (step 4, 11 or 12): position in the NAS core `Error`, counted from 1 | 0 | 0 |
| 120 | 0 | 1 | 3 | 5 |
| 160 | NAS PID | admin PID | NAS PID | Key Service PID |
| 168 | guest PID | guest PID | admin PID | guest PID |
| 176 | own PID | own PID | own PID | own PID |
| 184 | 0 | volume PID | volume PID | 0 |
| 200 | guest-exit observation | 0 | 0 | 0 |
| 216 | 0 | 0 | offline: NAS-exit observation | 0 |
| 480 | 0 | `SESSION_OBSERVE` handle | 0 | 0 |
| 488 | 0 | administrator `user_id` (fixture 1) | 0 | 0 |
| 520 | 0 | 0 | KEY1 `app` SEND (domain 0) | 0 |
| 528 | 0 | 0 | shared RECV: KEY1 reply and blob from the recovery principal (option b) | 0 |
| 536 | 0 | 0 | Key Service PID | 0 |
| 544 | 0 | 0 | blob SEND to the recovery principal | 0 |
| 552 | 0 | 0 | 0 (no separate blob RECV) | 0 |
| 560 | 0 | 0 | recovery principal PID | 0 |
| 576 | 0 | 0 | KEY1 replies accepted on the shared RECV (step 3b) | 0 |
| 584 | 0 | 0 | shared-RECV drops: unknown sender | 0 |
| 592 | 0 | 0 | shared-RECV drops: wrong shape (tag, length or caps) | 0 |
| 600 | 0 | 0 | shared-RECV drops: extra blob for one custody operation | 0 |
| 608 | 0 | 0 | shared-RECV drops: stale reply | 0 |
| 568 | 0 | 0 | revoke repair: 1 after the kernel reaped the recovery principal | 0 |
| 640 | 0 | 0 | revoke repair: 1 for pending STATUS, then 2 for stale refusal | 0 |
| 624 | spoof stage: SEND on the guest's shared RECV | 0 | 0 | 0 |
| 616 | 0 | 0 | normal: 1 after a domain-0 STAT on the domain-1 pair came back `Access` | 0 |
| 632 | 0 | 0 | normal: 1 after every domain-1 object and collection was served, empty | 0 |

The guest writes words 576–608. The kernel only reads them. In the main
flow the guest sends one KEY1 STATUS request. The shared RECV demultiplexer
checks the kernel-recorded sender PID and message shape. Before counting a
reply, the guest also requires the canonical STATUS for request 1, index 0,
with Ready state, no health failure, zero keys in both domains, 1,024 startup
entropy bytes and zero padding. An Ok reply alone does not establish readiness.

At guest exit the kernel normally requires words 576–608 to be
`[1, 0, 0, 0, 0]` for the main flow and all zero elsewhere (`KEY1_DEMUX`).
The flood, interrupted-receive and spoof cases have distinct expectations.
In the repair stage the recovery principal queues four blobs
outside any custody operation before the STATUS; the guest drops at least one
and still accepts the reply, so 576 is 1 and 600 is at least 1. Revoke repair
and fault-purge repair open a shared receive operation. The guest submits
KEY1 STATUS and publishes word 640 as 1 before consuming its reply. Once
the recovery principal is waiting and the operation is pending, the kernel
emits NAS:RECOVERY_PENDING:PASS, reaps that principal, sets guest word 568
and emits NAS:RECOVERY_OFFLINE:PASS. The guest invalidates the record before
receiving the reply. A stale refusal and failed attempt to reopen the record
advance word 640 to 2. At guest exit the kernel requires both that value and
the five counts [0, 0, 0, 0, 1]. This tests an interrupted receive operation.
No persistent key import or wrapped-blob recovery is exercised.

Spoof (`key1_spoof`, kernel feature `test-system-nas-key1-spoof`, step 3b (a2)
per K's choice on #592): the normal flow on a new disk, with word 112 still 0.
Before the shared RECV's root closes, the kernel delegates one extra SEND on it
to the administrator. It writes the handle to administrator word 624 and
only after validating the complete authority set emits
`NAS:INJECT:KEY1_SPOOF:PASS` before `NAS:KEY_CUSTODY:PASS`. Only this feature
admits that third SEND holder in the custody check; every other stage still
requires exactly two. Before its invitation the administrator sends one
message on it that copies the Key Service's STATUS reply byte for byte, so the
guest drops it as an unknown sender and accepts the real reply: `[1, 1, 0, 0,
0]`. At the administrator's exit the kernel closes that SEND (the slot is
counted in the administrator's free-slot equation until then) and emits
`NAS:INJECT:KEY1_SPOOF_REVOKED:PASS`. The guest's replay pair is not exported
in this stage.

B N3: in the normal stage the guest sends one STAT for domain-0 object 1
through its domain-1 pair. The volume service binds the domain to the ingress
and answers `Access` before any disk access; the guest then sets word 616 and
the kernel requires it (`DOMAIN0_REFUSAL`). On the same pair it then reads
every domain-1 object and collection (STAT and collection STAT only); each is
served and never used, the guest sets word 632 and the kernel requires it
(`DOMAIN1_SERVED`). Both words are 0 in every other stage. The disk oracle
still requires domain-0 objects 1..7 and all of domain 1 untouched.

The recovery principal sets word 40 to 5 once its four handles are checked,
then waits; it never exits. The queue-only Key Service uses its own unmodified
layout: 48 entropy, 56 domain-0 (`app`) ingress RECV, 80 domain-1 ingress RECV
(no sender), 88 reply SEND to the guest, 96 administrative ingress RECV, 104
administrative reply SEND, 160 guest PID, 168 recovery principal PID, 176 own
PID; words 112 and 120 stay 0 (no requester-crash case, no RANDOM ingress). At
the end of every stage the kernel requires its state word 192 to be 1 (Ready)
and its administrative counter word 384 to be 0 before it reaps both.

In the normal fixture, only kernel `observe_exit(GUEST)` sets admin word 200
from 0 to 1 and emits `NAS:GUEST_OFFLINE:PASS`. The administrator never writes
this word. A readiness message or a number of yields does not establish exit.

The syscall set must include existing IPC, entropy and monotonic clock.
No new syscall, general cap rights or trusted RTC claim.
The initially empty synthetic disk uses the existing
`tools/volume_disk.py::create_image` fixture: 2.048 sectors, of which only
the 580 sectors from sector 4 fall within the volume capability; canaries
outside it. Never use a host disk.
Cold reopening happens on the same hashed image with a READ-only block grant;
expect zero disk mutations. No automatic empty initialization or cleanup.

## Wire v1: NASP / 256 bytes

Tag `0x4e41535000000001`, exactly 256 bytes, little-endian. Coordination has
the separate tag `TAG+1` and a fixed peer check; this is not a tunnel for
NAS or volume authority.

| Bytes | Meaning |
|---|---|
| 0..4 | `NASP` |
| 4..6 | version 1 |
| 6..8 | opcode 1..15; only a reply sets bit `0x8000` |
| 8..16 | non-zero request correlation, not a capability |
| 16..20 | status: 0 or fixed negative error code; requests always 0 |
| 20..22 | payload length 0..104 |
| 22..24 | zero |
| 24..56 | namespace where the opcode requires it, otherwise zero |
| 56..96 | 40-byte session handle where required, otherwise zero |
| 96..136 | 40-byte upload handle where required, otherwise zero |
| 136..144 | expected/returned revision or epoch |
| 144..152 | quota, object index, expiry or enumeration index depending on opcode |
| 152..256 | payload; all bytes after the length zero |

Opcodes: 1 Invite, 2 Accept, 3 Open, 4 Stage, 5 Commit, 6 Read, 7 Usage,
8 SetQuota, 9 Revoke, 10 Evict, 11 Shutdown, 12 UsageAt, 13 Close, 14 Cancel,
15 Head.

Retention after withdrawal (#943). In native-core/src/lib.rs, Service::revoke
retains a Revoked record indefinitely, including across restart. The cleared
invitation cannot expire into a free slot. The record still occupies one of
the four namespace slots and retains its quota and stored objects. Only the
administrator can advance it through Service::evict, which removes the stored
objects and retains the Evicted record, then Service::purge, which frees the
slot. Neither time nor quota pressure triggers automatic removal.

Status meaning after a namespace purge (#943; native-core `purge`): a
`NotFound` reply for an id that was valid before means that the namespace was
withdrawn and purged. Withdrawing a namespace is `Evict` followed by `purge`;
`purge` is not a wire opcode and is accepted only for an `Evicted` row.
`Denied` means the caller has no authority for the request. `Conflict` means an
authorized caller hit a state precondition, such as `purge` on a row that is
not `Evicted`. A client shows a known share that answers `NotFound` as
withdrawn by the NAS administrator; none of these replies grants or restores a
right.

The parser also checks **unused fields per opcode**, token form,
reply form and empty error replies. Session decoding grants no rights:
the core re-checks caller, live handle, namespace and epoch.
Cancel requires only the live session and upload fields; its namespace, revision,
value and payload are zero. It delegates to the existing core cancellation with
the same authenticated caller and returns an empty success or canonical error.
Head requires only the live session field and an object index in the value
field; namespace, upload, revision and payload are zero. It delegates to the
existing read-only `Service::head` with the same authenticated caller and
returns the latest committed revision in the revision field, zero for an object
that was never published. Staged uploads stay invisible, a session used by
another caller is `Stale`, and an object index outside the namespace is
`Invalid`. Head writes nothing and grants no rights; reconciliation still
re-reads through the existing expected-revision checks.

`NaspRemote` runs the existing `native-client` queue over these frames through
its `Remote` trait. It sends no principal; the caller it holds only routes the
client's own tickets. Each exchange gets a fresh correlation, and a reply must
match the request's opcode and correlation. A request that was not delivered
keeps its error; one that was delivered without a matching valid reply is
`Unknown`, so a lost Commit reply leaves the edit `NeedsReconcile` and is never
replayed. The guest's receive gives up after a bounded number of yields; that
reply timeout is `Sent` (`Unknown`). Its reply may still arrive later. The next
exchange then drops a reply with an older correlation and receives again
without resending, at most once per earlier `Unknown` of that remote; a newer
correlation, the same correlation with another opcode, or an undecodable frame
stays `Unknown`. `NaspRemote` owns the endpoint's correlation sequence: the
probe's other RPC helper completes or fails the boot before it starts.
Ciphertext above the 104-byte probe payload fails `Invalid` before anything is
sent.
No principal, key, mutable client buffer or capability in the wire.

The 104-byte payload and one selected guest are visible probe limits,
not production capacity. The core has other explicit probe caps.
Staging reserves quota and does not confirm durable publication; COMMIT
confirms only after snapshot and history purge. Every storage replacement error
becomes `Unknown`, also on initialization; the original cause remains local
diagnostics. The instance blocks further use. No silent
re-execution, success fallback, old snapshot or ACK before durability.

The volume transport preserves the delivery phase. A failed send that queued
nothing keeps its pre-delivery status, including `Timeout`. Once send succeeds,
any missing reply or invalid reply envelope returns volume `Status::Unknown`:
the service may already have committed. A matching response, including an
encoded service refusal, is returned unchanged. The adapter never replays an
uncertain request.

The monotonic clock is only for offers within the same boot.
The cold probe accepts no old offer on reset PIT ticks.
This is a fail-closed probe limitation, not a finished persistent-pairing UX
or trusted time provider; RTC must not silently replace this.

## Normal and cold assertions

Normal: admin offers 128 bytes; guest accepts and opens, stages/commits/reads
96 synthetic bytes and reserves 32 replacement bytes. An extra byte is refused
with `Quota`. After the administrator observes used 96/reserved 32, the guest
cancels; the administrator observes reserved 0 before allowing a 32-byte retry.
At full quota again, reducing quota to 127 fails and increasing it to 256 succeeds.
Usage must show quota 256 with the same used 96/reserved 32. Revocation then
invalidates the live retry upload/session: old COMMIT/READ return `Stale` and
reopening returns `Denied`. The original guest administration and SEND-only
receive denials remain. The administrator evicts the first namespace.

A second invitation creates a distinct namespace. The guest accepts, opens,
stages 32 bytes and exits. After actual kernel exit observation, the administrator
must still see Active/used 0/reserved 32, revoke to Revoked/reserved 0, and evict
to Evicted/used 0/reserved 0. This models an offline local guest, not a remote
account. Both tombstones persist with epoch 2 and quotas 256/128. Expected
normal RPC successes/errors are admin 16/1, NAS 27/7 and guest 11/6.
Eleven core publications produce volume generation 21 (one publication followed
by ten replacement/history-purge pairs). Shutdown remains administrator-only.

Cold: the service restores exclusively the existing canonical snapshot with fresh
real entropy; admin enumerates `Evicted`, epoch 2, used/reserved 0; guest
cannot open, perform no administration or use an old/synthetic
session/upload handle. For this the cold guest probe reads only the
two bounded test inputs below; they are not included in the NAS wire,
snapshot, ordinary logs or reports. Idempotent eviction/shutdown
write nothing.
No content key is delivered to the NAS or administrator.

## Interrupted purge and repair (P04-T1, LP-25)

Interrupt (stage 2, writable fresh image, no replay attachment): the
administrator offers 128 bytes; the guest accepts, opens, commits 96 synthetic
bytes and exits. With usage Active 96/0 observed, the administrator sends
Evict. The NAS service performs revoke (WRITE+PURGE) and evict's WRITE, then
exits with code 3 and word 40 = 2 before evict's history PURGE reaches the
volume service. The kernel requires that exit, emits
`NAS:PURGE_INTERRUPTED:PASS`, and reaps the still-waiting administrator
(word 40 = 2). Core generation 6; volume generation 10; the authority object
keeps exactly one history version: the Revoked snapshot holding the 96-byte
ciphertext copy. Expected successes/errors: admin 2/0, NAS 6/2, guest 4/2.

Repair (stage 3, the exact passing interrupt image, writable): the first
`Service::recover` must return `ReopenRequired` without writing. The NAS then
calls `VolumeStorage::finish_cleanup` (validates the current snapshot, then
purges history), sets word 208 = 1 and recovers. Admin and guest observe the
same Evicted/denied state as cold; the guest replays no tokens. Volume
generation 11 with no history. Expected successes/errors: admin 4/0, NAS 4/3,
guest 0/3. Both disk states are checked by `disk_oracle.py --stage`.

Evidence limit: a controlled NAS process exit between two volume RPCs while
the volume service stays alive. Not covered: power loss, torn or reordered
writes, device-level disk errors, remote sessions, or physical erasure of freed sectors (the oracle checks logical volume state only). A volume-service `Io` reply during revoke is covered separately below.

## Interrupted revoke purge and repair (P04, LP-25 revoke window)

The P04-T1 stages cut the NAS between evict's WRITE and evict's history PURGE.
These two stages cut the earlier window, between revoke's WRITE and revoke's
history PURGE. Kernel features `test-system-nas-revoke-interrupt` and
`test-system-nas-revoke-repair` are TEST-only and exclude every other NAS
stage feature at compile time.

Revoke interrupt (stage 6, writable fresh image, no replay attachment): the
administrator offers 128 bytes; the guest accepts, opens, commits 96 synthetic
bytes and exits. With usage Active 96/0 observed, the administrator sends
Revoke. The NAS publishes the Revoked snapshot (WRITE) and exits with code 3
and word 40 = 2 before revoke's history PURGE reaches the volume service. The
kernel requires that exit, emits `NAS:REVOKE_INTERRUPTED:PASS` and reaps the
still-waiting administrator. Core generation 5; volume generation 8; current
is the Revoked snapshot (epoch 2) that still holds the 96-byte ciphertext copy,
and history keeps exactly the Active commit snapshot. Expected
successes/errors: admin 2/0, NAS 6/2, guest 4/2.

Revoke repair (stage 7, the exact passing revoke-interrupt image, writable):
the first `Service::recover` must return `ReopenRequired` without writing. The
NAS calls `VolumeStorage::finish_cleanup`, sets word 208 = 1 and recovers. The
administrator finds the namespace Revoked (epoch 2, used 96, reserved 0), then
evicts it; the guest gets `Denied` for administration and Open and replays no
tokens. The final disk equals the P04-T1 repair outcome: one Evicted tombstone,
core generation 6, volume generation 11, no history. Expected
successes/errors: admin 4/0, NAS 4/3, guest 0/3. Both disk states are checked
by `disk_oracle.check_revoke_window_image`.

Evidence limit: the same as P04-T1 (a controlled NAS process exit between two
volume RPCs; no power loss, torn writes, device-level disk errors, remote
sessions or physical erasure). See the next section for a volume-service
`Io` reply at revoke's PURGE or COMMIT.

## Volume-service Io during revoke (P04 box 5)

Two TEST-only kernel features, `test-system-nas-fault-purge` (stage 8) and
`test-system-nas-fault-commit` (stage 9), exclude every other NAS stage
feature at compile time. Both boot writable on the exact passing `offline`
image (Active, 96 synthetic bytes, core generation 4, volume generation 7),
so revoke's snapshot COMMIT and history PURGE are the first COMMIT and PURGE
the volume service sees in that boot.

Volume side: the kernel writes VOLUME word 112 = 1 (PURGE) or 2 (COMMIT); every
other stage writes 0. A `test-volume-fault` `nas-volume` reads it at startup;
any other value refuses startup with `Invalid`. It counts each request of the
armed operation on the NAS ingress in word 200 and answers only the first with
the canonical `Io` error reply, before any device or store access and without
counting it as `rejected`. No other reply, capability or counter changes.

NAS side: native-core is unchanged. The volume client maps the write's `Io`
to `Unknown`; `persist` poisons the core. The administrator gets `Unknown`
for Revoke, then `ReopenRequired` for Usage and for Shutdown. A poisoned core
can never shut down, so the probe fixture exits with code 4 and word 40 = 3
only after it saw the `Io` on the armed operation and answered the
administrator's Shutdown with `ReopenRequired`. The kernel accepts that exit
only in these stages, only for the NAS slot, only with word 40 = 3 and only
if VOLUME word 200 is exactly 1 (never fired, a retry or NAS success fail as
`VOLUME_FAULT_RESULT`); it then emits `NAS:VOLUME_FAULT:PASS`. In every other
stage exit 4 fails (as `INTERRUPT_RESULT` in the interrupt stages, otherwise
as `ROLE_RESULT`), and VOLUME word 200 must stay 0.
Expected successes/errors: admin 1/3, NAS 1/5, guest 0/2 (its Denied rights
probes run before the fault).

Disk oracle (`check_volume_fault_image`, logical volume state only): after
the PURGE fault the image is exactly the revoke-window image (Revoked current
at core 5 holding the 96 bytes, the Active commit retained, volume generation
8); after the COMMIT fault it is exactly the offline image (streamed but
uncommitted data sectors are not authority state). A cold boot follows each:

- PURGE fault, case `fault_purge_repair` (the revoke-repair kernel stage on
  that image): plain recovery returns `ReopenRequired`, the explicit repair
  purges the history, the namespace is Revoked, the guest gets `Denied` for
  administration and Open, and the administrator's Evict ends in the exact
  repaired tombstone. No authority revival and no deletion before the evict.
- COMMIT fault, case `fault_commit_resume` (the offline-resume kernel stage on
  that image): the namespace is still Active at revision 1; the guest is
  **not** denied, because no revoke became durable, and the administrator was
  never told it had. Its reconciled commit lands as revision 2. Nothing was
  deleted or claimed deleted; the administrator has to revoke again.

Evidence limit: an `Io` status returned by the volume service on the real IPC
reply path, chosen by a TEST-only compile-time feature. Not covered: a
block-device or controller error, power loss, torn writes, evict-window
faults, remote sessions or physical erasure. No claim is made about cleaning
up the upload session left open after the COMMIT `Io` (it stays open until
the boot ends) or about reusing its streamed sectors.

## Offline edit across a NAS cold restart (P02-T3)

The guest runs `native-client` through `NaspRemote` in both stages. A send
that queues nothing is `NotSent(Io)`; once a request is queued, a failed or
mismatched reply is `Sent` (`Unknown`).

Offline (stage 4, writable fresh image, no replay attachment): the
administrator offers 128 bytes; the guest accepts, then `prepare_via` and
`commit_via` publish revision 1 (96 synthetic bytes). After usage Active 96
the administrator sends Shutdown and the NAS exits normally. Only kernel
`observe_exit(NAS)`, after `process_died` revoked the NAS endpoints, sets guest
word 216 to 1 and emits `NAS:NAS_OFFLINE:PASS`. The guest then queues a 32-byte
edit on base 1; `prepare_via` cannot deliver Open, returns `Io` and the edit
stays `NeedsReconcile`. Core generation 4; volume generation 7. Expected
successes/errors: admin 3/0, NAS 8/2, guest 5/2.

Resume (stage 5, the exact passing offline image, writable): the NAS runs
plain `Service::recover`. The administrator finds the namespace through
`UsageAt(0)` (Active, 96 bytes, epoch 1) and hands it to the guest. A 40-byte
edit on base 0 reconciles through Head to `Conflict` and writes nothing. The
offline edit is then re-created from fixed probe constants (this probe has no
client persistence; that is a separate OWNER question), reconciles through
Head to `Ready`, and commits revision 2. Usage ends Active at 32 bytes: the
copy-on-write reservation counts the old 96 bytes, so 96 + 32 fills the
128-byte quota exactly. Core generation 5; volume generation 9; no history.
Expected successes/errors: admin 3/0, NAS 15/2, guest 12/2. Both disk states
are checked by `disk_oracle.check_resume_image`.

Evidence limit: local QEMU IPC and a controlled NAS exit followed by a second
boot on the same disk. Not covered: real transport, remote identity, power
loss, a NAS restart while the client device keeps running, or persistence of
the client's queue across the guest's own restart.

## Session-bound administrator (P04 box 1)

The NAS no longer trusts the administrator's PID. On every administrator
ingress it calls `session_of` (0xD0) with its `SESSION_OBSERVE` handle (word
480) on the kernel-supplied `Received.sender`, never on a payload field. Only
an `Active` bound session yields a principal `BOSUSER1 + user_id` (8 bytes,
little-endian; user 0 never); `Locked`, `Revoked`, `Closed` and no session
(`Type`) are `Denied` and the request gets no reply. The principal acts as
administrator only if it equals the stored administrator (fixture user 1,
word 488 at initialization); another user gets a canonical `Denied` reply. Immediately before `SetQuota`, `Revoke` and `Evict`
commit, the NAS repeats `session_of` and requires the same session key and
user; a mismatch becomes a canonical `Denied` reply with no storage write.
`Evict` is two core transactions (the revoke persist, then the eviction
persist) with one volume IPC between the re-check and its final persist; the
request linearises at the re-check (B n1 on #815).
A guest request from a caller that is the stored administrator is `Denied`.

Boot order (K2 option a): the NAS moves to slot 0 and the administrator to
slot 1, because `register_in_session` registers after its issuer and PIDs
must rise. The kernel manifest registers the NAS, gives it the bootstrap
`SESSION_ISSUE` handle, opens a fixture session for user 1, registers the
administrator in that session, then closes the issue handle before any
ring-3 instruction (`BadHandle` pin) and grants `SESSION_OBSERVE`. The NAS
holds no issue right at run time. `NAS:SESSION_BOOTSTRAP:PASS` pins that
order; `NAS:SESSION_TARGET:PASS` requires at least one `session_of` on the
administrator and zero NAS session calls on any other target. The whole
`native-system-nas-probe` profile refuses to build with the legacy kernel.

Refusal stages, each a read-only cold boot of the passing normal image:
stage 10 registers the administrator without a session (`Type`), stage 11
locks its session, stage 12 opens the session for user 2. The administrator
sends one `UsageAt`; the kernel then reaps NAS and administrator and requires
exactly one NAS session call, `session_of(observe, admin)` with the expected
result, before `NAS:ADMIN_REFUSED:PASS`. No disk byte changes.

Evidence limit: `user_id` 1 and 2 are FIXTURE values from the kernel
manifest; this stage proves the binding, not who the user is (no
authentication claim). Not covered: a native retire stage and a session
state change during a run (deferred with S2 integration, K4), remote
guests, and the open B6 item. User 0 is never an administrator.

## Read-only overview screen (P04 box 2)

LP-21: the administration screen shows only quota, usage, identity and
status. Box 2 adds its read-only half as a fixture process: the screen role
(startup word 120 = 4) in manifest slot 4, built only under the stage
features `test-system-nas-overview` (stage 13) and
`test-system-nas-overview-unbound` (stage 14). Every four-slot stage and its
evidence is unchanged.

- RB1: the NAS selects the operation set by the endpoint a request arrived
  on, its own overview RECV (word 496), never by a request field. There only
  `Usage` (7) and `UsageAt` (12) run; every other operation is a canonical
  `Denied` reply before the core sees it, with no state change.
- RB2: the overview ingress is session-bound like the administrator ingress
  (`session_of` on the kernel-supplied sender; the bound viewer PID, word
  512, is pinned first). A screen outside the session gets no reply.
- RB3: the kernel manifest creates the overview channel with the existing
  `channel()` helper, so the screen's handle carries `SEND` only. The
  manifest asserts that `derive` and `bootstrap_delegate` on it are refused,
  that no screen handle names the administrator ingress endpoint, and that
  the screen's free handle slots fall by exactly its two handles
  (`NAS:OVERVIEW_GRANT:PASS`). The screen holds no administrator SEND,
  entropy, block, launch, network or session right.
- Binding: `register_child(screen, admin)` puts the screen in the
  administrator's session (no second session, no `SESSION_ISSUE`). PIDs
  must rise, so the screen registers last, after the issue closure. Stage 14
  registers it with no session.
- Ordering, fixture-only: the kernel sets screen word 200 after it observed
  the guest exit, so the guest's commit is in the rows. It sets the
  administrator's word 200 only after the screen exited (stage 13) or was
  reaped after its refusal (stage 14), so no administrator action runs while
  the screen reads (`NAS:SCREEN_DONE:PASS`).

Stage 13: the screen enumerates `UsageAt` 0..4 (two 16-byte rows, then
`NotFound` twice), sends each of the 13 other operations well formed and
gets `Denied` for each, then reads `UsageAt` 0 and 1 and `Usage` again and
requires the same rows. Stage 14: one `UsageAt`, no reply, and the kernel
reaps the screen (`NAS:SCREEN_REFUSED:PASS`). In both, the kernel's own
session-call record decides (`NAS:SCREEN_SESSION:PASS`): exactly 20
`session_of` calls on the screen with the administrator's key and user
(stage 13) or exactly one answered `Type` (stage 14), and no NAS session
call on any target outside {administrator, screen}. Both stages write the
same final disk as the normal stage, which the disk oracle checks.

Evidence limit: a fixture screen role in the probe ELF, not U's native
screen process; FIXTURE `user_id`; no human or hardware evidence. Actions
(`SetQuota`, `Revoke`, `Evict`) stay with slot 1 until the trusted dialog of
box 6 (RB4).

## Native invitation refusals (R41/FR-P01-S1)

FR-P01 requires an old, reused or expired invitation to be refused. The
host suite (`native-core/tests/authority.rs`) covers each refusal; stage 15
(`test-system-nas-invite-refusal`, a writable new disk, four slots, no
token channel) repeats them natively. The administrator invites the guest
three times: A, B and, for R41/FR-P01-S5, C. Each invitation keeps the
product lifetime of 6000 monotonic ticks. The administrator snapshots both rows with `UsageAt` and
compares them after every refusal: the status, epoch, quota and usage must
not move.

1. Wrong ingress: the administrator sends the guest's exact Accept for A on
   the administrator ingress. Sender and session checks pass; the core
   refuses a caller that is not the owner, so the result is a canonical
   `Denied` reply and A stays `Offered`.
2. Forged nonce: the guest's Accept for A with one nonce byte flipped and
   the expiry intact gives `Denied`; A stays `Offered`.
3. Replay: the guest accepts A once, then replays the identical Accept and
   gets `Denied`. A is `Active` with nothing staged; `Accept` opens no
   session.
4. Expiry (B c7545472773, option b): the guest sleeps on the kernel
   monotonic clock (`ipc_wait` chunks through `clock::sleep_until`) until
   B's expiry tick. It re-reads the clock, requires it to be at or after
   the expiry, and presents B intact; the result is `Expired`. The
   administrator waits for that with `ipc_wait` on its coordination RECV,
   never by yield count, then requires B's row to be unchanged.
5. Withdrawn offer (S5; host twin in #899): the administrator revokes C
   while it is still `Offered`, before the guest acts. Its row must then be
   exactly the offered row with the epoch one higher and `Revoked`. The
   guest presents C exactly as delivered: `Accept` gives `Denied` and
   `Open` gives `Denied`. The administrator re-reads C after the guest's
   refusals and at the end; the row does not move.
6. Cross-offer invitation (S4; host twin in #914): right after step 2 the
   guest presents A's exact nonce and expiry with B's namespace and gets
   `Denied`, then with an unknown namespace and gets `NotFound`. B's row
   is re-read at the end and A's after step 2: nothing moved, and the
   disk oracle's generation and revision count no extra write.

Counts (administrator, NAS, guest): (16, 1), (17, 10), (1, 9). The guest's
one `RIGHTS_DENIED` is its refused RECV on the administrator ingress; the
wrong-ingress Accept is a reply, not a NAS rights refusal. The kernel
prints `NAS:STAGE_TICKS` before the case marker, and the runner requires
6000 <= ticks < 20000 (the stage limit) and gives the stage a 360 s QEMU
bound instead of 240 s. The disk oracle requires core generation 6 and
volume revision 11: the three invitations, C's withdrawal and A's accept
publish; refusals publish nothing. A is `Active`, B is `Offered`, C is
`Revoked` with epoch 2 and its invitation and expiry cleared, and every
byte is exact except B's random nonce and expiry tick, which are checked by
structure.

Mutation control: weakening a check in `accept` (owner, nonce, status or
the expiry comparison) turns the stage red, because the reply status
differs from the expected one. The exact `now >= expires` boundary stays a
host test; native QEMU cannot hit a single tick reliably. For C, a
withdrawal that skips `Offered` rows fails the administrator's row check
(step 172), and an `open` that admits `Revoked` fails the guest (step 96).
The refusal of C's `Accept` is overdetermined: the withdrawal clears the
nonce and expiry, and `VolumeStorage::replace` validates every snapshot
before it writes, so a `Revoked` row that keeps them is never published
(such a mutant failed the administrator's `Revoke`, step 96, with core
generation 4). No single-condition mutant of `accept` turns that call green.
For S4, an `accept` that looks the offer up by nonce before namespace
accepts A through B's namespace and fails the guest (step 96); on the base
without the S4 calls that mutant stays green.

Evidence limit: local QEMU IPC with PID-based TEST identities. The
"incorrect peer" over the network, separate LAN/internet permission and
FR-P01 acceptance stay open (N03, #879).

## Exact boot-1 token replay — leaf requirement, root binding still open

The cold probe accepts no filled-in product credential or home-made
token. Only a private test handoff with the **exact** 40-byte
`Session::to_bytes()` and 40-byte `Upload::to_bytes()` from a completed
normal native guest run is used. The source must be the real `Stage` reply
from that boot. A synthetic marker, arbitrary valid token form,
different PID, `Invitation`, request ID, hash alone or `PIT` reset does not replace this
evidence.

Cold guest startup uses the existing private 1.024-byte startup page;
this introduces no syscall, endpoint, wire version, capability or general
bootstrap ABI:

| Guest startup bytes | Cold input |
|---|---|
| 256..296 | Exact 40-byte normal-run session handle |
| 296..336 | Exact 40-byte normal-run upload handle |

The leaf reads exclusively ten existing aligned 64-bit startup words and
reconstructs their canonical little-endian bytes. `Session::from_bytes` and
`Upload::from_bytes` check only canonical form, not identity or
authority. On a normal run both cold input ranges must be zero; on
cold, missing/zero/invalid input fails before replay as error step 47/48.
Cold gives the original session to `READ` (expects `Stale`) and exactly
`(oude sessie, oude upload)` (old session, old upload) to `COMMIT` (expects `Stale`). The second
native reply proves that the combination yields no commit after recovery; due to
the existing core call order the old upload token is not authorized there separately from
the expired session. An isolated host core probe separately uses
a fresh active session to also reject the old upload token on its own.
Those two outcomes remain labelled as different evidence.

The cold runner must fill the startup attachment exclusively from the private artifact
of the successful normal guest run and must not execute the cold image
without the complete provenance binding. Required manifest: schema 1,
verified source commit, normal origin run ID, role `guest`, origin stage
`normal`, capture stage `normal-after-stage`, `completed=true`,
payload length 80 and SHA-256 of the exact raw payload. The manifest contains no
token bytes. Run directory and artifact are outside the Git checkout, mode 0700/0600,
no symlinks or extra hard links; the artifact is not copied to serial, ordinary
logs, CI artifacts or Git. For the cold boot the runner makes a
separate read-only 0400 input copy, compares SHA-256 before injection and
after the run and rejects any deviation. Here the hash is a provenance/integrity binding,
not a cryptographic identity or product credential.

**Root integration (#110), active since 30 October 2026.** The normal guest
writes the exact pair from its real `Stage` reply (session and the never
committed pending upload) after issuance into startup bytes 256..336. When
the guest exits, only the kernel acceptance harness
(`kernel/src/m2/m3/nas.rs`) reads those ten words, rejects a zero session or
zero upload (`REPLAY_EXPORT`) and writes `BOSRPL01` followed by the 80 bytes
to a dedicated `isa-debugcon` port `0x4f8`. The runner (`tools/test_nas.py`)
connects that port to a pre-created 0600 file in a private
0700 directory outside the checkout, requires exactly one frame of 88 bytes and writes
payload and manifest via `tests/replay_handoff.py` with full source/run/role/stage
binding. Leak check (#119, normal and cold run): before anything from the
QEMU output enters the run directory, the runner searches the exact raw stdout
(COM1 serial) and stderr for every contiguous 16-byte window of each of
the two 40-byte tokens, raw and as hex regardless of case. The reference is,
in the normal run, the debugcon capture, in the cold run the pair bound before
start. On a hit or an unreadable capture the run fails and
`serial.txt` and `stderr.txt` get only a placeholder with the
findings (labels, no bytes), length and SHA-256 of the original bytes.
A capture that is not exactly one frame of 88 bytes is searched in its
entirety; an empty capture exported nothing and remains readable. On a
passed leak check `serial.txt` contains exclusively allowlist markers,
fixed error labels and exactly 20-digit diagnostics. Evaluation uses the
original output; filtering does not make errors invisible to the gate. Fragments
shorter than 16 bytes and other encodings (base64, decimal, hex with
separators, UTF-16) are not detected. For the cold run the
runner validates again, makes a read-only
0400 copy and passes it as `-fw_cfg name=opt/baryon-os/nas-replay`. The
kernel reads the `fw_cfg` file (signature `QEMU`, unique name, exactly 80
bytes). In the cold run it rejects missing or wrongly framed input
(`REPLAY_INPUT`) and an all-zero pair (`REPLAY_INPUT_ZERO`); it does not compare
the tokens itself with the normal run. In the normal run it rejects any
present or unreadable replay input (`REPLAY_INPUT_IN_NORMAL`). The runner
checks that the payload matches the SHA-256 in the bound manifest,
makes a read-only input copy and compares that hash again after the run. Then
it removes the private directory. Reports, serial and CI artifacts contain only
the SHA-256 of the pair.
Firmware has no device or driver on port 0x4f8 and reads no
`opt/baryon-os/*` files; no process gets port I/O or a new
capability. Recovery counters are now `[(4,0),(4,5),(0,5)]` for
administrator/NAS/guest: the extra error reply is the `COMMIT` replay.

The host test creates handles exclusively by calling the existing real NAS core API:
a session and upload from a host normal model are kept
in RAM, then core recovery performs a new boot. Read of the old session
fails `Stale`; to test the upload separately a new, active
session is opened and the old upload committed with it. That call too fails
`Stale`, without storage write/ACK. This is a host test; it fills no native
handoff artifact and yields no QEMU result.

Diagnostics: startup word 40 = 1 only after complete role assertions; 240 =
error step; 400 = successful RPCs, 408 = error replies, 416 = wrong caller
(NAS) or SEND-as-RECV rejection (guest), 424 = invalid envelopes, 448 =
touched stack high-water mark. 192 = 1 after successful NAS recovery/initialization.
Every error stops the relevant probe role with exit 1; no green from a
timeout alone. The kernel/root runner must independently validate exit 0 of administrator/NAS/guest, the still
running existing volume service, all counters, disk bytes and the cold
recovery run. The volume service has no new
shutdown opcode and need not exit successfully as a fourth process.

**Open native gates:** the cold run without or with deviating input is
covered only by code and runner host tests, not as a separate native VM run; no claim of
power loss, physical secure erase, anti-rollback, network/TLS, E2EE,
background sync, device rotation/recovery, UI or full P04 acceptance.
