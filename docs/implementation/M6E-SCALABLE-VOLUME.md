# M6e — scalable document storage with space reuse (S04/S05)

Date: 28 October 2026. Baseline: `main` `6e12dcb` (20/100). Working branch
`ccr-d3fe1610-gl4r8s`. Evidence status: [M6E-ACCEPTANCE](../verification/M6E-ACCEPTANCE.md).

> **Superseded by volume v2 (S06, ADR-041).** Format `NOSVOL01` and IPC v5
> below describe the source on which S04/S05 were accepted. Profile
> `native-volume` now uses `NOSVOL02`/IPC v6 with collections, metadata,
> history and transactions: [S06-COLLECTIONS-HISTORY](S06-COLLECTIONS-HISTORY.md).
> Commit order, invariants 1–7 and crash/recovery rules apply unchanged;
> the S06 gate repeats the S04/S05 scenarios on v2.

## Objective and boundaries

M6c stored four objects of at most 128 bytes in an append-only journal of
32 records; the volume then remained permanently full. M6e replaces that
trial limit with a **copy-on-write volume** supporting large documents, space
reuse without a record limit, per-domain quotas and crash-consistent release.
M6c/M6d remain unchanged and separately buildable; no automatic migration.

Trial budget (project choice, not a product limit): 16 objects (8 per domain),
documents up to 64 KiB, 64 chunks of 4 KiB (256 KiB content), quota of 40
chunks per domain. Quotas deliberately overcommit the volume (2 × 40 > 64),
so both `Quota` (own domain) and `Full` (shared volume) are actually reachable.

Outside this step: encryption/authentication (B02), backup/export (S09),
collections/metadata/revision history (S06), physical disks, larger memory
or multiple volumes, and automatic migration of M6c volumes.

## Architecture

| Layer | Component | Authority |
|---|---|---|
| Ring 3 | `services/volume` (`volume-core`, `no_std`, `forbid(unsafe_code)`) | All format, domain, quota and revision policy |
| Ring 3 | `sdk/examples/volume-docs` `volume-service` | One scoped block capability + two kernel-bound ingress endpoints |
| Ring 3 | `volume-app` (two instances) | Only a send/reply endpoint pair; no block right |
| Kernel | `kernel/src/m2/m3/volume.rs` (`native-volume`) | Generic block broker: scope, rights, tickets, bounded copies |
| Host | `tools/volume_disk.py` | Independent Python disk oracle (separate implementation) |

The kernel knows no objects, names, revisions, domains or volume format.
It counts only sectors/publications and sets test barriers (without authority).
The SDK runtime gained a small block API (`block_read/write/flush/wait`) plus
pure, host-tested completion-envelope validation.

### Lengths of a block request

The broker of `native-volume` takes these lengths; the brokers of M5 and M6a keep theirs.

| Call | Length | Answer |
|---|---|---|
| `0x40` READ | 1 to 128 bytes within one sector, or 1 to 8 whole sectors (512 to 4,096 bytes) from offset 0 | Ticket |
| `0x42` WRITE | 1 to 8 whole sectors; the kernel copies all bytes before it publishes the request | Ticket |
| `0x41` poll of a READ of whole sectors | exactly the length of that request | The bytes themselves, without an envelope; the lower half of `RDX` is their number |
| `0x41` poll of any other request | 320 | `Message320` with the ticket as its tag |

A length outside this table gives -11, a READ of whole sectors with another offset -1. A run
that does not lie completely within the scope of the capability is refused before the device sees
it. A poll with a wrong length or pointer changes nothing: the right poll still gets the answer.

A failed request resets the disk. Until that ends, at most 10 ticks later, a new submission gets
-8 and was not admitted. A client that goes on after a failed read submits again.

### Writes that a reset may have lost

A drive may drop what it accepted before, when a flush fails or when it is reset, and a later flush
succeeds all the same. The kernel tells only the program whose request failed. So every successful
`0x41` poll of the brokers of `native-volume` and `native-update` returns in the upper 32 bits of
`RDX` how often the disk was reset after its first start and before that request. The lower 32 bits
are the length. It is the `epoch` of the disk's one `Policy` minus one, so without a fault `RDX` is
only the length, as before. A number that no longer fits gives -14.

A program keeps the number of its oldest read or write since its last confirmed flush
(`block::Unflushed` in the SDK runtime). A flush that returns another number is an error (`block::RESET`, -10,
which the program that saves gets as an I/O error), and
the service then ends all uploads that were running. Reads count, because a mount relies on what it
read before its first flush. A failed read of one program also resets the disk, so it ends the
running uploads of the others. That is the safe side.

After a table write a failed flush has an unknown outcome and closes the instance. So a commit
without content of its own, such as a new name, first confirms what is still open (`Disk::settle`).
A reset from before that commit then only refuses it, and the next attempt succeeds.

A mount reads both table copies before its flush. Reading ahead in a torn copy can reach a sector
that cannot be read and that the scan does not need, which resets the disk each time. The mount then reads the chosen copy again and flushes once more.
It goes on only when that copy still has the generation that the scan found, because a reset can
bring back an older one. An empty volume has no copy to read again, so a reset during that mount
closes it until the next start. A flush that itself fails also closes it, because a drive may still
show what it lost. A sector that the scan does need keeps the volume closed, also in the other copy:
that copy could be the newer one.

`reset-data` in `tools/test_volume.py` resets the disk between a write and its flush without a word
to the service. That upload has to end with an error, and a second one is saved.

## Disk format v1

Scoped sectors `[4, 534)` of a 1 MiB image. Sectors outside that range contain
canaries; the oracle rejects any change to them.

- Table copy A: sectors 0–8; copy B: 9–17. Generation `g` always resides in
  copy `g % 2`. Sector 0 = header (magic `NOSVOL01`, version, geometry,
  generation, commit request ID, quota); sectors 1–8 = two entries of 240 bytes.
- Each table sector ends with `u64 generatie`, `u64 pogingdigest` (generation
  and attempt digest; FNV-64 over payload bytes 0–487 of all nine sectors of
  that copy), and an FNV-64 over slot, index and the first 504 bytes. A torn
  or displaced sector is thus detectable per sector, and sectors from two
  different write attempts for the same generation can never combine into
  a valid copy (finding from CodeRabbit review of PR #47).
- Entry: revision, request ID of last mutation, length, presence, name (at
  most 32 UTF-8 bytes, M6c name rules), chunk list (≤ 16) with per-chunk FNV
  and a content checksum. Tombstones retain revision + request ID. All unused
  fields are canonically zero / `0xFFFF`.
- Content: chunk `c` = sectors `18 + 8c … 18 + 8c + 7`. The final sector is
  zero-padded; oracle and service check that padding.

An entirely zero volume is empty generation 0; nothing is formatted.

## Durability order and invariants

1. New content goes **only** to chunks not referenced by the durable table
   and not reserved by another session.
2. Commit: final content sector → FLUSH → next table copy in the **older**
   slot → FLUSH → live state → ACK. The slot containing the current generation
   is never overwritten.
3. An error before the table write is a **definite** abort (`Io`): durable
   state is unchanged and the service remains usable. An error during or
   after the table write is `Unknown`: the instance then rejects every valid
   request (validation first, then `Unknown`) and never repeats the write.
   A FLUSH that fails before the table write also ends the uploads of the other
   domains, because the drive may have dropped their content: their next APPEND
   or COMMIT answers `Io`, and no later FLUSH makes them count as saved.
4. Recovery selects the newest completely valid copy, but only if the other
   copy is the preceding generation or an interrupted attempt at the next
   (per sector: generation `g−1`, `g+1`, zero only when `g = 1`, or torn).
   A copy whose sectors are all validly sealed but whose content is
   non-canonical is corruption and stops recovery (no silent fallback).
5. Space from overwritten or deleted objects becomes free once the next
   table is durable; a subsequent commit reuses it (lowest free chunk first,
   deterministically). There is no journal, therefore no record limit or
   separate compaction step.
6. Quotas count **committed plus staged** chunks per domain; an overwrite
   therefore temporarily requires space for old + new (copy-on-write).
7. Content is verified against its checksum per chunk on read. Corruption
   returns `Corrupt`, never silently different bytes.

**Known residual risk** (fixed in a test): one unreadable sector in the newest
table copy cannot be distinguished from an interrupted, unflushed rewrite of
that slot. Recovery then falls back to the previous generation (loss of the
last commit); content remains checked per chunk. FNV is not authentication;
an attacker with disk access can make consistent modifications. This falls
under B02.

## IPC v5 (224 payload bytes in Message320)

TAG `0x4d36454c4b000005`, version 5. Header: version/operation, request ID,
epoch, object, revision, length, status, name length, count, aux; data 64–223
(160 bytes). Operations: STAT, BEGIN, APPEND, COMMIT, ABORT, READ, DELETE,
RENAME, LIST (paginated, 3 entries per page with domain generation).

- Streaming upload: `BEGIN(object, verwachte revisie, totale lengte, naam)` →
  `APPEND(offset == ontvangen, ≤ 160 bytes)` … → `COMMIT`. The Dutch arguments
  mean expected revision, total length, name and received count. One session
  per domain; a new BEGIN from the same kernel-bound domain replaces an
  abandoned session (for example after app restart).
- `READ(object, actuele revisie, offset, max ≤ 160)` (current revision);
  never across a chunk boundary; an older revision returns `Stale`.
- Domain derives exclusively from the endpoint. An object from the other
  domain returns `Access`, an object ≥ 16 returns `Range`. All unused bytes
  must be zero; deviations return `Invalid` without I/O.
- The client strictly validates every response (echo, padding, per-operation
  shape) and treats deviations as `Protocol`.

## Acceptance

1. Host tests `volume-core` (17): large documents, reuse (60 commits,
   > 4 × capacity allocated), Quota/Full before I/O, domain isolation,
   malformed requests, streaming rules, tombstones, read-only, corruption,
   definite I/O errors, `Unknown` at every table-write position, and an
   **exhaustive crash simulation** over 10 mixed steps: every mutating disk
   operation interrupted, with prefix, torn, reordered and suffix persistence
   of the write cache. Mutation tests confirmed that omitting the flush
   before the table write and writing to the active slot are caught.
2. Oracle tests (`tests/test_volume_disk.py`, 8) and SDK completion tests.
3. Native gate `tools/test_volume.py`, seven actual QEMU invocations on one
   frozen source: normal → cold read-only recovery of exactly the same image;
   kill during content writes → cold recovery; kill during table write → cold
   recovery; corrupt image rejected before READY.
4. Every successful run requires exact marker order, raw exit 33 (or an
   actual host kill after the cut marker), image-hash binding, unchanged
   image when read-only, untouched canaries outside scope, and matching
   domain digests between guest report and independent oracle.

An emulator kill is not physical power loss; FNV is not authentication.
No production, encryption or physical-disk claim is made.
