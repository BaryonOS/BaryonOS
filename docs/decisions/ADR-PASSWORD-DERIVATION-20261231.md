# ADR-PASSWORD-DERIVATION-20261231 — Guessing a password costs memory

**Status:** Accepted, 31 December 2026, by the Builder role
([#2401](https://github.com/BaryonOS/BaryonOS/issues/2401#issuecomment-8256388409)). Built, and it
ran in a virtual machine only.

## Context

The TPM limits the number of wrong passwords. Somebody who gets the sealed key out of the TPM, or who
breaks the elliptic curve that protected it, no longer meets that limit and can try passwords on other
computers. Before this decision each of those tries was one fast hash.

**Decision:** The sign-in service (AUTH) first derives a key from the password with Argon2id, in 64 MiB of
memory. Those 64 MiB are one fixed block that only this service can have.

## The block

1. **Place.** The kernel chooses it once, before the first process: the lowest range that is aligned to
   2 MiB, above 256 MiB, inside one range of ordinary write-back memory of the firmware map, and outside
   everything that is retained. `kernel_core::derivation::place` decides this. The installer has to use the
   same function before its first write.
   Memory that the firmware reserved for a device is outside it too, as named in the structures of DMAR
   (VT-d 8.4) and the memory definitions of IVRS. The memory map should list that memory as reserved, and this
   is for firmware that forgot. When the list of tables, MCFG, DMAR or IVRS is damaged, or lies in memory
   that the kernel does not read tables from, the reading stops, nobody knows what is reserved and there is no
   block, also when the damaged table is not one that names such memory. The screen then also says
   that there is too little memory. The installer reads the tables with the same code and the same limits.
   The general pool is filled from the memory map before these tables can be read, because reading them
   needs pages. Free pages that they name leave the pool right after that, before the first process and
   before any device gets access; what is in use by then stays: the kernel, its stack, what the loader handed over, the
   first page tables, and the pages that the kernel sets aside before this reading: where
   the other processors start, where it wakes, and those for devices such as sound (`snd::prepare`).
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
   processor, 1 MiB at each tick. A new AUTH starts only after that, about 0.7 seconds later. When a
   person shuts down or restarts, the kernel wipes the block once more, after the end of the processes and
   before the power goes. That step cannot fail and never stops a power-off.
   One case wipes while AUTH can still run: an update on trial that fails its check. If that computer can
   then neither restart nor turn off, a derivation under way goes on with cleared memory and its key is
   wrong, so a right password can cost one attempt at the TPM. That is accepted. A crash, a reset of the
   processor or a pulled plug during a derivation leaves in memory what AUTH had there, until the next
   start of this system.

The general pool was no source: 16,384 pages are a quarter of what all apps share, and could be missing at
the moment that a person signs in.

## The derivation

5. Argon2id version 0x13, 64 MiB, 3 passes, one lane, 32 bytes, as constants in the code. **One lane is our
   own choice.** The second recommended option of RFC 9106 has four. AUTH runs on one processor, so more
   lanes give the person nothing and let an attacker divide the work.
6. Once for each password that a person enters, before the TPM compares, makes or counts anything. PCR 7, PCR 13
   and the epoch counter are read earlier: that needs no password, and a start that is not approved ends there
   without the slow step. Two rules make that safe. No TPM session stays open during the derivation: each TPM
   operation opens its own and ends it. And what was read early only ends an attempt early: `Unseal` lets the
   TPM compare the PCRs and the counter again, and `Renew` reads the counter itself. A trial raises the counter
   during a derivation; the TPM then refuses the unlock without counting an attempt, and nothing is renewed.
   After the derivation AUTH looks again at the lock and at the withdrawal, which also comes when
   the screen ends. A sign-in that ended meanwhile costs no attempt at the TPM. An enrolment derives a second time, as an independent check of the
   new records.
7. `O2SEAL04` replaces `O2SEAL03` without conversion. The older one is refused with a readable message.
   Since 1 January 2027 `O2SEAL05` replaces it, with the same derivation (ADR-O2-RECOVERY).
8. Without the block there is no sign-in and no weaker setting. The screen says that the computer has too
   little memory, and the installer refuses before its first write. The recovery environment needs the
   block too. An update that starts on such a computer is not confirmed, so the previous release comes back.
9. No derivation may be under way when the computer sleeps. A build with sign-in cannot sleep today. Whoever
   adds that has to end or await the derivation first.

## What this does not do

It makes each guess slower and dearer. A weak password stays weak. One
derivation took 0.9 to 2.2 seconds in a virtual machine that emulates its processor, with two of them side by
side. That says nothing about a physical computer: measure it there at the first start with sign-in. When it
is above one second on a supported computer, this decision comes back to the Builder role. A computer needs about
512 MB of memory; one with 256 MB cannot sign in. The place depends on the firmware map of each start: a computer that lost memory or got other
firmware can lack the block later, and then nobody signs in until that is repaired.

**Rollback:** Revert both parts. Accounts made with `O2SEAL04` do not open in an older system.
