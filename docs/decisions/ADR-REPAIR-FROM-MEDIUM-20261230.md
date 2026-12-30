# ADR-REPAIR-FROM-MEDIUM-20261230 — A computer with two damaged system copies may repair itself from an installation drive

**Status:** Accepted by the project owner on 30 December 2026, as a later step. Nothing of it is built.

**Decision:** When neither release slot of the internal disk is good, the loader may read the installed release from a connected installation drive and write it back into a damaged slot. It accepts exactly the installed version and nothing else. The second copy on the internal disk itself (issue #1845) is built first and does not depend on this decision.

## The new trust boundary

Today the product loader looks at another disk only when its own disk has no store (B03-SIGNED-UPDATES, section 4). This decision adds one exception: with a store of its own but no good release in it, the loader reads a manifest and an image from a foreign device before the start.

A foreign drive cannot bring in an older, a newer or a different system. What is added is exposure: the manifest reader and the USB code of the firmware handle data from someone who holds the computer.

## Conditions

1. Only when neither release slot verifies. An ordinary start never looks for a drive.
2. Sources in this order: the other slot, the inbox of the internal store, then the drive.
3. The release has role 1, both signatures and exactly the version at the floor. When the TPM record holds the digest of the confirmed release, that digest must match. It holds one only after the first confirmed update; before that, version and signatures decide.
4. The image is verified in memory and written from that same memory. The drive is not read a second time.
5. The order of a second copy: erase the manifest of the damaged slot, write the image, write the manifest, read back and verify.
6. No floor, TPM record or counter changes. Nothing is written to the drive.
7. A slot that cannot be read is unknown and is left alone.

## Limits

After an update, the original installation drive holds an older release and does not help. The recovery page has to say that the drive must hold the installed version.

## Before it is built

- A threat description of the code that reads the foreign drive, and an independent reading of that code.
- Tests with a drive that holds an older, a newer, a changed and an unsigned release, a drive that gives other data at a second read, one that is removed during the read, and a power cut at each write.

**Rollback:** Remove the search for a drive. The recovery system then starts as it does today when neither slot is good.
