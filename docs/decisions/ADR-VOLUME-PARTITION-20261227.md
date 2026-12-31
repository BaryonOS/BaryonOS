# ADR-VOLUME-PARTITION-20261227 — Select a bounded volume on an installed data partition

**Status:** Proposed for virtual machines under #1658. The kernel and service must be tested together before integration.

**Decision:** Keep the [installed disk checks](ADR-DISK-LAYOUT-20261222.md) and the [ring 3 format boundary](../implementation/M6E-SCALABLE-VOLUME.md). Only a confirmed installed data partition of at least 64 MiB participates. Its first four sectors remain a separate read-only probe. The service initially receives read access to the rest of the partition. Other layouts keep their current limits.

After checking the head, the signed volume service reads sector zero of the scope and both possible second table headers. A legacy table or legacy format marker retains its original scope. A version 7 table uses the partition remainder. Conflicting or newer sealed headers block mounting. After a header read error, only positive evidence of an existing version 7 table permits recovery, and a complete copy is still required. A blank candidate requires the full empty-range check before first format. The existing interrupted-format protocol remains in force. A fresh public identifier comes from firmware randomness. It confers no authority.

In the window session, call `0x55` exchanges the designated read handle for the selected scope once. The caller supplies the handle and sector count with four reserved zero arguments. The kernel fixes the process, device and start, permits only the original count or the confirmed remainder, preserves read-only policy and binds a replacement to the same selection. Only the volume service can select. It remains trusted for format recognition. Apps receive no block handles. The kernel does not parse a table or infer ownership from a header.

Verify refusal on a used head and on unclaimed nonzero data, preservation outside both scope sizes, recovery with one surviving copy, power loss, exhaustion, process replacement and denial for other callers. Capacity does not provide authentication, encryption or rollback protection.

**Amendment of 30 December 2026 (#2258, #1658) — numbers 32 to 39 are reserved.** In the personal domain of a version 7 volume, record 32 + *n* holds the text of document *n* (0 to 7) that Files keeps for a person who has not saved it. It is an ordinary record, so the format does not change. These numbers are now on disks and stay reserved for good, also when a volume holds more than eight documents:

- No document, list, search or free place uses 32 to 39. A longer list of documents passes them over.
- Only Files, through the full client of the personal domain, can address them. Document apps, the restore portal, a read-only client and the other domains are refused.
- A document with another number than 0 to 7 needs its own decision on where its unsaved text goes.

`numbers_32_to_39_belong_to_kept_text_alone` in `sdk/document-session/tests/kept.rs` fails when Files offers one of these numbers for a document, when a list shows one, or when the service lets another client use one. Removal is DELETE and PURGE. Neither overwrites the old bytes, as for every document.

**Amendment of 31 December 2026 (#1765) — room for later accounts is reserved.** Baryon OS has one account and refuses a second. The numbers below stay free on every version 7 volume, so that a later release can add accounts without moving anything. No byte on the disk changes.

- Objects 9 to 15, in the domain of init, are for the key states of the accounts at places 1 to 7: place *n* has object 8 + *n*, named `key-state-n`. Object 8 is that of the first account. `stored_object` answers only for place 0 until a second account is built.
- Blocks 480 to 511 and 517 to 895, counted from the start of the data area, are for the system records of accounts. The first 34 sectors of the second table copy lie between them. The reserved blocks are not promised to be zero: a later version writes them before it reads them.
- Bytes 56 to 63 of a document record are for its owner. They must be zero, and a record with another value is refused.
- A second account comes with a higher table version, written by a confirmed release only when that account is made. Older releases then report a newer volume and change nothing. There is no way back to such a release, so the screen says so first.

`table.rs` in `services/volume/src` does not compile when these blocks are no longer exactly what the table and the first page leave. `the_room_for_later_accounts_stays_unused` in `services/volume/tests/large.rs` fails when making a volume or saving in every domain writes there, or when another domain than that of init can write objects 8 to 15. No check sees another use by init itself: `stored_object` is the only source of these numbers.

**Amendment of 31 December 2026 (#2406) — part of that room is for security keys of the first account.** Signing in with a security key is designed and not built. Its records do not fit in the block that holds one side of the sign-in records. No byte on the disk changes.

- Blocks 480 to 483 are for the key records of the first account: one block for each of the two sides, one for a write in progress and one spare. The other reserved blocks stay for later accounts.
- Objects 22 and 23, numbers 6 and 7 in the domain of the settings service, are for these records, one for each side.
- Using them comes with a higher table version, written only by a confirmed release, when the first key is added, and only while the recovery image and every installed release can read it. That last condition holds for a second account too. Older releases then change nothing and open nothing on that volume, so the screen says so first.

The check for the reserved blocks above covers these blocks. Nothing checks objects 22 and 23 yet; no code uses them.

**Rollback:** There is no automatic conversion of existing volumes. Preserve version 7 media and reopen them with a compatible reader to export the data before downgrading. Keep a verified independent copy. Never format an unrecognised disk to make an older system start. Roll back loader, kernel and service together. A system from before the amendment does not show the records 32 to 39 and leaves them on the disk.
