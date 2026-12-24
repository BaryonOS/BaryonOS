# ADR-USER-QUOTA-20261224 — A process may own 2816 pages

**Status:** Accepted by the Builder workstream on 24 December 2026. Host tests and QEMU only.

**Decision:** `USER_QUOTA` is 2816 pages of 4 KiB, 11 MiB (was 2048, 8 MiB). A program image may have 2784 pages, the quota minus 32. The mapping table of the kernel (`MAPS`) uses the same constant. The limit stays hard for the image, for allocation and for heap growth. This replaces "the general `USER_QUOTA` stays 8 MiB" in point 6 (Q5) of the L01 decision in [`../DECISIONS.md`](../DECISIONS.md). The rest of that decision stays.

## Why

The window compositor with sign-in used 2011 of the 2016 pages an image could have. Of its 8183 KiB, 6835 KiB were the pixels of the open windows and 323 KiB were code. Text sizes and a window for opening files come next. The number stays below the 3072 pages of the L01 test artifact, so that test still shows that an artifact does not count toward the quota.

## Cost

The mapping table has one row for each of the sixteen processes and grows by 288 KiB, from 768 to 1056 KiB. It is in the data of the kernel file, so the file grows too. A list for the quota check at start grows by 6 KiB. The quota is one number for all, so every program can now use 3 MiB more, not only the compositor. It is a limit and reserves nothing. Programs together can still use up physical memory; that request is then refused.

## Rejected for now

Memory of their own for pixels. It needs a new kind of frame owner with its own budget, rights, cleanup and negative tests, and the L01 decision allows shared memory only when it is immutable. That is a separate design. It becomes necessary when the windows outgrow this quota.

**Rollback:** Restore 2048 in `kernel-core`, `sdk/runtime`, the image fixture, the AI job and the runners, and the limits in the linker script of the compositor. A compositor above 2016 pages must shrink first. No stored data depends on the number.
