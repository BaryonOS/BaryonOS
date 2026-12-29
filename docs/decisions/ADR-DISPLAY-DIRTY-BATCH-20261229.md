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
