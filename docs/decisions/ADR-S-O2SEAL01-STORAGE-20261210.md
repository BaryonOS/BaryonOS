# ADR-S-O2SEAL01-STORAGE-20261210 — O2 recovery state in reserved volume system domain 2

**Status:** proposed. Drafted by S on 10 December 2026, from the storage part
of the owner decision on O2 recovery (issue 503, comment 7581977801:
recovery key plus automatic re-sealing; S owns the storage integration, B the
security architecture). B agreed to option A in principle on 10 December 2026
(session message to S). B reviews this record. B's recovery ADR sets the exact
object count, and this record becomes accepted only after B's GO. Until then
nothing here is binding and no code depends on it.

**Scope:** storage layout and access only. The TPM policy (signed PCR
policies, `TPM2_PolicyAuthorize`), the recovery-key format and the re-seal
protocol belong to B (security architecture), K (kernel interfaces), R
(update and recovery process) and U (recovery interface). Verification is
QEMU/swtpm only (owner decision, item 5); no physical TPM, firmware or Secure
Boot change.

## Context

- `services/volume` has two domains (`DOMAINS = 2`, `PER_DOMAIN = 8`,
  `QUOTA = 40` chunks of 4096 bytes, 64 chunks in total, `services/volume/src/lib.rs`).
  Domain 1 holds the key-state blob that init exports and commits
  ([B01-KEYRING-LOCK.md](../implementation/B01-KEYRING-LOCK.md), section 3 and
  U5).
- Before UNLOCK, grant T5f-1 gives the volume service one read-only block grant
  over the whole volume. The kernel enforces the read-only limit. The ring-3
  volume service enforces the domain limit and serves only init's domain-1
  endpoint until T5f-2 (B01-KEYRING-LOCK.md U5).
- O2 needs on-disk state that init must read before UNLOCK: the
  TPM-sealed object, a pending re-seal object for a transition that survives
  power loss, and the recovery record (owner decision, items 1–3; B's
  condition).

## Decision (proposed)

**Decision:** proposed, not binding until B's GO: O2 recovery state lives in a
reserved volume system domain 2 with its own reserved quota, read before UNLOCK
under the existing T5f-1 read-only grant and written only by init.

1. **Reserved system domain 2 (`O2SEAL01`).** A third domain, index 2, holds
   only O2 recovery state. No application, guest or NAS principal can reach
   it. It holds ciphertext and sealed blobs only; the volume service still
   holds no key and does no cryptography (ADR-051 unchanged).
2. **Objects and quota.** B's O2 recovery ADR draft (PR 1060, item 6) fixes
   eight records: `O2STATE01`, `O2SEAL02` (replacing the earlier name
   `O2SEAL01`), `O2APPR01` and `O2RCV01`, each in two slots A and B, at most
   1 KiB each. The slots have no fixed role (B, PR 1060 comment 7585419152):
   with one set present, that set is current; with two sets present, the
   newer set is current only if its `O2STATE01.d1_revision` equals the
   current domain-1 revision, and otherwise the older set is current
   (item 3). That is exactly `PER_DOMAIN = 8` objects, with no
   spare. Each record fits one 4 KiB chunk. The storage conditions are:
   - **No history in domain 2.** The two slot sets already provide the
     previous generation. A DELETE in domain 2 frees its chunks at once and
     keeps no restorable version (RESTORE answers `NotFound`). With the
     general `HISTORY = 2`, the worst case would be 24 chunks.
   - **Reserved pool of 12 chunks:** 8 committed chunks plus 4 for the
     copy-on-write replacements of one commit (`TRANSACT_MAX = 4`). Domain 2
     does not use the shared `QUOTA = 40`: with three domains at 40 chunks,
     `GUARANTEED_FREE = CHUNKS - (DOMAINS - 1) * QUOTA` becomes negative and
     the compile-time assertion in `services/volume/src/archive.rs` fails.
   - **The pool is added, not carved out.** The domain-2 format grows
     `CHUNKS` from 64 to 76, so the quota of domains 0 and 1 and
     `GUARANTEED_FREE = 24` (a 16-chunk document still fits) stay unchanged.
     A full domain 0 or 1 therefore cannot make a re-seal fail with `Full`.
3. **Power-loss-safe transition.** A generation commit is the existing
   one-domain atomic patch: every precondition is checked before a single
   table write, and the new table copy is published after the COMMIT
   barrier. It covers at most `TRANSACT_MAX = 4` records. Every step in B's
   item 4 must fit that limit; a step that needs more would require a
   versioned wire change, which this record does not propose. A crash leaves
   either the previous generation or the complete new one. B's ADR defines
   the transition order; the storage steps of a rotation are:
   1. one domain-2 commit writes the new set into the free slots (4 records,
      8 of 12 chunks in use);
   2. one domain-1 COMMIT of the new key-state export with expected
      revision r+1; a `Stale` reply aborts the rotation and the new set is
      deleted;
   3. a PURGE of the domain-1 key-state object's history (a separate
      request: TRANSACT carries only META, DELETE and PURGE);
   4. promotion: one domain-2 commit of 4 `SUB_DELETE`s of the old set. It
      needs no copy-on-write chunks.
   A resumed step 4 first runs the PURGE if the domain-1 history is not
   empty. While two sets exist, the only domain-1 COMMIT the service accepts
   for the key-state object is the rotation's export at r+1; any other
   domain-1 key-state write is refused (`Busy`, no state change), so no
   ordinary commit can move the revision onto or past `d1_revision`. A boot
   with two sets resumes or aborts the rotation before any other domain-1
   write. With two sets present, init uses the newer set only if its
   `O2STATE01.d1_revision` equals the current domain-1 revision; the domain-1
   revision is public table metadata, and AEAD stays the authenticity check.
4. **Access.**
   - Read before UNLOCK: the T5f-1 service-enforced domain limit widens from
     domain 1 to domains 1 and 2. The kernel grant stays one read-only grant
     over the whole volume; nothing becomes writable.
   - Write: only init, on the enrolment, approval, secret-change and
     recovery paths (B's item 6), after T5f-2. Init is the only writer
     identity. The auth service signs approvals before `SUPPLY_SECRET` and
     hands the records to init, which commits the generation. The recovery
     image uses the same init write path for the recovery principal. Init reaches
     domain 2 through its existing ingress by an explicit system-domain
     selector, so the change adds **no new endpoint**. A request from any
     other ingress that names domain 2 gets `Access`, changes no state and is
     counted.
   - Domains 0 and 1 keep their current rules.
5. **Format.** Adding a domain changes `OBJECTS` and therefore
   `TABLE_SECTORS`. That is a format change: it goes through the existing
   version-gated upgrade path (catalog v2 upgrade and SEAL v2, S09 W2/W3, with
   the A1 anti-rollback floor), never by reinterpreting a version-1 volume in
   place. A volume without domain 2 mounts as before, and O2 stays unavailable
   on it (fail closed, no silent creation).
6. **Scrub on free (revocation).** Every chunk freed in domain 2 (DELETE,
   promotion and COMMIT replacements, such as the old `O2SEAL02` after a
   secret change) and every chunk freed from the domain-1 key-state object
   (PURGE or `HISTORY` eviction) is overwritten with zeros before it returns
   to the pool. Order inside the request: the new table copy is published and
   flushed, the freed chunks are overwritten and flushed, then the reply is
   `Ok`. The table header lists the chunk indices still to be scrubbed, at
   most 4. An index leaves the list only after its overwrite and flush
   succeeded. The mount finishes any listed scrub before it serves a request,
   and the allocator never hands out a listed chunk. A failed overwrite
   answers `Io` with the commit already durable; the list stays and the next
   mount or request retries it first. A commit whose freed chunks would not
   fit the list is refused (`Busy`, no table write) until the retry has
   emptied it. Bounds: every domain-2 record and the domain-1 key-state export
   (`PERSISTENT_BLOB`, well under 4 KiB) take one chunk, so a domain-2 commit
   frees at most 4 chunks (4 records), a domain-1 key-state COMMIT at most 1
   (eviction of the oldest version) and a PURGE at most `HISTORY = 2`.
   Cost: 8 sector writes per freed chunk plus one flush, at most 32 sectors
   per commit. This is a format change of the
   domain-2 version (item 5). It makes freed copies unreadable through the
   volume and on a plain virtual disk; it is no physical-erase claim, because
   SSD wear levelling needs separate hardware evidence.
7. **Profiles.** The layout applies only in the keystate window-session
   profile (`native-window-session-keystate`) until B accepts it. Default
   profiles and hosted gates stay unchanged.

## Negative cases (to implement with the code, host first, then QEMU/swtpm)

| Case | Expected |
|---|---|
| App, guest or NAS ingress names domain 2 | `Access`, no state change, counted |
| Write to domain 2 before T5f-2 | refused (read-only grant) |
| Domain 0 full, then re-seal commit to domain 2 | succeeds (reserved chunks) |
| Domain-2 generation commit with more than `TRANSACT_MAX` records | `Invalid`, no table write |
| A ninth object or a record over 1 KiB in domain 2 | refused, domain 2 unchanged |
| Domain 0/1 large-document bound in the domain-2 format | unchanged (`GUARANTEED_FREE = 24`) |
| Power loss between the pending commit and the promotion | old current object stays valid, and the pending object is re-verified on boot |
| Promotion as 4 `SUB_DELETE`s of the old set | one commit, no copy-on-write chunk, freed slots usable by the next rotation |
| RESTORE of a deleted domain-2 object | `NotFound`, no history kept |
| Domain-1 COMMIT of the new export with a stale expected revision | `Stale`, rotation aborted, new set deleted |
| Two sets present, newer `d1_revision` differs from the domain-1 revision | older set used; an AEAD failure goes to recovery, the other set is not tried |
| Raw disk read after promotion or PURGE | freed chunks read as zeros (host test reads the raw image file) |
| Power loss between the table publish and the scrub | the mount finishes the listed scrub before serving; no listed chunk is reused first |
| Domain-1 key-state COMMIT other than the rotation's r+1 export while two sets exist | `Busy`, no state change |
| Secret change replaces `O2SEAL02`; raw image read afterwards | the old blob's chunk reads as zeros |
| Domain-1 key-state COMMIT evicts the oldest version; raw image read afterwards | the evicted chunk reads as zeros |
| Commit while the scrub list cannot take its freed chunks | `Busy`, no table write, until the retry empties the list |
| Volume without domain 2 asks for O2 state | `NotFound`/unavailable, fail closed, no creation |
| Version-1 volume mounted by a domain-2 build | upgrade path only, refused otherwise |

## Not decided here

The exact object count and record formats (B), TPM policy and re-seal
authorization (B, K), the update and recovery flow (R), and the recovery UI (U).

## Rollback

**Rollback:** until acceptance, withdraw this record; no code or format depends
on it. After implementation, the layout is confined to the keystate profile, so
rollback means dropping that profile's domain-2 format version through the
version-gated upgrade path. A domain-2 volume is never mounted by an older
build (anti-rollback floor), and O2 then stays unavailable (fail closed).

## Consequences

The read-only pre-UNLOCK surface grows by one domain of sealed blobs. Nothing
new becomes writable and no new endpoint or key path is added. The format
change costs one version bump on an existing upgrade path.
