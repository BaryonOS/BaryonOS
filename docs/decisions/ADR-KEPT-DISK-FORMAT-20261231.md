# ADR-KEPT-DISK-FORMAT-20261231 — One change of the disk before the first installation that is kept

**Status:** Proposed, 31 December 2026, by the Builder role. Nothing here is built. An independent AI
reading comes before it lands. Sources: [#1344](https://github.com/BaryonOS/BaryonOS/issues/1344),
[#2418](https://github.com/BaryonOS/BaryonOS/issues/2418) and
[#1255](https://github.com/BaryonOS/BaryonOS/issues/1255#issuecomment-8254023486).

## Context

ADR-B03-PRODUCT-POLICY-20261231 and ADR-LOADER-REPLACEMENT-20261231 need places on the disk, and an
installed disk is never converted. The installer also has to keep which licence was accepted. This record
gives the exact places and bytes, so that one change adds them all.

**Decision:** The update store gets layout version 5 with the sectors below, the EFI partition gets two
loader files of one fixed size, and sector 40 of the disk holds the accepted licence. The partitions keep
their place and size. All numbers are little-endian and all sectors have 512 bytes.

## 1. The update store, version 5

The magic becomes `BOSSLOT2` and the version 5. From now on every other division of the store gets another
magic. A loader looks for its own magic only. A loader that took the store of another version would write
its recovery slots and requests in the wrong places.

| Sectors | Content | Written by |
|---|---|---|
| 0–7 | header | installer, update service |
| 8–32783 | slot A: manifest 8–15, image 16–32783 | installer, update service |
| 32784–65559 | slot B: manifest 32784–32791, image 32792–65559 | update service |
| 65560–98335 | inbox: manifest 65560–65567, image 65568–98335 | update service; the installer writes its token here and the loader erases it |
| 98336–131111 | recovery inbox: manifest 98336–98343, image 98344–131111 | installer, update service |
| **131112–131175** | **policy inbox** | update service |
| 131176–131183 | request for a recovery start | kernel; the loader erases it |
| **131184–131191** | **confirmation of a trial without the TPM** | kernel only |
| **131192–131255** | **policy place 0** | loader; the installer once |
| **131256–131319** | **policy place 1** | loader |
| 131320–164095 | recovery slot 0: manifest 131320–131327, image 131328–164095 | loader |
| 164096–196871 | recovery slot 1: manifest 164096–164103, image 164104–196871 | loader |
| 196872–196879 | second header | installer |

New places are bold. The store has 196,880 sectors. In the partition of 198,656 sectors, 196,880 to 198,655
stay zero and are reserved; no release writes them.

- The grant of the update service ends at sector 131,176. It covers the policy inbox and nothing behind it.
- The sectors before 131,112 do not move. The token of the installation therefore keeps its place, and the
  installer still recognises a complete installation of an older version that never ran.
- Each range starts and ends on 4,096 bytes.
- The header table keeps its six entries. The version fixes the new places.

**A policy place** has 64 sectors: one policy envelope and then zeros. This leaves room for 14 keys, and
version 1 of the format holds at most eight. An empty place is zero. A writer writes all 64 sectors.

**The confirmation** is in the first sector of its block. The rest is zero, and an empty block is zero.

| Bytes | Content |
|---|---|
| 0–7 | `BOSTCF01` |
| 8–11 | what is confirmed: 1 a release, 2 a loader |
| 12–15 | zero |
| 16–23 | version, or the number of the loader |
| 24–55 | SHA-256 of the image, as in its manifest |
| 56–63 | number of the trial, from the trial record |
| 64–95 | SHA-256 of bytes 0–63 |

The last field finds a torn write and proves no origin. Another value anywhere is no confirmation.

## 2. The policy and its two records

**The envelope of the product** is the body, signed as a whole by both root keys, followed by the Ed25519
signature (64 bytes) and the ML-DSA-65 signature (3,309 bytes).

| Bytes of the body | Content |
|---|---|
| 0–7 | `BOSPOL01` |
| 8–9 | format, 1 |
| 10–11 | number of keys, 1 to 8 |
| 12–15 | length of the body |
| 16–31 | `BARYON-X86_64-01`; another processor family gets another name |
| 32–39 | **root number**, from 1 |
| 40–47 | version of the policy, from 1 |
| 48–55 | lowest accepted version of an image, from 1 |
| 56–87 | identifier of the root, as in `root_identifier` |
| 88–255 | reserved for rules for each line of versions; must be zero |
| from 256 | the keys, 2,008 bytes each |

An entry of a key keeps the bytes and the checks of the present TEST format in
`crates/update-core/src/policy_envelope.rs`. The digest of its predecessor is gone: the product accepts any
newer policy (item 5 of ADR-B03-PRODUCT-POLICY-20261231). The TEST format keeps its own magic, and each
loader reads one of the two.

**The record** has 64 bytes and is the same in the UEFI variable and in the TPM.

| Bytes | Content |
|---|---|
| 0–7 | `BOSPLR01` |
| 8–15 | root number |
| 16–23 | version of the policy |
| 24–55 | SHA-256 of the body |
| 56–63 | zero |

- The variable is `BaryonOsPolicy`, with the vendor GUID and the attributes of the version floor.
- The TPM index is `0x0100B306`, with the attributes, the policy and the size of `FLOOR`. The registration
  defines it with the other update indices.
- The medium tries it like the others, at `0x0100B32D`, so a TPM without room for it is refused before the
  disk is changed.
- `registration.rs` counts it as an index of the update and not as one of an account.

## 3. The EFI partition

- `\EFI\BOOT\BOOTX64.EFI` and `\EFI\BARYON\BOOTX64.EFI` both exist from the installation on. They start
  with the same content.
- Each has exactly 4,194,304 bytes (4 MiB). The test loader of today has 420,352. The build fills it with
  zeros **before** the Secure Boot signature, so that the signed file has this length and the signature
  covers the filling.
- Each file lies in one piece and starts on 4,096 bytes of the disk. So replacing it changes no table and no
  directory, and a cut harms no other file.
- The check of a medium refuses one that differs from this.
- **The boot entry of the second file is made by the loader**, when it first replaces a loader and before it
  uses `BootNext`. The installation changes nothing in the firmware for it. This replaces "exist from the
  start" in ADR-LOADER-REPLACEMENT-20261231 for the entry, not for the file.

Signed role 5 is reserved for a loader. Its manifest is in the inbox. The manifest with the second signature
and the file go into the image of the inbox; their order is decided with the code and needs no place of its
own.

## 4. Sector 40: the accepted licence

| Bytes | Content |
|---|---|
| 0–15 | `BARYON-LICENCE-1` |
| 16–31 | version of the text, filled with zero bytes |
| 32–63 | SHA-256 of the text |
| 64–511 | zero |

Sectors 34 to 39 and 41 to 2047 stay zero. The six conditions of the
[decision on #1255](https://github.com/BaryonOS/BaryonOS/issues/1255#issuecomment-8254023486) apply. Loader and
kernel never read this sector.

## 5. What the installer copies

- The policy inbox of the medium goes to policy place 0. The policy inbox, policy place 1 and the
  confirmation of the installed disk are zero.
- What the loader reads of a medium grows from 196,640 to 196,704 sectors. The signature of the medium covers
  the policy too.
- Two parts of the medium are read from other places than before: the second header is at 196,872.
- Until #1344 is built, the policy inbox of a medium is zero and so is place 0. After that, a medium without
  a policy is refused.

## 6. An older disk, such as that of a trial

Nothing is converted, and nothing is changed without a new installation.

| What meets | Result |
|---|---|
| A new medium and a disk whose older system has run | The installer refuses, as today: the drive is not empty and nothing is written to it. The trial is ended with its own medium, the disk is erased with another tool, and then it is installed |
| A new medium and a complete older installation that never ran | Installed again, as today. The old copy is erased first |
| A new medium and an older installation that was interrupted | Refused as not empty; erase the disk first |
| A new loader and an older store on its own disk | It stops before any write to the disk, the firmware or the TPM. The screen says that another version installed this disk, that nothing was changed, and that a new installation is needed |
| An older loader and a new store | It finds no store and stops. It writes nothing |

The new loader recognises the older store by `BOSSLOT1` in the first sector of the store partition. It reads
nothing else of it.

## 7. What is not part of this change

- **More than eight documents (#1658, step 2).** The numbers 40 to 47 are ordinary records of the volume. They
  change no format, and no release writes a document above number 7. Their amendment lands before the first
  code that does.
- **The keys and later accounts.** Blocks 480 to 511 and 517 to 895 and objects 9 to 15, 22 and 23 of the
  volume are already reserved on `main` (ADR-VOLUME-PARTITION-20261227). No byte changes.
- **The trial record and the lowest loader number** of ADR-LOADER-REPLACEMENT-20261231. They are firmware
  variables. They come with their code and need no place on the disk.
- **Settings and language.** They have versions of their own in the volume.

## 8. When a disk may be kept

This layout is needed for that, and is not enough. A disk is kept only when its loader also contains:

- the policy of ADR-B03-PRODUCT-POLICY-20261231. A registration without a policy record counts as
  `ANCHOR_LOST` for a later loader;
- both parts of ADR-LOADER-REPLACEMENT-20261231. A loader that cannot replace itself stays until the next
  installation, and a second installation on a registered computer is refused today
  ([#2403](https://github.com/BaryonOS/BaryonOS/issues/2403)).

Every installation before that is a trial, and says so.

## Order of the work

1. The store, the EFI partition and the two messages of item 6: one change, by the thread for the kernel,
   after its open changes and after the image of the first trial. The new places stay zero. This is an
   exception to item 7 of ADR-B03-RECOVERY-SLOTS-20261222, which lets a place come together with its first
   reader.
2. The licence in sector 40: a change of its own, by the thread for the issues. It may come before or after
   the first.
3. The policy (#1344), then parts A and B of #2418. They fill the places and change none.

After the first installation that is kept, none of these places or bytes changes.

## Required tests

- The numbers of items 1 and 5 as literal values in the format crate, the installer, the kernel, the loader
  and the host tools. The build fails when two of them differ.
- One reference disk, made from fixed input with the real sizes. Its SHA-256 is in the test, so a change of
  any byte outside the data partition fails.
- The update service writes the last sector of the policy inbox and is refused at the next one.
- Power cuts at each write of the installation, with the new places.
- Each row of item 6, with the hash of the disk before and after. For the loader also the firmware variables
  and the TPM.
- A medium whose loader files differ in content or length, lie in pieces or start elsewhere: refused.
- The start of both loader files, each by itself, with Secure Boot on.
- With the code of #1344: each field of the policy and the record with a wrong value, a reserved byte that is
  not zero, and bytes behind the envelope.

## Limits

Made by reading; the length of the loader was measured from one local build. Nothing was tried. A physical
disk needs its own approval of the project owner.

**Rollback:** before the first installation that is kept: revert the change and install again. After it, a
place may stay unused but never gets another meaning.
