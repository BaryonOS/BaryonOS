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
2. **Objects and quota.** Domain 2 holds at least three objects: the current
   seal object, the pending re-seal object and the recovery record. B's
   recovery ADR fixes the exact count. Domain 2 gets its **own small quota**
   (one chunk per object unless B's ADR needs more). It does not use the shared
   `QUOTA = 40`: with three domains at 40 chunks, `GUARANTEED_FREE =
   CHUNKS - (DOMAINS - 1) * QUOTA` becomes negative and the compile-time
   assertion in `services/volume/src/archive.rs` fails. Its chunks are
   reserved at format time so that a full domain 0 or 1 cannot make a re-seal
   fail with `Full`.
3. **Power-loss-safe transition.** The re-seal writes the pending object with
   the existing COMMIT barrier first. Only after B's protocol has verified it
   does the pending object become current. A crash at any point leaves
   either the old current object or a verified pending one; it never leaves
   neither. The volume provides the atomic commit; B's ADR defines when a
   pending object may be promoted.
4. **Access.**
   - Read before UNLOCK: the T5f-1 service-enforced domain limit widens from
     domain 1 to domains 1 and 2. The kernel grant stays one read-only grant
     over the whole volume; nothing becomes writable.
   - Write: only init's enrolment and re-seal path, after T5f-2. Init reaches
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
6. **Profiles.** The layout applies only in the keystate window-session
   profile (`native-window-session-keystate`) until B accepts it. Default
   profiles and hosted gates stay unchanged.

## Negative cases (to implement with the code, host first, then QEMU/swtpm)

| Case | Expected |
|---|---|
| App, guest or NAS ingress names domain 2 | `Access`, no state change, counted |
| Write to domain 2 before T5f-2 | refused (read-only grant) |
| Domain 0 full, then re-seal commit to domain 2 | succeeds (reserved chunks) |
| Power loss between the pending commit and the promotion | old current object stays valid, and the pending object is re-verified on boot |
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
