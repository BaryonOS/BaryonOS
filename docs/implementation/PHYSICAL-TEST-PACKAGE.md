# Physical test package

**Status:** collection and protocol index, version 1, 9 December 2026. No step in
this package has been executed. Every criterion that needs physical evidence stays
open until its step has run and its evidence has been accepted.

**Owner:** Specialist H, under the owner decision of 9 December 2026
([#667 c7547262867](https://github.com/BaryonOS/BaryonOS/issues/667#issuecomment-7547262867)).

## Purpose and rules

Physical tests are deferred until BaryonOS is technically ready for them to be
meaningful. Until then, software, host and QEMU testing is used to the fullest
extent, and every future physical step is collected here as one package. The
package separates **required acceptance measurements** from **optional diagnostic
experiments**. Optional experiments never count as acceptance evidence.

The following rules apply to every step:

1. The project owner is asked for physical help only when that help resolves a
   concrete development or acceptance blocker. Requests are bundled (see
   [Bundled owner request](#bundled-owner-request)); there are no separate requests
   per preparatory measurement.
2. Physical-only criteria are not weakened and are not accepted on virtual
   evidence. Missing physical evidence does not delay other development.
3. Only a dedicated test computer is a reference configuration (RC-1, RC-2). The
   project owner's daily personal computer is never one
   ([HARDWARE-TARGETS.md](../drivers/HARDWARE-TARGETS.md), isolation section).
   Only disposable test disks and removable media are written.
4. Only TEST keys are used. No production key, production NV state or owner
   authorisation value enters a step, a log or a prompt.
5. Public evidence follows the publication allowlist: no MAC addresses, serial
   numbers, device identifiers, network prefixes or addresses, router identities,
   hostnames, usernames or local paths. Device identifiers include a TPM's
   endorsement key, its certificate, any value derived from them, and the TPM
   vendor or firmware version string. Device models stay out of public text.
   Physical evidence is published only signed and owner-approved
   ([HARDWARE-TARGETS.md](../drivers/HARDWARE-TARGETS.md), publication allowlist;
   `docs/drivers/physical-protocols.json`, sanitisation).

## Shared preconditions

No physical step starts before these preconditions hold. They are listed once so
that the bundled owner request covers them together.

| ID | Precondition | Source | State on 9 December 2026 |
|---|---|---|---|
| G1 | `OD-HW-TARGETS`: a concrete RC-1 is named and approved; RC-2 later | [DECISIONS.md](../DECISIONS.md), OD-HW table | Open: direction only (Intel RC-1 first) |
| G2 | `OD-HW-SIGNERS`: the separate hardware-evidence key is registered | DECISIONS.md | Policy decided; registration is an owner action |
| G3 | `OD-HW-FAMILIES` and `OD-HW-POWER` recorded as decided | DECISIONS.md | Partially decided (USB mass-storage install, power-button wake) |
| G4 | An image signed with TEST keys whose profile passes the matching QEMU gate | Each protocol's `preconditions` | Per step |
| G5 | An accepted `HW-INV` record of the target, including the DMAR result | `HW-INV` in `physical-protocols.json` | Blocked by G1 |
| G6 | DMA containment for every physical device driver that performs DMA | K-R1 (#886); [DRIVER-ARCHITECTURE.md](../drivers/DRIVER-ARCHITECTURE.md) | Design not yet written |
| G7 | The firmware loads the UEFI loader image so that it ends at or below 1 GiB. The loader refuses a loaded image that ends above `ADDRESS_LIMIT` (`1 << 30`, `crates/boot-protocol`) and stops with `M1:FAIL:IMAGE_RANGE`, which would block every physical boot, H-R1 included | `boot/loader/src/main_default.rs` loaded-image check; R input on #929 | Open: not checked on RC-1 firmware; needs a loader change or a recorded RC-1 result before phase 1 |

## Execution phases

The phases order the steps by dependency. A later phase may start only when the
steps it depends on have passed.

1. **Platform.** `HW-INV`, then `H02-USB`, `H03-AV`, `H04-NET`, `H05-S5`, `H05-S3`
   and `R03-INSTALL`.
2. **Security platform.** B-R1 to B-R4 (entropy, TPM, Secure Boot, update and
   recovery).
3. **Product.** P-R1 to P-R4, B-R5, the integrated HW-FR pass (FR-R01) and the U06
   human evaluation.
4. **Endurance and performance.** R-R1 and R-R2 (`R02-PERF`, FR-R02).

## Required acceptance measurements

"Ready when" names the virtual or host state that must exist before the physical
step is worth running. Protocols marked *to be written* are written by the owning
track once that state exists.

### Track H: hardware platform

The machine-readable protocols are in
[`docs/drivers/physical-protocols.json`](../drivers/physical-protocols.json). The
matrix is [`docs/drivers/hardware-matrix.json`](../drivers/hardware-matrix.json).

| ID | Criterion | Physical step | Protocol | Ready when |
|---|---|---|---|---|
| H-R1 | H06, FR-H03, FR-R03 | Read-only native hardware inventory of RC-1 | `HW-INV` v3 | G1–G4 |
| H-R2 | H02, FR-H01 | USB keyboard and mouse through native xHCI and USB-HID | `H02-USB` v2 | H-R1; reference controller admitted beyond the QEMU allowlist; also on a desktop with a PS/2 controller and no PS/2 keyboard, and on a laptop without a USB keyboard |
| H-R3 | H03, FR-H02 | UEFI GOP framebuffer output and HD Audio playback within the H03 budgets | `H03-AV` | H-R1; H03 PCM path passes natively |
| H-R4 | H04, FR-H03, FR-N01 | Wired Ethernet link and bounded exchange with an isolated test peer | `H04-NET` | H-R1; G6 for the NIC |
| H-R5 | H05, FR-S04 | Native ACPI S5 power-off | `H05-S5` | H-R1 |
| H-R6 | H05, FR-S05 | Native ACPI S3 sleep and power-button wake | `H05-S3` | H-R5 |
| H-R7 | R01, FR-R03 | Installation onto and recovery from a disposable removable target | `R03-INSTALL` | H-R1; install transport per G3 |
| H-R8 | H06 | The documented hardware matrix on at least two distinct reference configurations | `hardware-matrix.json` | H-R1 to H-R7 on RC-1; RC-2 named |

Wi-Fi, Bluetooth and GPU acceleration remain part of H04, H03 and H06 acceptance.
Their protocols are written when `OD-HW-FAMILIES` fixes their scope; no acceptance
condition is removed.

### Track B: security platform

Source: Specialist B, 9 December 2026, from FULL-TEST-RELEASE rows FR-B01 to
FR-B05 and FR-O05. All steps use a disposable test machine and test disk.

| ID | Criterion | Physical step | Ready when |
|---|---|---|---|
| B-R1 | FR-B01 (B01, B02) | Native entropy broker with the profile's physical source: source used, health test, fail-closed behaviour when the source is absent or stuck (no silent fallback), and a key create, seal, recover and revoke cycle | Native physical RNG support exists. Until the native broker has a physical-source path, B-R1 stays not started; a recorded refusal is not entropy evidence. |
| B-R2 | FR-O05 (B02, REL-05 S7) | Physical TPM 2.0 over CRB: the equivalent of the `normal` and `absent` TPM cases; S7 anchor read, compare-and-extend, ambiguous extend and revoke-after-submit on a dedicated TEST NV index; the absent-TPM case halts until recovery. Persistent authenticated volume: seal, cold reopen, and refusal of tamper, replay and rollback. | B02 items 1–4 pass natively in QEMU. Needs an owner-approved test TPM and a recorded reset route, because the step writes persistent TPM NV state. The reset route is a TPM clear through firmware to a known state before the first and after the last step, so no TEST NV index or lockout state outlives the run. Before and after each boot, only the public state that the swtpm runner records is kept: permanent flags, lockout counter, the TEST NV index's public area and the anchor value (rule 5). |
| B-R3 | FR-B02 (B04) | Secure Boot chain: enrol TEST anchors in custom mode with a recorded reversal route; boot the TEST-signed image; refuse a modified kernel, a modified image, a bad signature, an unknown key, a rotation and a trust failure | B04 items 1–3 pass in QEMU. Changes firmware key state, so the owner approves that machine. Before any enrolment: verify and record the reversal route (restore factory keys) on that machine; prefer a machine whose display and storage need no signed option ROM; if an option-ROM certificate must stay in `db` for the machine to start, record `db` and `dbx` by hash, and use an unknown key that is provably absent from `db`. The TEST chain negatives are unchanged. |
| B-R4 | FR-B03 (B03) | Signed update from slot A to slot B on the physical disk; power cut at every critical phase; downgrade refused; recovery boot to the previous valid slot; user data preserved | Native update and recovery boot pass in QEMU; H-R5 |
| B-R5 | FR-B04 (B06) | The applicable LP scenarios on physical hardware with whole-scenario egress capture on wired Ethernet: no telemetry, no silent cloud or relay fallback, local AI with no network authority (HW-AI) | B06 items 1–4 pass natively; H-R4. The capture is taken inline or at the isolated test peer, so every frame the test computer sends is captured. Only a sanitised summary (destination classes, counts, verdict) is published; the raw capture stays private under the signed-evidence rule. |

### Track K: kernel

| ID | Criterion | Physical step | Ready when |
|---|---|---|---|
| K-R1 | H06; FR-K02 at the HW-FR level | Real IOMMU DMA containment (#886): device DMA outside the permitted domain produces an IOMMU fault and no memory write, plus a red control run with the IOMMU disabled. The same protocol covers AMD-Vi and VT-d. | K's #886 design exists; K then writes the protocol. Required for every AMD reference target in the supported matrix, otherwise optional; a candidate step until the protocol exists. |

### Track P: NAS and pairing

Source: Specialist P, 9 December 2026 (HANDOFF P, #592 c7547325314). Two dedicated
test computers in the client and NAS roles, connected by wired Ethernet. Rows
FR-P01 to FR-P04 of [FULL-TEST-RELEASE.md](../FULL-TEST-RELEASE.md) define the
cases; [NAS-SHARING-AND-INTERNET.md](NAS-SHARING-AND-INTERNET.md) defines the
contract.

| ID | Criterion | Physical step | Ready when |
|---|---|---|---|
| P-R1 | FR-P01 | Pairing between the two computers, with identity negatives (incorrect peer; old, reused and expired invitation) | FR-P01 passes on VM-FR with a test NAS; H-R4 on both computers |
| P-R2 | FR-P02 | Encrypted NAS storage with a cable pull during transfer; no plaintext on the NAS disk | FR-P02 on VM-FR |
| P-R3 | FR-P03 | Offline edit, interrupted upload and a NAS power cycle; no silent data loss | FR-P03 on VM-FR with multiple test clients |
| P-R4 | FR-P04 | Offer, revoke, evict and quota enforcement after a reboot | FR-P04 on VM-FR |

### Track U: user environment

| ID | Criterion | Physical step | Protocol | Ready when |
|---|---|---|---|---|
| U-R1 | U06, FR-U05, FR-R01 | Final human evaluation, including users of assistive technology, on the final FR-R01 image | [U06-USABILITY-PROTOCOL.md](U06-USABILITY-PROTOCOL.md); study kit #767 | A final FR-R01 image exists |

### Track R: release, stability and performance

Source: Specialist R, 9 December 2026
([#564 c7547339404](https://github.com/BaryonOS/BaryonOS/issues/564#issuecomment-7547339404)).

| ID | Criterion | Physical step | Protocol | Ready when |
|---|---|---|---|---|
| R-R1 | R02, FR-R02 | Input-to-display latency on the approved desktop reference configuration, with a method of 1 ms uncertainty or better (O4). A smartphone camera does not meet O4. | [r02-physical-protocol-20261202/PROTOCOL.md](../verification/r02-physical-protocol-20261202/PROTOCOL.md); `R02-PERF` | G1; measurement rig per [PARTS.md](../verification/r02-physical-protocol-20261202/PARTS.md) |
| R-R2 | R02, FR-R02 | 100 cold boots plus the endurance series ([decision](../decisions/ADR-ENDURANCE-SERIES-20261222.md)) of combined shell, browser, suite, NAS and local-AI load (HW-FR); the physical tier of R02 | PROTOCOL.md §6 as amended by the #749 preregistration | H-R7, G6, a stable final image, #749 fully frozen, and the VM-FR run passed first |
| R-R3 | FR-R01 | The daily product as a whole on the final image on the HW-FR and HW-AI profiles (the integrated HW-FR pass below) | FULL-TEST-RELEASE FR-R01; *to be written* by R once a final image exists | The VM-FR and VM-AI profiles pass first |

FR-R04 has no separate physical step: its hardware release profiles are covered by
R-R3.

### Integrated HW-FR pass

Every row of the [FULL-TEST-RELEASE acceptance matrix](../FULL-TEST-RELEASE.md#acceptance-matrix)
that lists evidence level H runs on the HW-FR (or HW-AI) profile. That run is part
of R-R3 on the final image, not a separate step per row. The tables above list only
the steps that need a dedicated physical action, rig or configuration beyond that
pass.

## Optional diagnostic experiments

These experiments help development. They are never acceptance evidence and never
replace a required step.

| ID | Track | Criterion | Experiment | Condition |
|---|---|---|---|---|
| B-O1 | B | FR-B05 (B05) | Physical run of only those invariants the external reviewer selects as hardware-dependent, for example DMA or IOMMU containment | Becomes required only if the reviewer requires it, and then for FR-B05 only; a selected DMA or IOMMU invariant inherits G5 and G6 |
| B-O2 | B | B01 | Throughput and health-test statistics of virtio-rng compared with the physical source | Diagnostic only |
| N-O1 | N | R75 row 1 | IPv6 interoperability on a wired home router: router advertisement, an RFC 7217 global address, RDNSS, one DNS lookup and one HTTP fetch | After the virtual proof and H-R4. No prefix, address or router identity is published. |
| N-O2 | N | N03 | One N03 TLS1 session to a paired NAS peer over the physical LAN, plus one revoked-peer refusal | After P-R1. Redacted counts and PASS markers only. |
| L-O1 | L | L01-R6 | Bounded resources on reference hardware: latency per task, peak AI memory and cancel time, with zero egress | After L01-R5 |
| P-O1 | P | FR-P05 | Adding a device and rotating or recovering user keys between the two physical computers | After P-R1 to P-R4 |
| P-O2 | P | FR-P06 | Optional external ciphertext storage reached over the physical network | After P-R2 |
| U-O1 | U | U02 | Input and focus cross-checks on a physical display | After H-R2 and H-R3 |
| U-O2 | U | U04 | Accessibility cross-checks (scaling, contrast, reduced motion) on a physical display | After H-R3 |
| R-O1 | R | R02 (provisional) | Smartphone high-speed clips: verify the true capture rate, then provisional input-to-display benchmarks (±2–3 ms, k = 2) | Never acceptance evidence |
| R-O2 | R | FR-R01, FR-R02 | Webcam liveness monitoring during long runs (60 fps; not for latency) | During R-R2 |
| R-O3 | R | R02 (provisional) | Relative A/B energy comparison with metering smart plugs, through a local API on an isolated network only | Relative only; no absolute accuracy claim |

## Track inputs

| Track | Input on 9 December 2026 |
|---|---|
| A | None: A02–A04 have no physical steps |
| B | B-R1 to B-R5, B-O1, B-O2 |
| CI | None |
| G | None: G has no physical steps |
| K | K-R1 (criterion confirmed; protocol follows the #886 design) |
| L | L-O1 |
| N | N-O1, N-O2 (N01–N04 acceptance is virtual) |
| P | P-R1 to P-R4, P-O1, P-O2 |
| R | R-R1 to R-R3, R-O1 to R-O3; shared precondition G7 (loader `IMAGE_RANGE`, #929) |
| S | None: S09 runs on host and QEMU. Storage rows FR-O01 to FR-O08 run in the integrated HW-FR pass; FR-O08 writes a physical target only after specific authorisation. |
| U | U-R1, U-O1, U-O2 |

A track proposes a change by message to Specialist H or by a comment on #564. H
records it here in a new version of this file.

## Equipment classes

Only classes are recorded. Models and identifiers stay out of public text.

- Two dedicated x86-64 test computers (RC-1 first; the second also serves as the
  NAS role for P-R1 to P-R4 and later as RC-2), each with a disposable test disk.
- A TPM 2.0 device that the owner approves for TEST NV writes (B-R2).
- Disposable removable USB media for installation (H-R7).
- An isolated wired Ethernet segment with a test peer and egress capture (H-R4,
  B-R5, P-R1 to P-R4).
- A USB keyboard and mouse, a display and an audio output with capture (H-R2,
  H-R3).
- The R02 latency rig with an uncertainty of 1 ms or better (R-R1).
- A controlled way to cut power to the test computer (B-R4, P-R3, R-R2).

## Bundled owner request

This request has **not** been sent. It is sent once, as one message, when phase 1
is technically ready and a step is blocked only by these items:

1. Name and approve RC-1 (G1); later RC-2 and the second computer for the NAS role.
2. Register the hardware-evidence signing key (G2).
3. Approve firmware key changes and TEST NV writes on the chosen machine (B-R2,
   B-R3).
4. Provide the equipment classes above and operator time windows for each phase.
5. Approve publication of each signed evidence bundle against the allowlist.

## Maintenance

Specialist H owns this file. Each change records the date, the input and the
affected IDs. A step moves from this file into acceptance only through the normal
evidence and review route in [PROGRESS.md](../PROGRESS.md).
