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
   stops the medium as another computer. A TPM that fails stops it with the step and the code. An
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
   eight counters of the accounts, the four update indices, the version floor and the registration, in
   that order, each read back. It uses the empty owner password and never a TPM clear. The registration
   first gets the state "ending". With that state the disk does not start, and the medium only offers
   to finish. The disk is not erased.
9. **An installation that never started** has only the pending record. The medium offers to end it, or
   to go on with the installation. When the first start of the disk was cut after its registration
   began, and the medium then prepared a second installation, the TPM already has indices without a
   finished registration. The end is refused then; completing that installation makes it possible again.

## Consequences

- After the end nobody can open the sign-in on that disk again. A new installation needs an empty disk.
- **No route ends a trial after the firmware lost its variables,** for example by a firmware update.
  The indices are still in the TPM, but nothing shows whose they are, so the medium refuses. Only a
  TPM clear is left, which needs an approval of its own. The same holds when another system set an
  owner password that nobody knows. So the firmware is not updated or reset during a trial.
- The profile is removed when the first image with a real signature exists (item 5.6 of the limits).
- A TPM without P-384 is refused until the RSA-2048 link key of
  [#2399](https://github.com/BaryonOS/BaryonOS/issues/2399) is available.
- A physical TPM may ask to repeat a command. The loader does not do that yet, so an end can stop
  halfway there; starting the medium again goes on. This is repaired before a physical start.
