# ADR-ENDPOINT-SHARE-20261223 — A process may own six endpoints

**Status:** Accepted by the Builder workstream on 23 December 2026. Host tests and QEMU only.

**Decision:** A process may own six endpoints (`MAX_OWNED_ENDPOINTS`, was four), and the kernel has 120 (`MAX_ENDPOINTS`; 64 before this record, 96 until 1 January 2027, when `MAX_PROCESSES` went from 16 to 20). The table has room for the full share of every running process. A constant check in `crates/capability-core/src/lib.rs` stops the build when a change breaks that, for example a higher `MAX_PROCESSES`.

## Why

The volume service receives from Files, from init together with the document apps, and from Settings. The project service needs a fourth endpoint there, and the answers of the Key Service a fifth. The sixth is room to spare. [ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md) names the old limit. Where that record, [ADR-BYUF-PROJECT-PROFILE-20261222](ADR-BYUF-PROJECT-PROFILE-20261222.md) and [ADR-VOLUME-PROJECT-DOMAIN-20261222](ADR-VOLUME-PROJECT-DOMAIN-20261222.md) say that a process may own four, six applies.

## Limits

The endpoint of an ended process keeps its place in the table while another process still holds a handle to it. Processes that keep such handles can still use up the table together with replacements of the ended ones. This limit existed before.

## Rejected

One endpoint for init and the project service together. The separation between them would then depend on a check of the sender and no longer on the right itself.

## Document apps and the project service in one image

Init uses one link to the volume service for both: it stores the sealed key state on it, ends the rights of document apps, and closes the volume. A second link would not take any right away from init, because the volume service knows init by its ingress and process number and gives the same rights on both. The key state now shares a queue of 20 messages with the requests of the apps. The kernel keeps a place in it for each sender ([ADR-QUEUE-SHARE-20261223](ADR-QUEUE-SHARE-20261223.md)), so apps can delay init by at most 19 requests but cannot keep it out. [ADR-BYUF-PROJECT-PROFILE-20261222](ADR-BYUF-PROJECT-PROFILE-20261222.md) records what this means for the stored key state.

The project service and `native-window-session-keystate` still exclude each other, because both use the first ingress of the Key Service. The build stops on that combination.

**Rollback:** Restore both constants in `crates/capability-core/src/lib.rs`, the quota check in `sdk/examples/supervisor/src/client.rs` and the numbers in the two digest contracts. The project TEST profiles still fit in four endpoints for each process.
