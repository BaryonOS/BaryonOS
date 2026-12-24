# ADR-AUTOMATIC-RESET-20261222 — Restart after a fatal failure, with a limit and a watchdog

**Status:** Accepted by Builder on 22 December 2026, within the owner decision of that day that automatic reset, watchdog and bounded recovery attempts come first. Proven in QEMU only.

**Decision:** The product restarts itself after a failure of the kernel or of a critical service. One page of memory that a reset keeps holds the reason and the number of restarts. After a small number of automatic restarts in a row the loader prefers another verified image, and at a second limit the machine stays stopped.

## Problem

A kernel failure, and the end of six of the eight system services, stopped the machine until a person switched it off and on. A trial update that stopped the kernel fell back only after such a power cycle.

## Design

1. **Session page.** The loader reserves the page directly after the kernel, at a fixed address, as reserved memory. A reset keeps it; a power cut clears it. It holds a checksummed record of 64 bytes (state, two counts, image name, code) and a separate heartbeat with the length of the session in seconds. Layout and rules are in `boot_protocol::session`.
2. **Who writes.** The loader starts a record and passes a copy in the BootInfo page. The kernel renews the heartbeat every second and records the end: `ORDERED` for a shutdown or restart by the user, `FAILED` with a static code otherwise. No end means a hang, a watchdog or the reset button.
3. **Counting.** A start counts as an automatic restart unless the previous session ended in order or no valid record exists. A session of ten minutes ends a series: the loader applies this to the next start, and the kernel to its own counts while it runs. A failure that returns after a longer time therefore restarts the machine without a limit. That is intended: the user has a working desktop in between, and the failure stays visible in the log of failures. The record counts per image and over all images.
4. **First limit, three restarts of one image.** At the next start the loader treats that release as absent for the boot decision, so the other release or a recovery slot starts. When neither can run, the release starts after all. This adds one case to [ADR-B03-RECOVERY-SLOTS-20261222](ADR-B03-RECOVERY-SLOTS-20261222.md): recovery may also start when the release is valid but failed after every automatic restart. Signature, role and version floor checks are unchanged, and hiding a release plans no write to the version floor or the store. A recovery image has its own name in the record, also when it is the same binary as a release, so its failures never count for that release. A trial therefore uses up its own three attempts before the loader hides its image, and hiding changes at most when and with which reason the TPM records that rejection: at once as abandoned when another candidate above the floor exists, otherwise as exhausted at the next start that sees the image. With a verified TPM the boot decision used to stop when no release could run, so the recovery slot was never reached on a machine in its normal state. It now starts a recovery image at or above the version floor, as it already did without a TPM, and stops only when none qualifies (`update_core::trial::gate`). Such a start writes what the decision planned before its stop, as the stop did before: the heal of the UEFI floor and the rejection of an abandoned or exhausted trial. An abandonment follows from the slots of that start and cannot be found again later, so it is recorded then (invariant I4 of [B03-REL05-TRIAL-BOOT-TPM](../implementation/B03-REL05-TRIAL-BOOT-TPM.md)). The markers of the decision are printed with its writes, followed by the recovery decision. A start whose floor raise or trial start is held is decided again without the held image, as before this record, and writes only the heal; it abandons nothing (decided on 24 December 2026, item 9 of ADR-B03-RECOVERY-SLOTS-20261222, issue #1617). This narrows the row "Verified: REL-05 unchanged" of [ADR-B03-PRODUCT-TPM-20261217](ADR-B03-PRODUCT-TPM-20261217.md) to every case in which a release may run.
5. **Second limit.** The kernel stays stopped after a failure when its own image is past the first limit, or after seven automatic restarts of any images. After ten minutes this limit no longer applies to that session (item 3). Without the second count two failing images would hand over to each other for ever.
6. **Watchdog.** On the ICH9 chipset the loader stops the TCO timer, allows it to reset the machine and passes its port. The kernel starts it as its first action and serves it once per second from the scheduler, so a kernel that no longer schedules is reset after about 20 seconds, also with interrupts off. It is not started while a failure must leave the machine stopped; when item 3 ends the series, the kernel starts it then. It is stopped at an orderly end.

7. **Display service.** Init restarts the compositor group at most three times in a series; ten quiet minutes end a series, as for the machine. After that init ends, which is a failure of a critical service under item 2. A replacement that ends before it took over is not tried again. Other services get the same limit when they become restartable.

## Boundaries

- The page is no evidence of integrity. The checksum finds damage, not manipulation. Forged contents can only choose between images that the loader verifies anyway, or prevent an automatic restart.
- The record holds only static codes of `[A-Z0-9_]`, no user data, addresses or serial numbers.
- A failed kernel writes nothing to storage.
- The page is no lasting incident log. Copying the previous record to `crates/system-journal` is a later step.
- A failure before the page is mapped is recorded as an unfinished session. Before the power tables are read, only the watchdog can restart the machine.

## Rejected

- **TPM storage for the count:** absent on some machines, slow, and it wears with each failing start. The trial record keeps its own count there.
- **A UEFI variable:** the kernel has no runtime services, and flash wears as well.
- **CMOS memory:** its layout belongs to the firmware, so a write could damage firmware settings.

## Limits of the evidence

QEMU with OVMF keeps memory across a reset. Physical firmware may clear or reuse it, for example because of a memory test. Then every start counts as the first and the limit does not work. The loader writes the record through a cached mapping and flushes it to memory, because a reset may drop cached lines; QEMU does not model this. Before the first physical machine this must be measured; if memory is lost there, the machine needs another place for the count. The watchdog covers only ICH9. Later Intel chipsets and AMD need the ACPI watchdog table, which is not implemented.

QEMU 10.2 with software emulation showed, with a TEST kernel that fails ten seconds after its start: a panic, a processor exception in the kernel and a reported failure each led to a restart, a loop with interrupts off was ended by the watchdog, and the fifth start chose the recovery slot, or stayed stopped without one (`tools/run_signed_desktop.py`, cases `failure` and `failure-alone`). The case `display` ended the display service four times: it came back three times, then the machine restarted and reported the reason. Both cases run without a TPM. With a verified TPM the choice of the recovery slot is shown by the host model only (`crates/update-core/tests/trial_product.rs`, every state of `exhaustive_product_classes`, `a_verified_machine_without_a_release_starts_recovery` and, over two starts, `an_abandoned_trial_stays_rejected_after_a_recovery_start`); a native case with an enrolled TPM is open. Recovery times were not measured; the baseline plan of the recovery contract covers them. The end of a series was shown with a local variant that shortens the ten minutes to 60 s and fails after 65 s, in the session that had started at the limit: a panic restarted the machine, the watchdog ended a loop with interrupts off, and the next start counted one restart. A host test covers the boundary at ten minutes; ten real minutes were not run.

## Rules for later changes

- Sleep must stop the watchdog before the machine suspends and set the reboot permission again after it wakes. The product has no sleep yet.
- An image without this feature never records an orderly end. Under this loader each of its warm restarts counts as a failure, and after three the loader would prefer another image. A release therefore needs the feature in both the loader and the kernel.

**Rollback:** Remove the feature `automatic-reset` from `native-window-session-net` together with the calls of `session` in the loader. The kernel then stops after a failure as before, and the watchdog stays as the firmware left it. Removing only the kernel feature is not enough, for the reason above. Stored formats do not change. The limit of the display service is separate: remove `Attempts` from init.
