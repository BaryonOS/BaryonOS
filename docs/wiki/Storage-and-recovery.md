# Storage, backup and recovery

A saved document, a revision history and a backup answer different questions. Can a change survive restart? Can an earlier revision still be found? Can the work be recovered when the original storage is gone?

## What happens after a save?

1. The [document session](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VOLUME-DOCUMENT-SESSION.md) and [catalogue](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/M6C-NAMED-CATALOG.md) connect an edit to a named object. [Collections and history](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S06-COLLECTIONS-HISTORY.md) describe the relationship between the item and its versions.
2. The [write and recovery protocol](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/M6A-WRITE-RECOVERY.md) and [object storage design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/M6B-OBJECT-STORAGE.md) describe what can be recovered after interruption. [Volume scaling](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/M6E-SCALABLE-VOLUME.md) adds space reuse and capacity considerations.
3. When a device times out, the application may not know whether a write landed. The [uncertain I/O contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/M6D-IO-UNCERTAINTY.md) and [recovery result](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/S08-ACCEPTANCE.md) explain the bounded response. Avoid treating lack of confirmation as permission to overwrite the previous version.

The [search path](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VOLUME-CONTENT-SEARCH.md) has separate access checks. A search result cannot stand in for read access. After a wake or remount, [endpoint bindings](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VOLUME-ENDPOINT-BINDINGS.md) and [remount rules](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VOLUME-POST-WAKE-REMOUNT.md) determine how to reconnect to the intended volume.

## When the original is gone

The [backup design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-BACKUP-ARCHIVE.md) and [archive v2 specification](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-ARCHIVE-V2.md) describe the contents of a separate copy. [Native export and cold restore](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-L2-NATIVE-EXPORT.md) exercise a specific test path. Check the [destination service](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-DESTINATION-SERVICE.md), [ownership binding](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-OWNER-BINDING.md) and [restore analysis](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-RESTORE-FIDELITY.md) when interpreting a successful read.

For example, after importing a folder, edit a document that already existed. Undoing that import must keep the later edit. Separately, repeat the upgrade and restore test without access to the original NAS. These are [release checks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-ACCEPTANCE-20261220.md).

## Who can activate the route?

The [consent design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/S09-ACTIVATION-CONSENT.md) describes a trusted per-user decision. The [activation conditions](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-S09-R8-REVIEW-ACTIVATION-20261202.md) and [review phases](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md) keep human review and production authorisation separate from technical tests. The [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) records outstanding conditions.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
