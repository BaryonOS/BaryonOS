# ADR-BYUF-PROJECT-NAMES-20261222 — The name of a protected file is sealed inside it

**Status:** Proposed on 22 December 2026 for Builder's review, with the implementation. Builder agreed to the record, its binding and the replacing commit on the same day.

**Decision:** The name of a project is one more encrypted record of its own file. The volume stores only the neutral name `protected-<object>.byuf`. A rename stores a new version in the place of the current one.

## Record

- Kind `0x1004`, one of the optional extensions of PRV1. Another reader keeps the record and need not understand it. The native profile requires exactly one.
- The plain record always has 32 bytes, filled with zeros, so its size does not show the length of the name. A record that is not a valid name in this form is an authentication failure.
- It uses the content key of the project. The existing associated data binds it to the project and the revision. There is no new primitive and no new key.
- The neutral name is a fixed word and the object number. It holds no hash or part of the real name.
- A project without the record is refused. No product image has stored one, so there is no migration.

## Rules for the user

- **Restoring an older version keeps the current name.** Recovery of a damaged file and restoring from the trash take the name of the version they bring back.
- **A rename does not cost an older version.** It holds the same parts as the version it replaces. Text and name saved together are one ordinary new version.
- A name has at most 32 UTF-8 bytes, including the suffix. One that does not fit is refused with a message. It is never shortened.
- A damaged file stays in the list under its neutral name. It can go to the trash. It cannot be renamed, because its other parts cannot be sealed again.

## Replacing commit

- `COMMIT` in the volume service has one new flag. The new version takes the place of the current one and the history stays as it is. The change is one table write, so after a power cut there is the old or the new version.
- The volume service accepts the flag only in the project domain and answers `Access` elsewhere. The project service is the only client there. An older volume service refuses the flag.
- The project service authenticates every part of the current version before it seals them again under the new name.

## List

- The service reads the header, directory and name record of each project and authenticates those. It does not authenticate the other parts, so a name in the list says nothing about damage elsewhere in the file. For a project in the trash it reads the whole kept version.
- A project that cannot be authenticated gives an empty name and does not hide the others. A failure of the volume or key service fails the request.
- Names are read at every list request. Eight projects with 62,000 bytes of text each took about 39 ms in total under KVM, and about 44 ms in the trash. Names are therefore not read later per row, and nothing keeps them outside the service and its two clients.
- Files and the shell receive names. They are never written to a log, a marker or the disk. The shell uses only the authenticated name in a confirmation. Without one it shows the neutral name and says that the name could not be verified.

## Known limits

- The volume still shows how many projects there are, their size, their times and the number of kept versions.
- The replaced version stays on the disk as encrypted bytes until its space is used again, as after a purge.

**Rollback:** Before the product profile includes the service, remove the record and the flag together. After that, a volume with projects needs a reader for this record. An image without it refuses those projects and leaves them unchanged.
