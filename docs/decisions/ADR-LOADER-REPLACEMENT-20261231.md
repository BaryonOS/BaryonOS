# ADR-LOADER-REPLACEMENT-20261231 — Replace the loader, and update without a working TPM

**Status:** Proposed, 31 December 2026, by the Builder role, after an independent AI security reading.
Nothing here is built. Both parts are required before the first public release; the trial installation
needs neither. Source: [#2418](https://github.com/BaryonOS/BaryonOS/issues/2418#issuecomment-8253150372)
and its [reading](https://github.com/BaryonOS/BaryonOS/issues/2418#issuecomment-8253391263).

## Context

The loader is the one part that no update replaces, and a security update today needs a verified TPM.
The project owner required a route without a working TPM on 17 December 2026
(ADR-B03-PRODUCT-TPM-20261217, owner decision 2). Both must be trustworthy without the TPM, so they share
one trial record, one confirmation and one change of the disk layout.

**Decision:**

## Shared parts

**1. Trial record in a UEFI variable** with the attributes of the version floor: what is on trial, its
version and digest, the number of attempts, and the highest version that was refused. On a computer with
a TPM the loader keeps the refused version and the attempts here too, so switching the TPM off does not
bring a refused update back.

**2. Confirmation in one block of the update store** that only the kernel writes, outside the grant of the
update service. It repeats version, digest and trial number. The loader looks at the refused version and
the attempts before it looks at the confirmation.

**3. One trial at a time**, a release or a loader. A policy is never on trial: it is accepted or refused
by item 5 of ADR-B03-PRODUCT-POLICY-20261231, while no trial runs.

## A. Security updates without a working TPM

**4. For whom.** Only a computer whose TPM is absent or faulty, with a valid version floor and policy
record. A replaced, reset or unknown TPM keeps the recovery route. The start without a TPM keeps its
limits: no sign-in and no personal data. An Updates page works there without an account.

**5. The trial.** The loader checks signatures, policy, floor and recovery image as with a TPM, writes the
trial record before the start and allows three attempts. Attempts that a trial with the TPM already used
for the same version and digest count.

**6. The confirmation.** A real sign-in is impossible here. The kernel confirms when the machine is
healthy, the page was drawn and a person used it with a key or pointer, all for 10 seconds. This is weaker
than a sign-in: it does not show that accounts still open. The previous release stays in its slot until the
next update, but no longer starts by itself. The loader then raises the UEFI floor and closes the trial.
Only security updates take this route.

**7. A policy** is accepted here by the same steps, without the one that writes the TPM. Otherwise a
computer without a TPM would keep trusting a stolen key. It holds for an absent or faulty TPM only.

**8. When the TPM works again.** Today a UEFI floor above the TPM floor gives `ANCHOR_BEHIND`, which allows
only recovery. With a proven TPM the loader instead brings the TPM up to the UEFI values. Checks 1 to 4 are
for the floor and all of them must hold; check 5 is for the policy. With equal floors only check 5 applies,
and the policy waits while a trial is open in the TPM. All checks come before the first write:

1. No trial above the UEFI floor is open in the TPM. When one is, that trial wins: only an open trial in the
   variable is dropped, and the ordinary rules decide about the image in the slot.
2. The version is above the highest refused version in the TPM (`max_rejected`) and in the variable. An
   open trial in the TPM with all attempts used and no valid confirmation counts as refused here, because
   the loader records a refusal only at the next start.
3. A release with exactly that version is in a slot and valid under the policy in force.
4. A recovery image at or above that version verifies.
5. The policy record goes up only when the loader has the policy with exactly that digest, and when the
   release at the floor and a recovery image may both start under it.

Then the loader writes `FLOOR`, with the digest of the release in the slot, and after it `TRIAL`: a trial at
or below the UEFI floor closes as finished (`Idle`), not as refused. When a check for the floor fails, nothing in the TPM
changes and `ANCHOR_BEHIND` stays. When only check 5 fails, the policy record in the TPM stays as it is.

The highest refused version in the variable always stays and counts beside the one in the TPM. It is never
copied into the TPM, because the variable is not authenticated. For the same version and digest the higher
number of attempts counts. A confirmation without the TPM that was not finished when the TPM works again does
not count: the release then starts an ordinary trial with a sign-in.

## B. Replacing the loader

**9. Two places on the EFI partition:** the standard path that every firmware knows, and a second one with
its own boot entry. Every loader file has the same size, so a replacement changes file contents and not the
structure of the partition.

**10. Two signatures.** A new signed role, "loader", with its own number that only rises, needs both:

- the **loader key**, separate from the policy root and kept offline; and
- a release key that the policy in force allows.

The file also needs the signature that Secure Boot checks. A stolen loader key alone, or a stolen release
key alone, replaces nothing. A lost policy root can be replaced through a new loader, and a stolen one on
every computer that did not yet accept a policy of the thief. A lost loader key ends only the replacement of
loaders.

**A new root.** The policy and both its records carry a **root number** that only rises and is compared before
the version (ADR-B03-PRODUCT-POLICY-20261231, item 3). A loader with a new root has the next number. It
accepts a policy with that number only from the new root, and only after step 6 of item 12: until then
firmware that ignores the boot order can start the old loader, which does not know that root and would start
nothing. The new loader carries the digests of all genuine policies of the old root. It accepts a policy of
the old root only when its digest is in that list and in the record, until a policy of the new root replaces
it. So it can start its trial, and a policy that a thief of the old root makes counts nowhere, whatever its
version and whatever the variable says. Once such a loader is built, the old root signs nothing more.

**11. A person confirms it on the page of the loader.** No loader is installed by itself. The running loader
asks on its own page, with a key, without a time limit and after earlier keys are discarded. So a program
that only reaches the inbox cannot replace the loader without somebody at the computer. The signed manifest
names the root key and the loader key inside the new loader. When one differs from that of the running
loader, the page says so.

**12. Order.** The new loader arrives in the ordinary inbox. The running loader:

1. checks it, also by item 12a, asks the person, writes it to the second place, flushes and reads back;
2. counts an attempt and asks the firmware to start the second place once (`BootNext`). When that fails,
   the next start uses the old loader;
3. after the confirmation, puts the second place first in the boot order;
4. waits for one start that came from the second place **without** `BootNext`. Only that shows that the
   firmware follows the order;
5. then writes the same loader to the standard path, flushes and reads back;
6. then raises the lowest loader number.

When the start of step 4 does not come, the standard path stays as it is and the lowest loader number is
not raised. The Updates page says that this computer keeps its old loader and needs a new installation for
a newer one. At every cut one complete, proven loader remains.

**12a. The new loader must accept what is on the computer.** The manifest that the loader key signs names its
lowest policy version with the root number, its lowest image version and, for a new root, the digests of the
old policies that it still accepts (item 10). Before the question to the person the running loader checks that:

- the policy in force is at or above that policy version, or its digest is in that list;
- the confirmed release at the floor and a recovery image are at or above that image version.

When one fails, nothing is written and the page says what is missing. The running loader first takes a newer
policy or release in the ordinary way. A release and a loader share one inbox, so the update service brings
the loader again after that. A computer that accepted a policy of a thief is told before the trial that it
needs a new installation. Without this check a policy
that is too old would count as not found under the new loader, and no image would start. On trial the new
loader repeats the check and gives up without a write when it fails, because the manifest could be wrong.

**12b. The demands of a loader can be met with the loader before it.** Otherwise a release could wait for the new
loader and the new loader for that release, and the computer would get no security updates any more.

- A loader is signed only when a policy, a release and a recovery image exist that meet its demands **and**
  that the loader before it accepts, in size and in format. The signing tool checks this and refuses otherwise.
- A computer that is several loaders behind may need the loaders in between, with the policies and images that
  belong to them. They stay available as long as such computers are supported.

**13. A loader on trial writes nothing lasting.** Until it is confirmed it raises no floor, accepts no
policy, starts no other trial and brings nothing up to date in the TPM. It writes only its own trial
record.

**14. The confirmation** needs a real sign-in on a computer with a working TPM. The accounts are sealed to
PCR 7 and 13, not to the loader file, so they stay valid while the Secure Boot certificate stays the same.
Another certificate needs the prior approval of ADR-O2-RECOVERY-20261210. A computer without a working TPM
gets no new loader.

**15. Never older.** Each loader refuses to run below the lowest loader number and names this reason on the
screen.

**16. Health list.** The new loader first accepts the old and the new number; a later release uses the new
one.

## Before the first installation that is kept

The store and the records are never converted. So the root number exists in the first policy and in both its
records. And these exist from the start, in one change of the layout with the places for
the policy: the confirmation block, the second loader file, and the fixed size of the loader file.
[ADR-KEPT-DISK-FORMAT-20261231](ADR-KEPT-DISK-FORMAT-20261231.md) gives the exact places. The running loader makes
the boot entry of the second file in step 2 of item 12.

## Limits that stay

- **A forged confirmation.** Somebody with the disk can confirm an authentic, newer release that does not
  work on this computer. The floor goes up for good, the previous release does not start again, and only
  recovery is left. It admits nothing unsigned and lowers nothing.
- **A raised variable.** Somebody who starts their own code can make an authentic, newer release final, also
  in the TPM, without a trial or a sign-in. Item 8 keeps out everything that was refused, that has no
  recovery image or that would lock the computer out.
- **Cleared variables.** They lose the refused version. The TPM keeps its own, so a release that it refused
  is never taken over; such a computer then goes to recovery.
- **Both keys stolen.** Whoever has the loader key and an allowed release key can offer a loader with
  another root key, and every other protection then follows them. The person at the computer still has to
  confirm it, and a false manifest can hide the difference. Revoking the release key in a policy stops this
  only on computers that receive that policy before the false loader; no policy can revoke the loader key
  itself. A stolen loader key is replaced by a new loader that carries another one.
- **A stolen root key.** The thief can publish a policy that revokes the real release keys. A computer that
  accepted it also refuses the new loader, because item 10 asks for an allowed release key. It needs a new
  installation.
- **An old, faulty loader** that is signed for Secure Boot can still be started by somebody with access, and
  can skip item 15. Only the block list of the firmware stops it: a separate step with a prior approval,
  for serious faults only.
- **A false high lowest loader number** makes every loader refuse. Clearing the variables ends that, but also
  removes the floor and the policy record, so the computer goes to recovery.
- Without a working TPM the documents stay closed, except through the recovery key on a working TPM.

## Open for the project owner, before the first public release

One more offline key, the loader key, kept apart from the release keys; and how the loader gets its Secure
Boot signature. An outside signing service can cost money and time for every loader; own keys must be set in
the firmware of each computer.

## Required tests

- A cut at every write, flush and variable, for A and B. After each: a computer that starts.
- TPM off, update, TPM on again: the sign-in works and the floors are equal.
- The TPM fails during its own trial, an update follows without it, and the TPM works again.
- A version that the TPM refused, offered with the TPM off and then on: refused both times.
- The variable raised by hand to an authentic release that was never on trial: with a recovery image it is
  taken over; without one, above a refused version or under a policy that locks out, the TPM is unchanged.
- Version 6 open in the TPM, version 7 refused without it, and the TPM works again: 7 does not start.
- Three attempts used in the TPM and the variable raised to that version by hand: the TPM is unchanged.
- A trial of the TPM that is confirmed without it and then taken over, with a cut between `FLOOR` and `TRIAL`.
- A confirmation without the TPM that is not finished when the TPM works again: an ordinary trial follows.
- A policy that revokes a key, accepted without a TPM and brought into the TPM later.
- A forged confirmation of an unsigned, older or refused image does nothing.
- A page that is drawn but receives no input: not confirmed. Three attempts, then the old release.
- A loader with only one of the two signatures, with a revoked release key, or with a lower number: refused.
- No loader is installed without the key on the loader page; a key from before the page is no answer.
- A loader that hangs, one whose accounts do not open, and firmware that drops the boot entries: the old
  loader stays.
- Firmware that follows `BootNext` and ignores the boot order, with a cut at each write: the standard path is
  never written.
- A new loader with a lowest policy version or a lowest image version above what is on the computer: not
  offered, nothing written. The same with a manifest that names a lower number than the loader has: the trial
  ends without a write and the old loader starts the system.
- The signing tool with a loader whose only fitting release is above the limit of the loader before it, and
  with one whose only fitting policy has a newer format: it signs neither.
- A new root with a policy in force that is in the list of the manifest, and with one that is not: only the
  first is offered. The manifest and the loader with different lists: the trial ends without a write.
- A loader on trial with a newer policy and a newer release in the inbox: it writes neither.
- A new root through a new loader: before and after its first policy, and against a policy of the old root
  with the highest version. A policy of the old root with the new root number is refused.
- A policy that a thief signed with the old root, its digest written into the variable by hand, with and
  without a TPM, before the first policy of the new root: refused, and the TPM is unchanged.
- A confirmed loader with a new root on firmware that ignores the boot order, with a policy of the new root
  in the inbox: the old loader still starts the system.
- A refused update, then a policy that is higher only in the variable: the TPM record goes up.

## Order

The layout change with #1344, then part B, then part A (changed on 31 December 2026): once a loader can replace
itself, a fault in a later part can be repaired. All after the first installable image, and all before the first
installation that is kept.

**Rollback:** Before a first public release: revert the change. After it, the layout and the loader role
stay; the two routes can be switched off by a release that no longer offers them.
