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

**Rollback:** There is no automatic conversion of existing volumes. Preserve version 7 media and reopen them with a compatible reader to export the data before downgrading. Keep a verified independent copy. Never format an unrecognised disk to make an older system start. Roll back loader, kernel and service together. A system from before the amendment does not show the records 32 to 39 and leaves them on the disk.
