# ADR-TRIAL-COMPUTER-20261231 — A trial image that opens the disk and the TPM of one physical computer

**Status:** Proposed. Landing it needs the approval of the project owner, and so does each use on a computer.

## Context

Two stops keep the product kernel in virtual machines: it opens no NVMe disk (`nvme::held`) and does not sign in with a TPM. A trial on one computer of the project owner (ADR-TRIAL-INSTALLATION-20261231, ADR-TRIAL-IMAGE-20261231) needs both to give way there. Taking only the stops away is not safe. The ordinary path accepts any single NVMe disk, works without an IOMMU in a virtual machine and can go on when USB was not taken over.

**Decision:** Both stops give way together, in the build of a trial for one named computer only. The kernel feature `trial-computer` replaces them by the comparison in `kernel/src/m2/computer.rs`, which the first look at a disk uses too.

- **Two private files make it.** `BARYON_TRIAL_EK_NAME` gives the name of the endorsement key and `BARYON_TRIAL_COMPUTER` the place, vendor and device number of the port, the disk and the USB controller, and the exact number of sectors. Both are outside the repository. No receipt, message or serial line has a value or a path of them. Without the second file `tools/build.py` does not add the feature, and both stops stay.
- **Every start compares, also one in a virtual machine.** So the trials take the way that the computer takes. Any difference ends the start with a code of its own on the screen, before the first change to a device and before the disk is opened. The number of sectors is compared after the disk said its size and one sector was read, the header of the partition table, and before anything is written.
- **What must hold:** exactly one NVMe disk and no RAID controller; the same places and numbers; exactly one USB controller, of the kind that is driven, and none of an older, newer or unnamed kind; an IOMMU that serves the disk and is switched on; memory that the firmware reserved behind the same unit only for that USB controller; a picture that does not use the unit of the disk; USB taken from the firmware and kept off.
- **What allows the start:** a medium needs the token of an installation, which the loader gives only after the TPM proved the name of the image. A medium without it opens no disk and says why. An installed disk needs that name in the kernel too.
- **The end of the trial needs none of this.** It is in the loader, so F9 also works in a computer that the kernel refuses.
- **The loader of a trial looks for a system on its own disk only.** It can therefore write to no other.
- **Never a release.** The kernel prints a mark of its own, and `tools/release_image_gate.py` refuses it beside the mark of the trial.

This is a guard against a mistake and no protection: another computer of the same model has the same places and numbers. The TPM name and the blank disk are the stronger checks.

## The conditions of ADR-NVME-ANY-PLACE-20261231

| Before the hold may go | In this build |
| --- | --- |
| 1. An IOMMU contains the disk | Without one, or when it cannot be switched on, the disk stays closed. |
| 2. Other ports closed, the ports above check numbers | The other ports are closed. A port above that does not check numbers is accepted for this trial only, because USB stands still then. This is an exception to condition 2. |
| 3. Memory reserved for another device | For the one USB controller only. |
| 4. The picture does not need the unit of the disk | Required. |
| 5. Orderly shutdown of the controller | Exists. |
| 6. Time limits that fit real controllers | See "Time limits" in that decision ([#2508](https://github.com/BaryonOS/BaryonOS/pull/2508)). Not measured on a physical disk; the first look measures the start. |
| 7. A SATA disk beside the target | Exists. This build has no SATA driver, and its loader looks at no other disk. |
| 8. A read-only inventory of that computer | Made before the image is built. The first look is done with the firmware settings of the trial, and again after a change of them. |

## Every other build keeps its stops

Without the two files, the kernels were built once and searched for the text of each stop (1 January 2027):

| Kernel | The disk | The sign-in |
| --- | --- | --- |
| Product (`native-window-session-product`, with sign-in) | Present | Present |
| Recovery of the product, with sign-in | Present | Present |
| Installer | Present | No sign-in in this kernel |
| Desktop (`native-window-session-net`) | Present | No sign-in in this kernel |

With both files neither text is in any of these kernels, and the mark of the trial is.

## Items 1 to 4 of ADR-TRIAL-INSTALLATION-20261231

| Item | Built in | Trial that shows it |
| --- | --- | --- |
| 1. A verified mark before a renewal | `Renew` in `drivers/tpm-crb/src/o2.rs` | `forgotten` of `tools/run_sign_in_update.py` |
| 2. `NV_UndefineSpace` for one purpose | `DefineEpoch` in the same file, with the right that `enrols` names in `crates/kernel-core/src/auth_tpm.rs` | Making the account, in every installation of the trial |
| 3. The enrolment right ends at the first sign-in | `signed_in` in `crates/kernel-core/src/auth_tpm.rs` | The host test `the_first_sign_in_ends_the_enrolment_right_until_the_next_start` |
| 4. Owner, endorsement and lockout passwords | `boot/loader/src/installer.rs` and `tpm_hauth.rs` | `left-key` and `owner-password` of the trial |
## Limits

- Passing in a virtual machine proves nothing about a physical disk, IOMMU or TPM.
- The time of a physical TPM is not measured yet. That comes before the disk is emptied.
- An IOMMU that is found but cannot be switched on, memory reserved for another device, and a USB controller of a newer or unnamed kind are checked by code and not tried in QEMU.
- No case of `tools/run_trial_installation.py` reaches these stop codes: `NVME_NUMBER`, `NVME_RESERVED`, `NVME_ISOLATION`, `NVME_RECORD`, `NVME_MOVED`, `NVME_OPEN`, `NVME_START`, `NVME_START_KIND` and `NVME_START_TIME`.
- Emptying the disk, using the image, installing and ending the trial each need their own approval. This record gives none.

**Rollback:** Revert the change as a whole. Both stops then hold again. A trial that runs is ended first, with its own medium.
