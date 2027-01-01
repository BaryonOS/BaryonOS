# Current overview

Updated 31 December 2026. Main source:
`68d96eae356e6bd9f7d6f1a242b044b28f288f94`. All 27 open criteria were compared
with the evidence on main on that date. The acceptance score is still
**49/100**, the value since U03 was accepted
([#1249](https://github.com/BaryonOS/BaryonOS/pull/1249)). Read the
[current handoff](PROJECT-STATE.md) for source mappings and continuation, and
the delivery review in [progress.json](progress.json) for the seven-part
assessment of every open criterion.

Five measures are reported separately and are not interchangeable.

| Measure | State at this source |
|---|---|
| Implementation | Code exists for most tracks, often on host or behind TEST kernel features. |
| Native integration | The ordinary product image (`native-window-session-net`, loader `desktop-mode`) contains the window session with five apps, settings service, keyring, volume, network link and TCP, S5 poweroff, the TPM CRB core, automatic restart after a failure with a limit, and the installer that an installation medium starts. It contains the NVMe driver, which opens a disk in a virtual machine only (updated 31 December 2026). The release that the installation medium puts on the disk (`native-window-session-product`) is the same profile behind a sign-in; the ordinary image has none. Neither contains a TLS service, an audio path, an accessibility broker, a local model or an application installer. |
| Verification | Native QEMU runs pass in hosted CI for the product legs and many TEST legs. A pull request runs one installer case of each kind. The full installation, the account journey and the trial for reopening apps run every night. The [last complete nightly pass](https://github.com/BaryonOS/BaryonOS/actions/runs/52921544020) of 31 December ran on the branch of [#2364](https://github.com/BaryonOS/BaryonOS/pull/2364) before it was merged; the last run on main before that repair failed. No physical-hardware or human evidence exists. |
| Formal weighted acceptance | 49/100. No other open criterion has sufficient evidence at this source. |
| Integrated release readiness | Not reached: only trial starts on one physical computer ([record](drivers/HARDWARE-TARGETS.md#first-start-on-a-physical-computer)), no installation there, an internal disk read and written only through the emulated controllers, no release signing chain, no independent reproduction, no external security review. |

Limits of recent work, all measured in QEMU only:

| Part | Works | Does not work yet |
|---|---|---|
| Installation medium ([#1774](https://github.com/BaryonOS/BaryonOS/pull/1774)) | The medium starts on a computer that the system has never seen. With a TPM and a random source it may write the disk that was agreed to. The new disk registers the computer at its first start ([#1792](https://github.com/BaryonOS/BaryonOS/pull/1792)). The [nightly run of 30 December](https://github.com/BaryonOS/BaryonOS/actions/runs/52725481480) installed from USB on an emulated NVMe disk, signed in again and checked the recovery copy. These steps passed; the run as a whole failed on another check, the count of flashes in each theme. | Without a TPM nothing can be installed. No physical computer was tried. |
| NVMe disks ([#1950](https://github.com/BaryonOS/BaryonOS/pull/1950), updated 31 December 2026) | The signed desktop installs on an emulated NVMe controller, also behind a root port, starts from it alone and keeps a document over a cold start; #1950 reports the result. Behind an Intel or AMD IOMMU the disk and USB each reach only their own memory ([#2225](https://github.com/BaryonOS/BaryonOS/pull/2225), [#2366](https://github.com/BaryonOS/BaryonOS/pull/2366)). | A real computer: the kernel opens the disk in a virtual machine only ([ADR-NVME-ANY-PLACE-20261231](decisions/ADR-NVME-ANY-PLACE-20261231.md) lists what must come first). There it may stand at any place and have any size, and without an IOMMU it still runs without containment. Disks with 4,096-byte logical sectors are refused with a message ([#1755](https://github.com/BaryonOS/BaryonOS/issues/1755)). |
| Reopening an app ([#1758](https://github.com/BaryonOS/BaryonOS/issues/1758), closed) | An app opens again after it closed or stopped, without a restart. | Returning to the activity itself ([#1612](https://github.com/BaryonOS/BaryonOS/issues/1612)). The two-app image was not tried. |
| Sign-in | The installed release starts at the sign-in screen. The same nightly run made the first account on it and signed in at both starts, with an emulated TPM. Reopening the session, and sign-in after signed updates and recovery, passed on a TEST profile, not on the installed release. | [#1741](https://github.com/BaryonOS/BaryonOS/issues/1741) stays open; it lists what is left. No physical TPM was tried. |

Closest whole native chains for the Builder, in order:

| Chain | Criteria | Next step |
|---|---|---|
| Installation to first start of the new disk | R01 | The nightly trial covers one virtual machine from medium to signed-in desktop. Next: the choice to wipe or preserve a used disk, an upgrade of the installed disk, then a physical computer. |
| First account and start at the sign-in screen | B02 | The open points of #1741. |
| Internal disks of common computers | H06, R01 | The remaining conditions of #1755 before the NVMe driver may leave the virtual machine, among them no uncontained disk. |
| Endurance on the complete image | R02 | A series of intensive runs under the plan in [#1629](https://github.com/BaryonOS/BaryonOS/issues/1629). |

Owner levers that block acceptance regardless of engineering: physical
reference hardware (H02, H03, H04, H05, H06, U02, R01, R02), the external security
review (B05), the final human evaluation (U06), release signing (B04) and the
A03 session-principal hold.

Start from freshly fetched main, AGENTS.md and the current handoff. Use one
writer per branch or shared file and continue independent work while checks run.
Proposals remain proposals; emulation is not physical evidence.
