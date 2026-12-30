# Current overview

Updated 24 December 2026. Main source:
`d1d3465d2d4aad3b9cbf9b6021b55d48f39181d8`. This update covers the product
profile, installation, NVMe, sign-in and restarting; the other rows keep the
review of 17 December. The acceptance score is **49/100** since U03 was accepted
([#1249](https://github.com/BaryonOS/BaryonOS/pull/1249)). Read the
[current handoff](PROJECT-STATE.md) for source mappings and continuation, and
the delivery review in [progress.json](progress.json) for the seven-part
assessment of every open criterion.

Five measures are reported separately and are not interchangeable.

| Measure | State at this source |
|---|---|
| Implementation | Code exists for most tracks, often on host or behind TEST kernel features. |
| Native integration | The ordinary product image (`native-window-session-net`, loader `desktop-mode`) contains the window session with five apps, settings service, keyring, volume, network link and TCP, S5 poweroff, the TPM CRB core, automatic restart after a failure with a limit, and the installer that an installation medium starts. It contains the NVMe driver for the emulated controller of the virtual machine only (updated 30 December 2026). It contains no sign-in, no TLS service, no audio path, no accessibility broker, no local model and no application installer. |
| Verification | Native QEMU runs pass in hosted CI for the product legs and many TEST legs. The installer's virtual-machine trials and the trial for reopening apps run only locally. No physical-hardware or human evidence exists. |
| Formal weighted acceptance | 49/100. No other open criterion has sufficient evidence at this source. |
| Integrated release readiness | Not reached: an installed system does not start on a new computer, no sign-in, no release signing chain, no independent reproduction, no external security review. |

Limits of recent work, all measured in QEMU only:

| Part | Works | Does not work yet |
|---|---|---|
| Installation medium ([#1774](https://github.com/BaryonOS/BaryonOS/pull/1774)) | The medium starts on a computer that the system has never seen. With a TPM and a random source it may write the disk that was agreed to. | The new disk does not start: it stops as not registered. The registration is [#1792](https://github.com/BaryonOS/BaryonOS/pull/1792), open. Without a TPM nothing can be installed. |
| NVMe disks ([#1950](https://github.com/BaryonOS/BaryonOS/pull/1950), updated 30 December 2026) | The signed desktop installs on an emulated NVMe controller, also behind a root port, starts from it alone and keeps a document over a cold start; #1950 reports the result. | A real computer: the kernel accepts only the emulated controller in one fixed slot, with fixed sizes and a test name, and nothing limits its memory access. Disks with 4,096-byte logical sectors are refused with a message ([#1755](https://github.com/BaryonOS/BaryonOS/issues/1755)). |
| Reopening an app ([#1865](https://github.com/BaryonOS/BaryonOS/pull/1865)) | Calculator, Photos and Diagnostics open again after they closed or stopped. | Files and Spreadsheets do not ([#1758](https://github.com/BaryonOS/BaryonOS/issues/1758)). |
| Sign-in | Screens, service and TPM operations exist in TEST profiles and on the host. | The product image has no sign-in ([#1741](https://github.com/BaryonOS/BaryonOS/issues/1741)). |

Closest whole native chains for the Builder, in order:

| Chain | Criteria | Next step |
|---|---|---|
| Installation to first start of the new disk | R01 | Land #1792, then a trial from medium to desktop in one VM. |
| First account and start at the sign-in screen | B02 | #1741 in the product image. |
| Internal disks of common computers | H06, R01 | Containment of device memory access ([#886](https://github.com/BaryonOS/BaryonOS/issues/886)) before the NVMe driver may leave the virtual machine (#1755). |
| Endurance on the complete image | R02 | A series of intensive runs under the plan in [#1629](https://github.com/BaryonOS/BaryonOS/issues/1629). |

Owner levers that block acceptance regardless of engineering: physical
reference hardware (H02, H03, H04, H05, H06, U02, R02), the external security
review (B05), the final human evaluation (U06), release signing (B04) and the
A03 session-principal hold.

Start from freshly fetched main, AGENTS.md and the current handoff. Use one
writer per branch or shared file and continue independent work while checks run.
Proposals remain proposals; emulation is not physical evidence.
