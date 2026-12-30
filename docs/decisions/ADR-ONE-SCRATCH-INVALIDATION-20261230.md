# ADR-ONE-SCRATCH-INVALIDATION-20261230 — A temporary page is invalidated once, after its use

**Status:** Proposed, 30 December 2026. It amends ADR-024 and ADR-075 in `docs/DECISIONS.md` on one point: the invalidation before use.

## Context

The kernel reaches a page of a program or a page table through a temporary slot. ADR-024 asks for an `invlpg` before use and one after clearing. An idle desktop does this many thousands of times per second (#2195).

**Decision:**

1. The five functions in `kernel/src/m2/paging.rs` that fill a slot no longer invalidate before use. They still clear the slot and invalidate it after use, on the same CPU.
2. A compiler fence takes the place of the removed instruction, so that no access to the page moves before the write of its table entry.
3. The slots of the boot stage and `m2_legacy` keep both invalidations.

The slot is empty and invalidated when it is filled. A processor does not cache an entry that is not present, so there is nothing to invalidate (Intel SDM vol. 3A, 4.10.4.3, "no invalidation is necessary"; AMD APM vol. 2, 5.5.3, which allows marking an entry as present without maintaining the TLB).

## Consequences

An idle desktop used 10.4 % of a processor instead of 11.9 % in one comparison with KVM. The invalidation after use is now the only one: code that would leave a slot without it would be a fault. A slot that is still filled stops the kernel, as before.

**Rollback:** put `invalidate(va)` back in the place of the fence. No format or interface changes.
