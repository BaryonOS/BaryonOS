# ADR-PASSWORD-DERIVATION-20261231 — Guessing a password costs memory

**Status:** Accepted, 31 December 2026, by the Builder role
([#2401](https://github.com/BaryonOS/BaryonOS/issues/2401#issuecomment-8256388409)). The kernel part
(1 to 4) is built and ran in a virtual machine. The derivation itself (5 to 8) is not built yet; it is
required before the first image in which people keep their own data.

## Context

The TPM limits the number of wrong passwords. Somebody who gets the sealed key out of the TPM, or who
breaks the elliptic curve that protected it, no longer meets that limit and can try passwords on other
computers. Today each of those tries is one fast hash.

**Decision:** The sign-in service (AUTH) first derives a key from the password with Argon2id, in 64 MiB of
memory. Those 64 MiB are one fixed block that only this service can have.

## The block

1. **Place.** The kernel chooses it once, before the first process: the lowest range that is aligned to
   2 MiB, above 256 MiB, inside one range of ordinary write-back memory of the firmware map, and outside
   everything that is retained. `kernel_core::derivation::place` decides this. The installer has to use the
   same function before its first write.
2. **A kind of its own.** It never enters the frame pool and does not count in the quota of a process.
   The kernel keeps no mapping of it and accepts no pointer into it, and no driver gets its address. A build
   that combines it with the weight pool of the local AI, which starts at the same address, stops until that
   pool treats the block as retained.
3. **One owner.** Only the process in the slot of AUTH gets it, at `0x68000000`, writable and never
   executable, with 2 MiB of unmapped addresses before and after it. There is no call to ask for it and
   no size to choose. The audit of the address spaces checks the exact entries of AUTH and that every other
   process has nothing there. The mapping uses 32 entries of 2 MiB, the only large ones in the kernel.
4. **Wiping.** AUTH has to wipe the block after each use. The kernel does not rely on it. It wipes the
   whole block before the first AUTH, and after the end of an AUTH, when the mapping is gone on every
   processor, 1 MiB at each tick. A new AUTH starts only after that, about 0.7 seconds later. Without an
   end of AUTH the kernel wipes nothing: a power-off or reset leaves in memory what AUTH did not wipe
   itself, until the next start of this system.

The general pool was no source: 16,384 pages are a quarter of what all apps share, and could be missing at
the moment that a person signs in.

## The derivation

5. Argon2id version 0x13, 64 MiB, 3 passes, one lane, 32 bytes, as constants in the code. **One lane is our
   own choice.** The second recommended option of RFC 9106 has four. AUTH runs on one processor, so more
   lanes give the person nothing and let an attacker divide the work.
6. Once for each password that a person enters, before the TPM is asked. Afterwards AUTH looks again at the
   lock, the deadline and the withdrawal. A sign-in that ended meanwhile costs no attempt at the TPM.
7. `O2SEAL04` replaces `O2SEAL03` without conversion. The older one is refused with a readable message.
8. Without the block there is no sign-in and no weaker setting. The screen says that the computer has too
   little memory, and the installer refuses before its first write. The recovery environment needs the
   block too.

## What this does not do

It makes each guess slower and dearer. A weak password stays weak. The time on a slow physical computer is
not measured. The place depends on the firmware map of each start: a computer that lost memory or got other
firmware can lack the block later, and then nobody signs in until that is repaired.

**Rollback:** Revert the kernel part; no stored data depends on it. Once `O2SEAL04` is in use, accounts made with it do
not open in an older system.
