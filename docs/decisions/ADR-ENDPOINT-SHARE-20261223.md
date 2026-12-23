# ADR-ENDPOINT-SHARE-20261223: a process may own six endpoints

Status: accepted by the Builder workstream on 23 December 2026.

## Decision

- A process may own six endpoints (`MAX_OWNED_ENDPOINTS`, was four), and the kernel has 96 (`MAX_ENDPOINTS`, was 64).
- The table always has room for the full share of every process. A constant check in `crates/capability-core/src/lib.rs` stops the build when a change breaks that, for example a higher `MAX_PROCESSES`. So no process can fill the table for the others.

## Why

In the product, the volume service receives from Files, Settings, init and the document apps. The project service needs a fifth endpoint there, and the answers of the Key Service a sixth. This is the decision that [ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md) asks for in its fourth point. Where that record, [ADR-BYUF-PROJECT-PROFILE-20261222](ADR-BYUF-PROJECT-PROFILE-20261222.md) and [ADR-VOLUME-PROJECT-DOMAIN-20261222](ADR-VOLUME-PROJECT-DOMAIN-20261222.md) say that a process may own four, six applies.

## Rejected

One endpoint for init and the project service together. The separation between them would then depend on a check of the sender and no longer on the right itself.

## Not covered

Document apps and the project service do not run in one image yet: both fill the same start words of init for its link to the volume service.
