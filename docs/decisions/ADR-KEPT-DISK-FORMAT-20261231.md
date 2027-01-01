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
loader files of one fixed size, and the first block behind the store holds the accepted licence. An image may have
64 MiB instead of 16. The update store therefore grows from 97 to 385 MiB and the data partition starts
later. All numbers are little-endian and all sectors have 512 bytes.

## 1. The update store, version 5

The magic becomes `BOSSLOT2` and the version 5. From now on every other division of the store gets another
magic. A loader looks for its own magic only. A loader that took the store of another version would write
its recovery slots and requests in the wrong places.

| Sectors | Content | Written by |
|---|---|---|
| 0–7 | header | installer, update service |
| 8–131095 | slot A: manifest 8–23, image 24–131095 | installer, update service |
| 131096–262183 | slot B: manifest 131096–131111, image 131112–262183 | update service |
| 262184–393271 | inbox: manifest 262184–262199, image 262200–393271 | update service; the installer writes its token here and the loader erases it |
| 393272–524359 | recovery inbox: manifest 393272–393287, image 393288–524359 | installer, update service |
| **524360–524423** | **policy inbox** | update service |
| 524424–524431 | request for a recovery start | kernel; the loader erases it |
| **524432–524439** | **confirmation of a trial without the TPM** | kernel only |
| **524440–524503** | **policy place 0** | loader; the installer once |
| **524504–524567** | **policy place 1** | loader |
| 524568–655655 | recovery slot 0: manifest 524568–524583, image 524584–655655 | loader |
| 655656–786743 | recovery slot 1: manifest 655656–655671, image 655672–786743 | loader |
| 786744–786751 | second header | installer |

New places are bold. The store has 786,752 sectors. In the partition of 788,480 sectors, 786,752 to 786,759 are
for the accepted licence (item 4), and 786,760 to 788,479 stay zero and are reserved; no release writes them.
When the installer uses a whole disk, the partition starts at sector 133,120, as before, and the data partition
at sector 921,600 (450 MiB). These two numbers are a choice of the installer and no part of the format: see item 9.

- The grant of the update service ends at sector 524,424. It covers the policy inbox and nothing behind it.
- Each range starts and ends on 4,096 bytes.
- The header table keeps its six entries. The version fixes the new places.

**An image has at most 131,072 sectors (64 MiB).** The data partition starts directly behind the store, so this
can never grow on a disk that is kept, and a computer whose slot is too small would get no security updates.
The signed desktop with sign-in had 10,494,456 bytes on 31 December 2026 (TEST profile, measured by the
independent reader), 63 % of the 16 MiB of today. Sealing of documents, security keys, drivers with their
firmware, speech and larger language files still come. 64 MiB is six times the present image and takes
385 MiB of the disk. Models for local AI and other large optional parts do not belong in the image.

- The loader of today has a second limit: it loads an image into a fixed range of 16 MiB in memory, and the
  segments of the present image span about 14.1 MB. That is no part of the disk format. The limits of the
  place and of the loader become two constants. Loader and update service refuse an image above the limit of
  the loader before anything is written. A release above it comes only after a new loader (#2418).
  Amended by ADR-KERNEL-RANGE-20261231: the limit of the loader is an image file of 32 MiB, and its
  segments fit in 32 MiB less one page. A loader on a kept disk holds these two numbers.
- The smallest disk is the start of the data partition, 64 MiB of data and the second partition table:
  about 515 MiB.

**A manifest has 16 sectors (8,192 bytes).** The present format uses 3,500 bytes. A manifest with ML-DSA-87 has
at least 4,775 and would not fit in the 8 sectors of today. A longer manifest gets a format of its own.

**A policy place** has 64 sectors: one policy envelope and then zeros. The largest envelope, with 14 keys, has
31,741 of the 32,768 bytes. A writer writes all 64 sectors. An empty place is zero. On a registered computer
without a policy record that is `ANCHOR_LOST`, never "no policy yet".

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
| 10–11 | number of keys, 1 to 14 |
| 12–15 | length of the body |
| 16–31 | `BARYON-X86_64-01`; another processor family gets another name |
| 32–39 | **root number**, from 1 |
| 40–47 | version of the policy, from 1 |
| 48–55 | lowest accepted version of an image, from 1 |
| 56–87 | identifier of the root, as in `root_identifier` |
| 88–255 | reserved for rules for each line of versions; must be zero |
| from 256 | the keys, 2,008 bytes each |

An entry of a key keeps the bytes and the checks of the present TEST format in
`crates/update-core/src/policy_envelope.rs`, with one check more: **the version ranges of two keys that are not
revoked do not overlap**. The loader and the signing tool both refuse such a policy. The policy in force then
stays. A revoked key may keep any range, because it signs nothing. The digest of its predecessor is gone: the product accepts any
newer policy (item 5 of ADR-B03-PRODUCT-POLICY-20261231). A loader compares revoked keys with the policy in
force only, and a computer may miss policies in between. So whoever signs has a duty: **no later policy drops
a revocation**, and the signing tool refuses it. The TEST format keeps its own magic, and each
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
- The length of that signature is not known before. The build fills for the length that it measured and has
  the file signed again until the result has exactly 4 MiB. A signed file of another length is not released,
  and nothing is put behind the signature: firmware may refuse that or calculate another hash.
- Each file lies in one piece and starts on 4,096 bytes of the disk. So replacing it changes no table and no
  directory, and a cut harms no other file.
- The check of a medium refuses one that differs from this.
- **This partition is ours alone.** The loader replaces files by their sectors. That is safe only when no other
  system moves, checks or fills this partition.
- **The boot entry of the second file is made by the loader**, when it first replaces a loader and before it
  uses `BootNext`. An installation on a whole disk changes nothing in the firmware for it. This replaces "exist from the
  start" in ADR-LOADER-REPLACEMENT-20261231 for the entry, not for the file.

Signed role 5 is reserved for a loader. Its manifest is in the inbox. The manifest with the second signature
and the file go into the image of the inbox; their order is decided with the code and needs no place of its
own.

## 4. The accepted licence

The first sector behind the store, in the same partition: sector 786,752 of the partition in this version. The
other seven sectors of the block are zero.

| Bytes | Content |
|---|---|
| 0–15 | `BARYON-LICENCE-1` |
| 16–31 | version of the text, filled with zero bytes |
| 32–63 | SHA-256 of the text |
| 64–511 | zero |

An earlier version of this record used sector 40 of the disk, in front of the first partition. That space belongs
to no partition. On a disk with another system it is not ours, and another partition may start there. The sectors
34 to 2047 of a disk that we install as a whole stay zero.

Conditions 2 to 5 of the [decision on #1255](https://github.com/BaryonOS/BaryonOS/issues/1255#issuecomment-8254023486)
apply to this place. Condition 1 stays too: on a complete installation that never started, a record with the right
mark may have any version and hash. Of condition 6 the tests stay, and the change of the alignment is not needed.
Loader and kernel never read this block, and no grant of the update service covers it.

## 5. What the installer copies

- The policy inbox of the medium goes to policy place 0. The policy inbox, policy place 1 and the
  confirmation of the installed disk are zero.
- A medium has the same store. How the loader copies it into memory is no part of the format. Whole places
  would take 393,328 sectors, 192 MiB in one piece instead of 96. So the change that builds the new sizes also
  reads each image by the length in its manifest, after checking that length against the place, with a test on
  a computer with little memory. The signature of the medium covers everything that it read,
  the policy too.
- The bytes behind an image are zero on the installed disk. On a disk that the complete reading just found
  empty in the same run, the installer need not write those zeros. After a stop, in a repeated installation or
  when the identity of the disk changed, it writes them all. It reads them back like the rest.
- Until #1344 is built, the policy inbox of a medium is zero and so is place 0. After that, a medium without
  a policy is refused.

## 6. An older disk, such as that of a trial

Nothing is converted, and nothing is changed without a new installation.

| What meets | Result |
|---|---|
| A new medium and a disk with an older system, also one that never ran or was interrupted | The installer refuses, as today for a disk that is not empty, and writes nothing. A trial that ran is ended with its own medium. The disk is erased with another tool, and then it is installed |
| An older medium and a new disk, also one that never ran or was interrupted | The same: refused, nothing is written. Its table and the places of its token differ |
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

This layout is needed for that, and is not enough. This list is about the loader only. The other conditions
stay where they are: documents are sealed (#2292), the cost of guessing a password (#2401), the class of the TPM
(#2399), and the conditions of ADR-TRIAL-INSTALLATION-20261231 for a release. The loader also contains:

- the policy of ADR-B03-PRODUCT-POLICY-20261231. A registration without a policy record counts as
  `ANCHOR_LOST` for a later loader;
- both parts of ADR-LOADER-REPLACEMENT-20261231. A loader that cannot replace itself stays until the next
  installation, and a second installation on a registered computer is refused today
  ([#2403](https://github.com/BaryonOS/BaryonOS/issues/2403)).

Every installation before that is a trial, and says so.

## 9. Later: dual boot

The standard is Baryon OS alone on the disk. The project owner also requires dual boot for a person who asks for it:
that person keeps the present system and chooses at the start
([#2460](https://github.com/BaryonOS/BaryonOS/issues/2460)). It is not built, and it comes after the first installation on a
whole disk: first with a disk for each system, then in free space on one disk. This format must not stand in its way, so:

1. **The format is what is inside the three partitions**, and their types. The place of a partition on the disk, their
   order, the numbers in the table, and space or other partitions between them have no meaning. Loader, kernel
   and update service take a place from the table only, never from a number of item 1.
2. Each of the three partitions starts and ends on 1 MiB, on every disk.
3. Baryon OS keeps nothing outside its own three partitions, except the partition table and what the firmware and the TPM hold.
4. **It always has an EFI partition of its own**, also when the disk has one already. UEFI 2.11, section 13.3.3, sets no
   limit to their number. It never writes to that of another system.
   - Its type is the general one, so the type does not tell which is ours. Ours is on the disk of our store and holds
     both loader files of item 3 at their paths with their exact size. With none or several of these there is no
     replacement and no removal. A loader replaces files only in the partition that the firmware started it from.
   - "Ours alone" is an agreement and no protection: another system can repair the partition or write to it. Just before
     a replacement the loader therefore checks again that each file has its size, lies in one piece, starts on 4,096
     bytes and lies wholly inside this partition. If one fails, it writes nothing and says so.
5. Beside another system the standard path does not have to lead to Baryon OS. That installation therefore needs a
   boot entry from the start. This changes the firmware and no byte on the disk. The same holds for two disks.
6. A computer has one Baryon OS. The names in the firmware and the TPM are the same for each installation, and
   a second one is refused (#2403).
7. **The choice at the start is a page of our loader, only for a person who chose dual boot.** A variable in the firmware says
   so; an ordinary installation has none and shows no page. For the other system it sets `BootNext` to the entry of that
   system and restarts. It never starts the loader of another system itself, because the TPM has then already measured
   ours. It keeps nothing on the disk, and it offers no other system while a loader is on trial.

What another system on the computer can do, and what must be settled first, is in the issue.

## Order of the work

1. The store, the EFI partition and the two messages of item 6: one change, by the thread for the kernel,
   after its open changes and after the image of the first trial. The new places stay zero. This is an
   exception to item 7 of ADR-B03-RECOVERY-SLOTS-20261222, which lets a place come together with its first
   reader.
2. The licence behind the store: a change of its own, by the thread for the issues. It may come before or after
   the first. Its place follows from the size of the store and not from a number of its own, so it moves with the store.
3. The policy (#1344), then parts B and A of #2418, in that order. They fill the places and change none.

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
- A disk with other partitions before, between and behind ours, and ours in another order in the table: it starts,
  saves, and installs an update. The hash of every other partition stays the same. This test belongs to the
  first change, because it shows that no code uses a fixed place.
- With the code of #1344: two keys whose ranges share one version, both valid and with one of them revoked;
  each field of the policy and the record with a wrong value, a reserved byte that is
  not zero, and bytes behind the envelope.

## Limits

Made by reading; the length of the loader and of the desktop image were each measured from one local build.
Nothing was tried. The writes of an installation and the size of a medium grow with the store. A physical
disk needs its own approval of the project owner.

**Rollback:** before the first installation that is kept: revert the change and install again. After it, a
place may stay unused but never gets another meaning.
