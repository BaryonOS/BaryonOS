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
   service ends before the first recovery slot (`SERVICE_SECTORS`). The service can
   place a new recovery image in the recovery inbox; the loader verifies it and
   copies it when it raises the floor. The loader finds the store by sector 0, which
   the service may write, or else by the header copy, which it may not. The service
   or one damaged sector can therefore not make the recovery slots unreachable.
5. **Read on need.** The loader reads recovery images only when no release slot may
   run, before a trial, before a raise of the UEFI floor, or when a manifest in a
   recovery slot is below the floor (a Retire that a power cut left unfinished).
   An ordinary boot reads only the two manifests, and a damaged recovery slot
   cannot stop it. The selected image is read and verified again immediately
   before handover.
6. **Lowest accepted version.** The recovery floor stays the maximum of the UEFI
   floor and a minimum compiled into the loader. The TEST loader uses 2.
   Amended on 31 December 2026, decided and not built: in the product the minimum of the
   policy in force counts as well (ADR-B03-PRODUCT-POLICY-20261231, item 1).

7. **Policy and bindings belong in this store.** The TEST policy ingress reads
   the signed policy and the image bindings from files on the EFI partition,
   which no process of the system can write. In the product they get regions in
   this store, under the same split: the service writes a policy inbox, and only
   the loader writes the two policy slots behind the grant. A recovery image is
   checked against the signer table of the policy in force and needs no binding,
   because a new policy must not make the existing recovery image unusable. The
   regions are added together with their first reader and raise the header version
   again; as in item 3, nothing is converted.
   Amended on 31 December 2026, decided and not built: the product uses no image
   bindings, for any role. ADR-B03-PRODUCT-POLICY-20261231 gives the rules instead and the
   places and records of the policy.

8. **Execution order in the loader.** The loader executes the plan of
   `trial::product_step` in the planned order and flushes every store write.
   - Install runs when the plan is held for want of a recovery image: verify the
     inbox image, write the image, then the manifest, read the slot back and
     verify it again, and make the plan again. It is tried once per boot.
   - Retire runs directly after F1 and, for an unfinished Retire, before the
     handover of any class. A failed erase is reported and tried again at the next
     boot; the slot is below the floor and is never selected.
   - After its TPM writes the loader compares all update indices with the planned
     contents in a new proven session. A refused or different write makes the TPM
     a `FAULT` for the rest of that boot, so only the slot at the floor may run.
   - A failed write of the UEFI floor stops with `BOOT:FAIL:UEFI_FLOOR_WRITE`.

9. **A held trial start abandons nothing** (24 December 2026, #1617). When the held
   candidate replaced the image of a pending trial, that trial stays pending. The
   floor never drops, and the trial record and its confirmation are bound to one
   image by version and digest. Only that image can continue the trial, and the
   attempts already made keep counting. Another image of the same version cannot:
   the trial is then recorded as abandoned. Recording the abandonment during the held
   start would write without the recovery image that the hold waits for. Test:
   `a_held_trial_start_abandons_nothing` in
   `crates/update-core/tests/trial_product.rs`.

10. **The loader restores a missing recovery image** (amendment of 30 December 2026,
    Builder workstream, [#2276](https://github.com/BaryonOS/BaryonOS/pull/2276#issuecomment-8232620097);
    built on 31 December 2026 in the TEST loader, tried in QEMU only). A disk that confirmed a write and lost it, or a slot that
    became unreadable later, leaves a computer without recovery until its next update,
    while a signed copy is still in the recovery inbox. The loader then installs that
    copy. Writing, reading back and verifying are those of item 8; the choice of the slot
    is stricter:
    - only a role-2 image from the recovery inbox, with a version at or above the
      recovery floor of item 6, verified as at an update. The manifest of the inbox is
      judged before its image is read;
    - only into a slot that was read and holds no valid image at or above that floor. A
      slot that cannot be read is unknown, not empty, and is left alone;
    - one flush has to succeed before the first write. The copy counts only after a flush
      that succeeded after the writes and a new reading of the whole slot;
    - only with an existing UEFI floor and a Verified TPM; not during a first
      registration, a start of a trial, a held trial or an unfinished raise of the floor,
      which have their own rule. The record of a trial may still be open when this start
      cannot read its image; the restore does not touch it, and the trial goes on later;
    - at an ordinary start when neither recovery manifest is valid; and when recovery is
      needed and no slot qualifies.

    The restore writes no TPM record and no floor. A failure is reported and leaves the
    choice of the release as it was: an ordinary start continues. It checks the same
    signature, role and floor as an update, so it gives nobody a new right.

    Two known limits. A disk that confirms the writes and loses them again gets the same
    16 MiB at each start; that is accepted, because the loader has no trusted place to
    count. A start that finds no image reports it; a disk that kept the manifest and lost
    the image shows that only to a start that reads the image. When both slots cannot be read and no release
    can start, nothing is written and the computer stops, although the inbox may hold a
    good copy.

    Required tests: a cut after each write, a refused flush before and after the writes,
    an unreadable slot, an inbox below the recovery floor, a wrong role, and no write at
    all when one slot is valid.

    As built: the old manifest of the slot goes first, so that half an image never lies
    under a manifest that looks whole. A start that still has to write another record
    does only that, and the next start restores. A slot that cannot keep the image is
    cleared, and the other one gets its turn in the same start, once, unless it cannot be
    read. `BOOT:RECOVERY:<slot>:ERASE_FAILED` says that the clearing failed. An old image below the floor, whose
    Retire never ran, may be overwritten. The trial record of an image that got lost
    stays open and does not block the restore. The log says
    `BOOT:RECOVERY:<slot>:RESTORED` or `BOOT:RECOVERY:NOT_RESTORED:<reason>`. A computer
    that never had a recovery image reports `NOT_RESTORED:EMPTY` at every ordinary start.

11. **A flush that the firmware only reports** (amendment of 30 December 2026,
    [#2285](https://github.com/BaryonOS/BaryonOS/issues/2285); decided, not built).
    EDK2 returns success for a flush on SATA and SCSI without sending it. Before the
    product supports such a disk:
    - the kernel sends one flush through its own driver after each start, and writes
      `CONFIRM` only when the disk confirmed it. That flush also covers what the loader
      wrote before in the same start;
    - the loader does not raise the floor in a start in which it wrote a recovery slot.
      The raise waits for the next start, after a flush of the kernel. Otherwise no real
      flush lies between the new copy, the higher floor and the erasure of the old copy.

    Until then installation on such a disk stays refused. The first registration has no
    kernel before it; item 10 covers a recovery image that is lost there.

**Not decided or built here:**

- The recovery environment. The TEST recovery image is the ordinary M1 test
  kernel under the recovery role; it proves the boot path and nothing about
  repair functions or restricted permissions.
- The place of this store on a real disk, which belongs to the installer.

**Consequences:** a device needs about 96 MiB for system images. Release tooling
must sign a recovery image of its own version with every release.

**Rollback:** revert the change. The version 1 update service refuses a version 2
header. The version 1 loader rejects that header too, but still starts a verified
slot A of at most 2 MiB. No user data is stored in this area.

## Amendment of 24 December 2026: store layout version 3

Source: Builder's answer on
[issue #1755](https://github.com/BaryonOS/BaryonOS/issues/1755#issuecomment-8028175208).
It replaces the version, the sector counts and the size in item 2. The six
regions, their order, the image size and the header copy stay as decided.

- The header version is 3 and the magic is `BOSSLOT1` instead of `NOSSLOT1`.
- Each header has 8 sectors instead of 1; only the first has content.
- Each manifest has 8 sectors instead of 7; the first 7 have content. An image
  keeps 32768 sectors.
- The store has 196672 sectors instead of 196652, still about 96 MiB.

**Reason.** Many disks report sectors of 512 bytes and write 4096 bytes at a
time. In version 2 the first header shared such a block with the first manifest,
and each slot shared one with the next. A power cut during a write to one could
then damage the other. This follows from the layout; it was not observed. In
version 3 every region starts and ends on 4096 bytes, counted from the start of
the store. That protects the neighbours on a disk that our installer made, where
the store starts on 4096 bytes. The loader also accepts a store from sector 34 on,
and there it does not hold. No power cut was tried on a disk with blocks of 4096 bytes.

**Unused bytes.** In the store of an installed disk, sectors 1 to 7 of a header and
bytes 3500 to 4095 of a manifest are neither signed nor checked, and nothing interprets
them. On the installation medium the signed copy covers both headers and both inboxes in
full.

**No conversion.** A store with the older magic is no store: the loader does not
find it, and there is no separate message for it. The layout changes before
the first image that people install.

**Rollback:** revert the change and make the store again. A version 2 loader does
not find a version 3 store. The installer does not recognise a version 2 disk either:
it must be erased with another tool first.

## Amendment of 31 December 2026: store layout version 4

Source: decision D1 of the Builder on
[issue #1832](https://github.com/BaryonOS/BaryonOS/issues/1832#issuecomment-8232662055) and the
[answer of the owner of the loader](https://github.com/BaryonOS/BaryonOS/issues/1832#issuecomment-8234860763).
It replaces the version and the sector counts of version 3.

- One block of 8 sectors follows the recovery inbox: the request for one recovery start.
  Only its first sector has content. The table of the header does not name it, because the
  header version fixes its place.
- The write grant of the update service still ends at sector 131111, before that block, because
  the kernel will write the request
  ([decision](https://github.com/BaryonOS/BaryonOS/issues/1832#issuecomment-8245122206)). The
  recovery slots and the header copy move by 8 sectors, and the store has 196680 sectors.
- Item 5 gets one more case: with a request in the block, the loader reads the recovery
  images also in a start that would otherwise be ordinary.
- Item 7 holds: the block comes together with its first reader, the loader. The kernel call
  that writes it comes with the recovery profile that can use such a start. Until then only
  the tests write it.

The bytes, the conditions and the messages are in B03-SIGNED-UPDATES.md, section 3.

**No conversion**, as in item 3. No release with an older store was published.

**Rollback:** revert the change. A store of version 4 is then refused like every other version.

## Amendment of 31 December 2026: store layout version 5

[ADR-KEPT-DISK-FORMAT-20261231](ADR-KEPT-DISK-FORMAT-20261231.md) adds a policy inbox, a confirmation block and two
policy places, gives each image 64 MiB and each manifest 16 sectors, and changes the magic. It replaces the
numbers of version 4 once it is built. Those places come before their first reader, as an exception to item 7.
