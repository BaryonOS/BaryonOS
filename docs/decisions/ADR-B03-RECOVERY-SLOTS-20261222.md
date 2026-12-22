# ADR-B03-RECOVERY-SLOTS-20261222 — Signed recovery role and store layout version 2

**Status:** accepted within ADR-B03-PRODUCT-TPM-20261217 (first part of its
slice P2); independent review in the pull request that adds this file. TEST
profiles only: no product profile, production key or real disk uses it.

**Context:**

- ADR-B03-PRODUCT-TPM-20261217 requires two recovery slots and a recovery image
  that verifies against the pinned anchors. The store had no place for them, so
  the product loader halted in every restricted case.
- A recovery image and a release image were signed as the same kind of object.
  A signed release that a health check had rejected could therefore have been
  copied into a recovery slot and started from there.
- A slot held 2 MiB. The desktop image is about 5.5 MiB, so the product could not
  be updated through this store.

**Decision:**

1. **Signed role.** Manifest field `target` is 1 for a release and 2 for a
   recovery image. It lies inside the bytes that both signatures cover. A
   release slot and the update inbox accept only role 1, a recovery slot only
   role 2; the other role is `REJECTED:FORMAT`. Signers, key lifecycle and
   signature checks are the same for both.
2. **Store layout version 2.** The header version becomes 2 and its table names
   six regions, in this order: slot A, slot B, inbox, recovery inbox, recovery
   slot 0, recovery slot 1. Each has 7 manifest sectors and 32768 image sectors
   (16 MiB). A copy of the header follows recovery slot 1. The store has 196652
   sectors (about 96 MiB). This replaces the slot size and storage cost recorded
   in ADR-049.
3. **No conversion.** The update service refuses a header of version 1. The loader
   treats it like any header it cannot use: it reports the header as rejected and
   tries slot A first. Slot A starts at the same sectors in both versions, so a
   version 1 store can still start a verified slot A. Only disposable TEST stores
   of version 1 exist.
4. **Only the loader writes recovery slots.** The block grant of the update
   service ends at the first recovery slot (`SERVICE_SECTORS`). The service can
   place a new recovery image in the recovery inbox; the loader verifies it and
   copies it when it raises the floor. The loader finds the store by sector 0, which
   the service may write, or else by the header copy, which it may not. The service
   or one damaged sector can therefore not make the recovery slots unreachable.
5. **Read on need.** The loader reads recovery slots only when no release slot may
   run. A damaged recovery slot cannot delay or stop an ordinary boot. The
   selected image is read and verified again immediately before handover.
6. **Lowest accepted version.** The recovery floor stays the maximum of the UEFI
   floor and a minimum compiled into the loader. The TEST loader uses 2.

7. **Policy and bindings belong in this store.** The TEST policy ingress reads
   the signed policy and the image bindings from files on the EFI partition,
   which no process of the system can write. In the product they get regions in
   this store, under the same split: the service writes a policy inbox, and only
   the loader writes the two policy slots behind the grant. A recovery image is
   checked against the signer table of the policy in force and needs no binding,
   because a new policy must not make the existing recovery image unusable. The
   regions are added together with their first reader and raise the header version
   again; as in item 3, nothing is converted.

**Not decided or built here:**

- The loader still writes nothing: installing a recovery image, raising the
  floor, Retire and the power cuts between those steps follow in the next part of
  P2. A retire that a power cut left unfinished is therefore not completed yet.
- The recovery environment. The TEST recovery image is the ordinary M1 test
  kernel under the recovery role; it proves the boot path and nothing about
  repair functions or restricted permissions.
- The place of this store on a real disk, which belongs to the installer.

**Consequences:** a device needs about 96 MiB for system images. Release tooling
must sign a recovery image of its own version with every release.

**Rollback:** revert the change. The version 1 update service refuses a version 2
header. The version 1 loader rejects that header too, but still starts a verified
slot A of at most 2 MiB. No user data is stored in this area.
