# ADR-TRY-DESKTOP-20261230 — A start that tries the desktop and changes nothing on the computer

**Status:** Proposed, 30 December 2026. It decides row 6 of the way to a first start on a real computer (#667).

## Context

An installation changes a disk, the TPM and the UEFI variables. A person, or this project, must be able to see the desktop on a computer before that. The ordinary product image is no such start: without a disk record it takes the virtio disk in slot 5 and makes a volume on an empty one.

**Decision:**

1. The try start is its own build profile, `native-window-session-try`, with its own image for a USB drive. It is not a switch in the installer, because a wrong choice there would write to a disk.
2. The volume of the session lies in kernel memory (`volume_memory.rs`). The kernel looks for no disk, neither the drive that it started from nor one in the computer. The volume service and every app stay the same.
3. The kernel sends no command to the TPM. Every write to it goes through one check that ends the start in this profile, so a later user of the TPM cannot send one unseen. The image has the ordinary loader, which knows no update store, no TPM and no UEFI variable. The kernel stops when a loader does give it a disk record.
4. There is no sign-in, no account and no key. The build refuses this profile together with one of them.
5. The bar at the top of the desktop says in every state that nothing is kept after the computer is turned off. The entry page and the name of the desktop for assistive technology say it too. Files and Spreadsheets say "Kept until you turn off" where the installed system says "Saved to this device".

6. After a failure this start stays stopped, with the reason on the screen. It does not restart by itself: a restart would hide the reason and can start the system that is installed in the computer.
7. A second profile, `native-window-session-try-keyboard`, is the same start with USB kept off as in a trial installation (`ADR-TRIAL-IMAGE-20261231`, item 5). It answers one question before such an installation: does the keyboard of this computer work without USB? Without such a keyboard the screen says so with the code U10, or with the one that says why the controller could not be taken over. Its image has its own name, so the two are not confused.

## Evidence

`tools/run_try_desktop.py` starts the image from a USB drive on a virtual computer with an IOMMU, a USB keyboard, a TPM and an NVMe, a SATA and a virtio disk that the guest may write to. It types and saves a document, cuts the power, and compares:

- every disk with its copy from before the start, and the request counters of QEMU: no write, flush or discard on any disk and no read on an internal one;
- the records, indexes and persistent keys of the TPM;
- the UEFI variables with those that the firmware alone leaves. Firmware writes a counter and its device list at each start, whatever the drive holds.

With `--usb-off` it tries the second profile: a keyboard outside USB types and saves the document, a start with only a USB keyboard shows U10, and the trace of QEMU shows no start of the USB controller after that of the firmware. This runs by hand; no workflow runs it.

A second start does not know the document. The ordinary product image on the same computer does change the virtio disk, so the comparison can fail.

## Limits

- Virtual computer only. Nothing here allows a start on a physical one; that needs the project owner.
- The image is unsigned and cannot start with Secure Boot on.
- The volume in memory has the size of that of the product, about 0.3 MiB.
- The clock of the computer is read and never set. The firmware of a computer keeps its own records of a start; no operating system can prevent that.
- A choice between trying and installing on one medium is not made here.

**Rollback:** remove the profile. No format or interface changes.
