# ADR-DISPLAY-DIRTY-BATCH-20261229 — Bounded dirty-tile presentation

**Status:** Proposed; implementation and verification are incomplete.

**Decision:** Add opt-in dirty-tile batches to the existing DISPLAY transport.

Calls 0x86..0x89 begin, stage, present and abort work under the existing live
grant and private PID/object-key/geometry-epoch. A monotonic nonzero token grants
no authority. Stage copies validated metadata and complete pixel ranges before
mutation. Tiles follow the 32 by 8 grid with exact clipped edges; duplicates
replace a tile. An active batch excludes direct blits. Present preflights all
retained output before stores and consumes the token. Exhaustion fails closed.

One private ledger retains dynamic supervisor-only kernel pages, four fixed
1024-byte tile slots per page. Its geometry-bound cap is
ceil(ceil(width/32)*ceil(height/8)/4), at most 2025 pages. Every page also consumes
the global free-frame budget. No permanent reserve, user mapping, DMA alias,
app-quota or frame-pool increase is introduced.

Stage validates the fixed batch shape and the live owner/alias state of its
single destination page before copying. It does not access other retained pages.
Present revalidates the complete ledger and every live owner/alias before pixel
and output preflight, then performs stores. A change to a non-destination page
may therefore be detected at present or cleanup, always before that page is
used for publication. No cached allocator identity is assumed; the existing
Kernel-owner allocation-identity limitation remains unchanged.

Duplicate-page preflight uses one private static bitmap over the fixed frame
pool rather than repeated prefixes: at most 2025 page visits and 1024 cleared
bitmap words for the current 65536-frame pool. The bitmap adds 8192 static bytes,
without allocating an 8192-byte stack temporary or adding dynamic page rights.
These structural bounds do not establish measured presentation latency.

Abort invalidates first and never allocates; scrub/free precedes reuse. Cleanup
uncertainty quarantines handles and cannot report success. Matching successful
DISPLAY-close, owner rotation and process retirement clean retained work;
foreign or failed close cannot discard another owner's batch. Scratch mappings
are temporary and non-nested. No user pointer survives a syscall. Metadata is
initialized statically and cleared in place, not copied through a ledger-sized
stack object.

The existing single-CPU/IF0 boundary serializes the final copy. This adds no SMP,
vblank, physical atomicity or measured flash guarantee. Hardware failure during
stores has no rollback guarantee; copy/scrub duration remains unmeasured.

The compositor retains damage until success, restages new damage, acknowledges
SUR after its finite batch, and aborts before lock allocation and opaque cover.
Geometry epoch is not an authenticated-session epoch. Resize completion remains
distinct. Native ownership/restart/refusal, cleanup, buffer, ACK-order and
independent frame/luminance evidence remain required. Host mocks do not establish
acceptance of #1256.

**Rollback:** Abort and scrub retained batches before removing the opt-in caller and transport together. Preserve direct-blit authorization.
