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
     copy-on-write replacements (one per record). Domain 2
     does not use the shared `QUOTA = 40`: with three domains at 40 chunks,
     `GUARANTEED_FREE = CHUNKS - (DOMAINS - 1) * QUOTA` becomes negative and
     the compile-time assertion in `services/volume/src/archive.rs` fails.
   - **The pool is added, not carved out.** The domain-2 format grows
     `CHUNKS` from 64 to 76, so the quota of domains 0 and 1 and
     `GUARANTEED_FREE = 24` (a 16-chunk document still fits) stay unchanged.
     A full domain 0 or 1 therefore cannot make a re-seal fail with `Full`.
3. **Power-loss-safe transition.** The volume has no atomic multi-object
   content write: TRANSACT carries only META, DELETE and PURGE, and COMMIT
   publishes one object's staged content. This record proposes no wire change.
   A set is therefore written by staging and published by a marker:
   - Each record of a new set is one ordinary COMMIT into a free slot (a new
     object, so no copy-on-write chunk; 8 of 12 chunks in use once the set is
     complete). `O2STATE01` is written last and is the publication marker. It
     carries SHA-256 digests over the exact encoded bytes of `O2SEAL02`,
     `O2APPR01` and `O2RCV01` of the same slot set (3 x 32 bytes; format
     fixed by B, PR 1085) and `d1_revision` (below). Init computes and checks
     the digests; the volume still does no cryptography. They give integrity
     and completeness only; authenticity stays with AEAD and the TPM policy.
   - A set is complete only if its `O2STATE01` exists and the three other
     slots hold records whose digests all match. An incomplete set is never
     used. The read-only pre-UNLOCK mount (T5f-1) ignores it and selects
     among complete sets only; its slots stay occupied, so no new rotation
     can start. On the first writable mount after UNLOCK (T5f-2), init
     deletes it before any other domain-2 write (one TRANSACT of at most 4
     `SUB_DELETE`s). A crash during staging therefore leaves the previous
     complete set in force.
   - Each single COMMIT and each TRANSACT is the existing one-domain atomic
     patch (every precondition checked before one table write, the new table
     copy published after the barrier), so every step leaves either its
     previous or its complete new state.

   B's ADR defines the transition order; the storage steps of a rotation are:
   1. stage the new set into the free slots, `O2STATE01` last;
   2. one domain-1 COMMIT of the new key-state export with expected
      revision r; the committed version's content revision is r+1. A
      `Stale` reply aborts the rotation and the new set is deleted;
   3. a PURGE of the domain-1 key-state object's history (a separate
      request);
   4. promotion: one TRANSACT of 4 `SUB_DELETE`s of the old set. It needs no
      copy-on-write chunks.

   **Selection uses the content revision.** `O2STATE01.d1_revision` is the
   content revision of the domain-1 export the set belongs to: the revision
   recorded in the current version when it was committed (STAT reply bytes
   72..80, `Version.revision`). PURGE and META increase the object revision
   but leave the current version's content revision unchanged, so a crash
   after step 3 still selects the new set. With two complete sets present,
   init uses the newer set only if its `d1_revision` equals that content
   revision, and otherwise the older set; AEAD stays the authenticity check.
   A resumed step 4 first runs the PURGE if the domain-1 history is not
   empty. While two sets exist (complete or being staged), the only domain-1
   COMMIT the service accepts for the key-state object is the rotation's
   export; any other domain-1 key-state write is refused (`Busy`, no state
   change). A boot with two sets selects as above before UNLOCK, and resumes or aborts
   the rotation on the first writable mount after UNLOCK, before any
   other domain-1 write.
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
5. **Format.** Adding a domain changes `OBJECTS`, and therefore
   `TABLE_SECTORS`, the position of the second table copy and `DATA_START`;
   table recovery reads those positions from build-time constants. The
   destination catalog upgrade (S09 W2/W3) does not cover the volume table, so
   this record does not rely on it. The domain-2 layout is available only on
   a **newly provisioned volume** in the keystate profile; its table header
   carries a new layout version, and a build that does not know a layout
   version refuses to mount it (`Corrupt`, no write). An existing two-domain
   volume keeps mounting as before, and O2 stays unavailable on it (fail
   closed, no silent creation). An in-place, crash-safe volume-layout
   migration for existing installations is a separate S item with its own
   ADR; it is not decided here.
6. **Scrub on free (revocation).** Every chunk freed in domain 2 (DELETE,
   promotion and COMMIT replacements, such as the old `O2SEAL02` after a
   secret change) and every chunk freed from the domain-1 key-state object
   (PURGE or `HISTORY` eviction) is overwritten with zeros before it returns
   to the pool. Order inside the request: the new table copy is published and
   flushed, the freed chunks are overwritten and flushed, then the reply is
   `Ok`. The table header lists the chunk indices still to be scrubbed, at
   most 4. An index leaves the list only after its overwrite and flush
   succeeded. The allocator never hands out a listed chunk. The read-only
   pre-UNLOCK mount (T5f-1) cannot write: it serves committed records as
   usual, keeps the list and its chunks reserved, and never reads a listed
   chunk. The first writable mount (T5f-2, after UNLOCK) finishes the listed
   scrub before it serves any write. A failed overwrite answers `Io` with the
   commit already durable; the list stays and the next writable mount or
   request retries it first. A commit whose freed chunks would not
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
| Crash while staging a new set (before or after some records, before `O2STATE01`) | pre-UNLOCK read-only mount ignores the incomplete set and uses the previous complete set; the first writable mount after UNLOCK deletes it before any other domain-2 write |
| `O2STATE01` present but another record's digest differs | set incomplete, never used, deleted |
| Crash after the PURGE (step 3), before promotion | object revision moved, content revision unchanged; the new set is selected and step 4 resumes |
| Domain-1 export committed, then META on the key-state object | content revision unchanged; selection unchanged |
| Existing two-domain volume under a domain-2 build | mounts as before, O2 unavailable |
| Domain-2 volume under a build without that layout version | `Corrupt`, no write |
| A ninth object or a record over 1 KiB in domain 2 | refused, domain 2 unchanged |
| Domain 0/1 large-document bound in the domain-2 format | unchanged (`GUARANTEED_FREE = 24`) |
| Power loss between the pending commit and the promotion | old current object stays valid, and the pending object is re-verified on boot |
| Promotion as 4 `SUB_DELETE`s of the old set | one commit, no copy-on-write chunk, freed slots usable by the next rotation |
| RESTORE of a deleted domain-2 object | `NotFound`, no history kept |
| Domain-1 COMMIT of the new export with a stale expected revision | `Stale`, rotation aborted, new set deleted |
| Two sets present, newer `d1_revision` differs from the domain-1 revision | older set used; an AEAD failure goes to recovery, the other set is not tried |
| Raw disk read after promotion or PURGE | freed chunks read as zeros (host test reads the raw image file) |
| Power loss between the table publish and the scrub, reboot | read-only pre-UNLOCK mount serves domains 1 and 2 with the list kept and its chunks reserved; the writable mount after UNLOCK finishes the scrub before any write; no listed chunk is reused first |
| Domain-1 key-state COMMIT other than the rotation's r+1 export while two sets exist | `Busy`, no state change |
| Secret change replaces `O2SEAL02`; raw image read afterwards | the old blob's chunk reads as zeros |
| Domain-1 key-state COMMIT evicts the oldest version; raw image read afterwards | the evicted chunk reads as zeros |
| Commit while the scrub list cannot take its freed chunks | `Busy`, no table write, until the retry empties the list |
| Volume without domain 2 asks for O2 state | `NotFound`/unavailable, fail closed, no creation |

## Not decided here

The exact object count and record formats (B), TPM policy and re-seal
authorization (B, K), the update and recovery flow (R), and the recovery UI (U).

## Rollback

**Rollback:** until acceptance, withdraw this record; no code or format depends
on it. After implementation, the layout is confined to the keystate profile, so
rollback means re-provisioning without the domain-2 layout; there is no
downgrade path. A domain-2 volume is refused by a build that does not know
its layout version, and O2 then stays unavailable (fail closed).

## Consequences

The read-only pre-UNLOCK surface grows by one domain of sealed blobs. Nothing
new becomes writable and no new endpoint or key path is added. The format
change costs one version bump on an existing upgrade path.
