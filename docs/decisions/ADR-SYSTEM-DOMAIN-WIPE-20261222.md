# ADR-SYSTEM-DOMAIN-WIPE-20261222 — The system domain keeps no earlier versions

**Status:** Proposed by Builder on 22 December 2026, for independent review with the implementation.

**Decision:** Volume domain 2, the system domain, stores only the current version of a record. Space that a change frees is overwritten with zeros right after the change is durable. This carries out the rule "No history in domain 2" of [ADR-S-O2SEAL01-STORAGE-20261210](ADR-S-O2SEAL01-STORAGE-20261210.md) for the table format that the product image already uses.

## Reasons

- **Old sign-in records must go.** The sealed records of a replaced password must not stay readable in an earlier version or in free space.
- **The earlier versions had no user.** The settings service, the only client of this domain, keeps two copies of its own and never restores a version of the volume.
- **Space.** The domain has eight chunks. With two earlier versions per record, two settings records alone could take six. Without them, two settings records, one incident log and two sets of sign-in records take five, and a save in progress takes a sixth.

## Rules

- The change is made durable first. Only then the freed chunks are overwritten and flushed. A power cut at any write leaves the record as it was before or after the change, never something in between.
- A successful answer always means that the change is durable. A failed overwrite does not turn it into an error, because clients read `Io` as "nothing was saved".
- Every start with write access overwrites all unused chunks of this domain that still hold content. This covers a power cut during the overwrite, a failed overwrite, and an upload that was never completed. An error there does not close the documents of the user.
- `RESTORE` finds no earlier version in this domain.
- The table format, the scope and domains 0, 1 and 3 do not change.

## Limits

- A solid-state drive can keep an old copy of a sector that the system has overwritten. The records are sealed for that reason; the overwrite is an extra measure and not proof of deletion.
- A failed overwrite is not reported to the client. It is repeated at the next start.
- A volume written by an earlier version keeps the earlier versions of a record until that record is saved again.
- A start without write access overwrites nothing.
- The key state in domain 1 is not covered.

**Rollback:** The change can be reverted at any time. Older code reads the volume, because a record without earlier versions was already valid. Content that was overwritten does not come back.
