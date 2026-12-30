# ADR-REPAIR-FROM-MEDIUM-20261230 — A computer with two damaged system copies may repair itself from an installation drive

**Status:** Accepted by the project owner on 30 December 2026, as a later step. Nothing of it is built.

**Decision:** When neither release slot of the internal disk is good and its inbox does not hold the installed release either, the loader may read the installed release from a connected installation drive and write it back into a damaged slot. It accepts exactly the installed version and nothing else. That is the last confirmed release; a release that was still on trial is never restored. The second copy on the internal disk itself (issue #1845) is built first and does not depend on this decision.

## The new trust boundary

Today the product loader looks at another disk only when its own disk has no store (B03-SIGNED-UPDATES, section 4). This decision adds one exception: with a store of its own but no good release in it, the loader reads a manifest and an image from a foreign device before the start.

Under the conditions below, a foreign drive cannot bring in an older, a newer or a different system, because the digest in the TPM names the one that is accepted. What is added is exposure: the manifest reader and the USB code of the firmware handle data from someone who holds the computer.

## Conditions

1. The loader looks for a drive only when neither release slot verifies and the inbox of the internal store does not hold the accepted release. An ordinary start never looks for a drive.
2. The inbox is therefore always tried before the drive, under conditions 3 to 7.
3. The TPM has proven its identity and its `FLOOR` record can be read. The release has role 1, both signatures, exactly the version at the floor and exactly the digest in that record. Without a proven TPM, a readable record or a recorded digest nothing is written. When the manifest of a damaged slot still verifies at that version, its digest must match too; otherwise nothing is written.
4. The image is verified in memory and written from that same memory. The drive is not read a second time.
5. The order of a second copy: erase the manifest of the damaged slot, write the image, write the manifest, each followed by a flush that the disk confirms, then read back and verify. Without that confirmation (issue #2270) the slot does not count as repaired.
6. No floor, TPM record or counter changes. Nothing is written to the drive.
7. A slot that cannot be read is unknown and is left alone.

## Limits

After an update, the original installation drive holds an older release and does not help. The recovery page has to say that the drive must hold the installed version.

## Before it is built

- Today `FLOOR` holds a digest only after the first confirmed update. The registration after an installation has to record it as well, before the first image that people install. Until then a computer without a confirmed update cannot use this repair.
- A threat description of the code that reads the foreign drive, and an independent reading of that code.
- Tests without a TPM, without a readable record and without a recorded digest: nothing is written.
- Tests with a drive that holds an older, a newer, a changed and an unsigned release, a drive that gives other data at a second read, one that is removed during the read, and a power cut at each write.

**Rollback:** Remove the search for a drive. The recovery system then starts as it does today when neither slot is good.
