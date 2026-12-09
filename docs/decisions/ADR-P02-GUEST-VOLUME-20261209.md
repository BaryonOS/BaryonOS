# ADR-P02-GUEST-VOLUME-20261209 — Guest volume grant for the sealed offline queue in the NAS probe

**Status:** proposed by Specialist P (P02-T3 slice 3). Items 1–3 and 5 fall
within the project owner's GO of 27 November 2026 for a "separate minimally
privileged encrypted local store for the offline guest queue" (#592). This ADR
becomes accepted after a Specialist B review of the permission boundary.
Item 4 contains one open owner question (category C); until it is answered,
item 4's restriction applies and no cross-boot restore is claimed. This ADR
changes no criterion score.

**Problem:** the offline guest queue (#628, #653) must survive a guest restart
in an encrypted local store. In the native NAS probe
(`kernel/src/m2/m3/nas.rs`) the guest holds no volume, block, entropy, launch
or network grant, and the `CLIENT_AUTHORITY` assertion and
`services/nas/native-probe/CONTRACT.md` state that. Any guest storage grant
therefore changes a recorded permission boundary and requires a decision
first. Specialist B answered the three design questions of slice 3 on #628
(comment 7226878017) and approved the host model only; this ADR records the
native boundary built on those answers.

**Decision:**

1. **Volume grant (the only new guest right).** The guest receives SEND to
   the existing volume service's second ingress and RECV on that ingress's
   reply channel. The volume service derives domain 1 from that ingress, so
   the guest reaches only volume domain 1 (8 objects, quota 40 chunks). The
   channel pair already exists in the manifest, created towards the
   administrator and closed at once; it is re-pointed to the guest. The
   administrator loses that dead binding, and no principal gains any other
   right.
   - The guest still holds no block, entropy, launch or network right and no
     handle to volume domain 0. The NAS holds no handle to domain 1.
   - `CLIENT_AUTHORITY` is split: the administrator and the screen keep the
     present "no functional grant" assertion unchanged. The guest's assertion
     becomes "entropy, block, launch and network refused on every handle;
     exactly one volume SEND whose endpoint object is the domain-1 ingress".
     A negative check proves that a guest request on that handle cannot reach
     a domain-0 object.
   - `CONTRACT.md` changes in the same pull request: the slot table gives the
     guest "SEND/RECV to volume domain 1 only", and the sentence "Give
     administrator/guest no NAS volume, block, entropy, launch or network
     grant" becomes "Give the administrator no volume grant; give the guest
     only the domain-1 volume pair; give neither a block, entropy, launch or
     network grant".
   - Fixture limitation, stated in the contract: domain 1 lives on the same
     disposable disk as the NAS volume, because the probe runs on one QEMU
     machine. It represents client-local storage. The NAS and the provider
     never read it; the disk oracle checks that domain 1 holds ciphertext
     only.
2. **Only ciphertext reaches the volume (B answer 1).** The guest seals the
   8,464-byte checkpoint with the existing B02 `SEAL_RECORD` in 128-byte
   records: 67 records (66 full, one of 16 bytes), about 11,144 sealed bytes.
   These are stored in one volume object (3 chunks of 4,096 bytes). An
   encrypted, authenticated manifest in a second object binds the full
   authorized context, checkpoint identity, schema, exact total length, chunk
   count and a commitment to the ordered checkpoint. The manifest is
   published only after the ciphertext commit is durable. The prior
   authoritative checkpoint is kept while publication is uncertain. Restore
   validates the whole checkpoint before returning queue state, and never
   replays an `Unknown` outcome. This follows the merged host model
   (`services/nas/native-client/src/host_store.rs`).
   - Volume bounds: two checkpoint generations plus staging must fit
     `QUOTA` (40). The volume overcommits its 64 physical chunks across two
     domains, so domain 0 can make domain 1 report `Full`. The guest treats
     `Quota` and `Full` as a backend failure, keeps the prior checkpoint and
     reports the queue as not saved. A native stage must show both bounds.
3. **Full identifiers (B answer 3).** The authenticated manifest carries the
   full 32-byte user, peer, namespace, volume, grant and grant-scope
   identities, the grant generation, and each full object identity and NAS
   revision (`host_store::Binding`). KEY1 `RecordContext` (16-byte volume,
   u8 domain, u64 object and revision) receives only locally allocated,
   collision-checked values mapped from that binding; the keyring domain is
   derived from the authorized ingress. No NAS identifier or physical slot is
   truncated or reinterpreted to form a local identity. Restore re-checks
   current authorization; a revoked or mismatched binding gives no queue
   access even when its ciphertext authenticates.
4. **Key custody (B answer 2).** A queue-only Key Service instance is added
   as its own probe process. The guest is its single manifest `app` PID and
   uses only `SEAL_RECORD`/`UNSEAL_RECORD` on that ingress. Under ADR-051 the
   administrative KEY1 SEND (EXPORT/RESTORE_PERSISTENT and the wrapping
   secret) goes only to a pinned user-side recovery principal. The NAS
   administrator, the NAS, the guest, the volume service and the transport
   receive neither. The probe has no such principal today, so until the owner
   answers the question below, the administrative SEND is created and closed
   at once, like the present dead volume pair. Consequence: key state does
   not survive a boot. A cold-boot stage must then refuse the stored
   checkpoint (unseal fails), keep it unchanged, and give no queue access. It
   may not claim a restore.
   - **Open owner question (B, #628):** may the TEST fixture add a separate
     manifest-pinned, user-side recovery principal whose administrative SEND
     is confined to the dedicated queue-only Key Service instance, with a
     synthetic TEST secret? A "yes" is recorded as an amendment to this item
     and unlocks the cross-boot restore stage. A "no" keeps item 4 as written.
5. **Order and evidence.** (a) This ADR plus the B review. (b) One pull
   request changes `nas.rs`, `CONTRACT.md` and the disk oracle together.
   The oracle check "objects 1..15 untouched" becomes "domain-0 objects 1..7
   untouched; domain-1 objects ciphertext only". The pull request carries
   negative tests for the guest authority and a B exact-head review.
   (c) An in-boot sealed round trip plus the cold-boot refusal stage, with
   source-bound QEMU evidence (raw exit 33). (d) Cross-boot restore only
   after item 4's question is answered with a "yes". Rollback freshness
   remains open until the independent B anchor; AEAD with a rewindable
   manifest does not provide it.

**Alternatives rejected:** guest block rights (too wide; the volume service
already isolates domains); NAS-hosted queue storage (the NAS must not hold
client queue state, and P01-T2 gives the NAS no decrypt authority);
plaintext in domain 1 (contrary to the owner GO); key export by the NAS
administrator (contrary to ADR-051 and the Local Privacy Contract).

**Security Floor:** no isolation, capability check, key isolation or
protection of unshared data is relaxed. The single new right is a scoped
volume ingress, checked by the kernel's endpoint objects and the volume
service's ingress-derived domain.

**Rollback:** revert the implementing pull request. The guest returns to
having no functional grant, the dead volume pair returns to the administrator,
and the domain-1 objects on the disposable image are discarded. No product
data or key leaves a disposable QEMU image.
