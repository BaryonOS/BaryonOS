# ADR-WAIT-WITHOUT-COPY-20261230 — A wait request reads the permission state without a copy

**Status:** Proposed, 30 December 2026. It amends ADR-060 in `docs/DECISIONS.md` for wait requests only.

## Context

ADR-060 copies the complete `Engine` before each wait request (0x22), compares it afterwards on every result and wipes the copy. The `Engine` is now 635,304 bytes. An idle desktop waits often, so this work takes a large part of its processor time (#1896). A wait only reads the state.

**Decision:**

1. `kernel/src/m2/m3/wait.rs` reaches the `Engine` through one function that returns a shared reference. A wait request no longer makes the copy.
2. Every build with the feature `native-ipc-wait` keeps the complete copy, comparison and wipe. Its gate also runs a build with a planted change and expects the kernel to stop at the comparison.
3. A source check refuses other ways from `wait.rs` to the state. A constant in `capability-core` refuses a field with interior mutability.
4. All other requests keep the comparison of ADR-060.

## Consequences

Builds without `native-ipc-wait`, the product among them, no longer notice a write to the state from outside `wait.rs` during a wait request. The source check reads text and does not follow calls into the functions that it allows. Details are in [EXACT-AUTHORITY-SNAPSHOTS](../implementation/EXACT-AUTHORITY-SNAPSHOTS.md).

**Rollback:** restore the comparison in `wait::syscall`. No format or interface changes.
