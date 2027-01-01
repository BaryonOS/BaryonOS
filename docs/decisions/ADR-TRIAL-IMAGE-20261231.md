# ADR-TRIAL-IMAGE-20261231 — How the trial image is built, recognised and ended

**Status:** Proposed. Built and tried only in a virtual machine with a virtual TPM. The stops for a
physical disk and a physical TPM stay closed; lifting them needs two independent readings and the
approval of the project owner.

**Decision:** A build profile of its own, bound to one TPM, that says on every page that it is a trial,
that a release check refuses, and whose medium can end that one trial and nothing else.

**Rollback:** Revert the change; no ordinary or release profile contains any of it. End a trial that is
still installed first, because only this medium removes its registration.

**Issue:** [#2398](https://github.com/BaryonOS/BaryonOS/issues/2398). **Limits:** item 5 of
[ADR-TRIAL-INSTALLATION-20261231](ADR-TRIAL-INSTALLATION-20261231.md), which stay as they are.

## Details

1. **A profile of its own.** The feature `trial-installation` of loader, kernel and shell exists only
   when the build gets the name of the endorsement key of one TPM, in a file outside the repository.
   It takes only the signed desktop loader with TEST keys. No receipt, log or message holds the name
   or its path. The image, its build folder and its serial log are as private as the name.
2. **A release refuses it.** The loader prints `BOOT:TRIAL_INSTALLATION:NOT_A_RELEASE` at every start,
   so the text is in every image. Rule R-5 of `tools/release_image_gate.py` refuses an image with it.
3. **One computer.** The TPM proves its endorsement key before the first write. A proven other key
   stops the medium as another computer. A TPM that fails stops it with the step and the code. What the
   installer refuses without that proof (item 9) comes first, and is refused also on another computer. An
   installed trial disk also stops there; an ordinary disk would still start, without sign-in.
4. **Own registration, one release.** The variables keep their names and have another type (magic). An
   ordinary loader reads a trial registration as damaged and gives no sign-in, and the reverse. A trial
   starts no release or recovery image with another version number than the one it installed, so it
   takes no update. This compares only the number: an ordinary TEST release with the same number,
   signed with the public TEST keys and written to the disk by hand, would start and show no notice.
5. **No network and no second disk.** The kernel does not look for a network card, so the system
   behaves like a computer without one. The build checks that the kernel holds no SATA driver, so a
   SATA disk is not written; the loader does read the partition table of every disk that the firmware
   offers. Against a second NVMe disk the installer itself protects: it refuses more than one path.
   **USB is never started**, with or without a disk, in the installer and in the installed system. The
   kernel takes the first USB controller from the firmware and stops it, and turns the access to memory
   of every xHCI controller off and reads that back. Where one stays on, the NVMe disk stays closed.
   Later the kernel watches only the controller that it took: when that one runs again, gets access to
   memory or says that the firmware has it again, the disk closes. An older kind of USB controller is not changed. The IOMMU has no entry for any of them.
   So only a keyboard outside USB works, such as one that is built into a laptop. Without one the
   installer says so and waits, and the disk stays as it was. The code on the screen is U10, or the one that
   says why the controller could not be taken over.
6. **The notice** "Trial: unprotected, no own files" stands in the bar of every page, also at sign-in,
   recovery and in the installer. Where it does not fit it is "Trial: not safe".
7. **Ending a trial is a rule of the loader of the medium** and no change of C6. It is offered on a
   page before the graphics, after the question of the installation drive. F9 ends the trial. Esc
   changes nothing, other keys do nothing and there is no time limit. The page takes keys only after a
   second without any key, so a key from before the page or one that is held down is no answer.
   It is offered only when the TPM has proved its key, that name equals the name in the image and in
   the registration, and nothing else is found: no foreign index, no lockout or recovery record, no
   version floor other than that of the trial, and no owner password on the TPM. Everything unclear is
   refused before the first write.
8. **What it removes** is a closed list: the pending record of an installation that did not finish, the
   eight counters of the accounts, the four update indices, the RSA-2048 key that the trial stored in a
   TPM without P-384, the version floor and the registration, in
   that order, each read back. It uses the empty owner password and never a TPM clear. The registration
   first gets the state "ending". With that state the disk does not start, and the medium only offers
   to finish. The disk is not erased.
9. **An installation that never started** has only the pending record and the stored key. The end removes
   the key first, so that after a power cut the record still offers the end. The medium offers to end it, or
   to go on with the installation. When the first start of the disk was cut after its registration
   began, and the medium then prepared a second installation, the TPM already has indices without a
   finished registration. The end is refused then; completing that installation makes it possible again.
   **A stored key without any record** is what an installer leaves that stopped before the pending
   record. The key with the Name of the image, at the place of Baryon OS, is then its own record: the
   medium looks for it before it makes one, and offers a page of its own that removes only that key, and an
   unwritten index that the look of the installer at the TPM left. The TPM stores a key in one step, so no power cut leaves one that cannot be removed. What can refuse goes before
   the key: the lockout and its limits, an owner password, an owner hierarchy that is switched off and
   records of something else. Refusals after it are still possible: a TPM without room, a failure of the TPM
   or of the variables, and a drive whose release is damaged or too old. The next start of a trial drive for
   this computer then offers the page. Where an owner password keeps the key, the page says so. A record
   that cannot be read stops the start before a key is made; a key that is there then stays.

## Consequences

- After the end nobody can open the sign-in on that disk again. A new installation needs an empty disk.
- **No route ends a trial after the firmware lost its variables,** for example by a firmware update.
  The indices are still in the TPM, but nothing shows whose they are, so the medium refuses. Only a
  TPM clear is left, which needs an approval of its own. The same holds when another system set an
  owner password that nobody knows. So the firmware is not updated or reset during a trial.
- The profile is removed when the first image with a real signature exists (item 5.6 of the limits).
- On a TPM without P-384 the medium makes the RSA-2048 key of
  [#2399](https://github.com/BaryonOS/BaryonOS/issues/2399), which can take minutes, and the TPM keeps it.
  An ordinary installation may put it where other systems keep the same key, and then nobody can tell
  who stored it. A trial uses only the place of Baryon OS, so its end removes exactly that key, after a
  look at its Name. A key that an earlier ordinary installation of Baryon OS stored there is the same one
  and goes too; a loader that needs it makes it again. The same key at the place of other systems is
  used and stays. A TPM with another key than the image names keeps nothing. Who starts the medium and stops
  before the installation has finished keeps the key until the medium has taken it away. It is the standard
  key of that TPM and holds nothing of a person. Starting the medium again after the end also stores the key
  again, so the page says to remove the drive; the start after that one offers to take it away.
- A physical TPM may ask to repeat a command (`YIELDED`, `TESTING`, `NV_RATE`, `RETRY`). The loader sends
  it again at most 100 times with 50 ms between them, and then stops. Host tests show the repeat and its
  limit; the virtual TPM never asks for it, so it was not seen in a started system.

## How it is tried

`tools/run_trial_installation.py` builds the image for a new virtual TPM, installs it and tries its limits
in one run; `desktop-nightly.yml` starts it every night. A trial kernel stops at its first failure instead of
starting again, prints the same mark as the loader, and a medium with a loader of one kind and a kernel of
the other is refused. A trial build with a wrong or empty setting stops, because it would make an ordinary
loader without a word.

The end is refused without a change when the firmware has switched the owner hierarchy of the TPM off for
this start: the TPM then hides every index, so nothing would show that some are left. The sign-in repeats
the same four TPM codes as the loader, 50 ms apart and within its own limit of ten seconds.

With two NVMe disks the installation stops with the reason on the screen, does not restart and writes
nothing ([ADR-NVME-ANY-PLACE-20261231](ADR-NVME-ANY-PLACE-20261231.md)).

## A disk that is not empty (proposal, for the project owner)

**Proposed change of 31 December 2026.** Two rows below change. *How:* with `clean all` from an existing
operating-system installation medium, which the way back needs anyway, because it writes zeros to every
sector and the installer accepts only zeros. An erase command of the disk does not promise that. *Identity:* the kernel compares places,
numbers and the exact size ([ADR-TRIAL-COMPUTER-20261231](ADR-TRIAL-COMPUTER-20261231.md)), not the serial number.

The installer refuses a disk with anything on it, and that stays. A trial image gets no function that empties
a disk or removes a partition; issue #2460 decides that for other images. Such a function would be one wrong
choice away from the loss of somebody's files, and the refusal is the last protection when a wrong disk is chosen.

| Question | Proposal |
| --- | --- |
| How | With the erase function in the firmware menu of the computer. Without one, with an existing rescue medium that sends the erase command of the disk itself. Not by writing zeros: that is slow and leaves spare blocks. |
| By whom | By the project owner in person, at the computer. No program or assistant of this project starts it. |
| Before | What must be kept is copied, and that copy is opened on another computer. The recovery key of an encrypted system is at hand. |
| Which disk | The person compares maker, model, size and the last characters of the serial number in three places: the read-only start of this project, the erase tool and the page of the installer. When one differs or cannot be read, nothing is erased. |
| Other disks | Every disk that need not be there is taken out first. A disk that stays in is named in the approval as one that must not change. |

The hold on physical disks then goes for one disk only. As with the name of the TPM, the build gets the
identity of that disk (model, serial number and size) from a file outside the repository, and nothing
prints it. The kernel compares it after the identification and before the first read of the contents or
the first write; every other disk stays refused. So the approval, the image and the disk name the same
thing, and a mistake by the person at the erase step ends in a refusal and not in an installation on
the wrong disk. It cannot undo an erase of the wrong disk; only the comparison and the copy protect
against that.

Order: approval of the erase; erase; a read-only start that shows an empty disk; two readings of the image that
lifts the hold for that one disk; the owner's own approval of that image; installation. This section
gives none of these approvals.
