# ADR-ENDPOINT-SHARE-20261223 — A process may own six endpoints

Status: accepted by the Builder workstream on 23 December 2026.

## Decision

- A process may own six endpoints (`MAX_OWNED_ENDPOINTS`, was four), and the kernel has 96 (`MAX_ENDPOINTS`, was 64).
- The table always has room for the full share of every process. A constant check in `crates/capability-core/src/lib.rs` stops the build when a change breaks that, for example a higher `MAX_PROCESSES`. So no process can fill the table for the others.

## Why

The volume service receives from Files, from init together with the document apps, and from Settings. The project service needs a fourth endpoint there, and the answers of the Key Service a fifth. The sixth is room to spare. [ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md) names the old limit. Where that record, [ADR-BYUF-PROJECT-PROFILE-20261222](ADR-BYUF-PROJECT-PROFILE-20261222.md) and [ADR-VOLUME-PROJECT-DOMAIN-20261222](ADR-VOLUME-PROJECT-DOMAIN-20261222.md) say that a process may own four, six applies.

## Rejected

One endpoint for init and the project service together. The separation between them would then depend on a check of the sender and no longer on the right itself.

## Document apps and the project service in one image

Init uses one link to the volume service for both: it stores the sealed key state on it, ends the rights of document apps, and closes the volume. A second link would not separate anything, because the volume service knows init by its ingress and process number and gives the same rights on both. [ADR-BYUF-PROJECT-PROFILE-20261222](ADR-BYUF-PROJECT-PROFILE-20261222.md) records what this means for the stored key state.
