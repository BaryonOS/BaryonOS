# R02 and U02 physical measurement protocol (frozen method, 2 December 2026)

**Status: frozen method and preregistration; not executed; no evidence.** This file
answers project-owner decision O4 = A of 2 December 2026 (#667 issuecomment-7342147227):
energy measurement, 100 cold starts and a 24-hour stability run on reference
configuration RC-1, input-to-display measurement with a light sensor and timestamped
USB HID input, and only demonstrably suitable methods. It freezes the
`ADR-R02-L1-BUDGETS-20261127` cells that can be frozen without hardware (section 9) and
records the U02 budget agreement between U and R (section 7). Cells that need RC-1 stay
open and block acceptance until H identifies RC-1 and they are frozen in a dated
amendment.

Nothing here authorises a purchase, a physical action or a publication. Every purchase
needs the owner's explicit permission per item (`PARTS.md`). Every physical action needs
the owner, follows the `docs/drivers/physical-protocols.json` baseline forbidden actions,
and uses only explicitly designated, isolated test storage.

Owners: R (method, analysis, rig firmware), U (interaction classes and measurement
points), H (RC-1 identity, physical isolation, protocol registration), K (in-OS
timestamps, idle and memory accounting), B (privacy and security review), owner
(operator, signer, purchases, approvals).

## 1. Scope and claims

- Profile: **physical reference hardware RC-1** (Intel; identity to be supplied by H).
  This is the only profile that can accept the tier 1 latency, refresh, frame-pacing,
  idle-CPU and energy targets (ADR tier 2).
- Measurements: input-to-display latency (U02 classes a to c), frame pacing (class d),
  idle CPU, energy, memory growth, 100 cold starts and a 24-hour combined run (FR-R02).
- A result on RC-1 is evidence for RC-1 only. It is not a claim about other hardware.

## 2. Input-to-display rig

One microcontroller (MCU) is both the input device and the clock for both ends of every
interval, so no clock synchronisation between devices is needed.

- **Input side.** The MCU enumerates on RC-1 as a USB HID keyboard and mouse (boot
  protocol compatible). Its USB descriptor towards RC-1 exposes **only** these HID
  interfaces: no CDC serial, mass-storage, vendor, reset or DFU interface (on RP2040 or
  RP2350 the SDK's USB reset interface is disabled). RC-1, which runs the system under
  test, has no way to reflash or reconfigure the rig. For each sample it reads its free-running microsecond timer
  (`t0`) and arms the HID report in the same critical section. `t0` corresponds to the
  moment a physical key or button would close. The USB polling delay of the host
  controller is therefore part of the measured latency, as it is for a real keyboard,
  and not part of the measurement uncertainty. The MCU reports its USB speed and the
  endpoint polling interval per run.
- **Display side.** A light sensor (photodiode with amplifier and comparator; `PARTS.md` item P2) sits in an opaque hood on the screen region where the expected change
  appears. The comparator output drives an MCU interrupt; the handler reads the same
  timer (`t1`). The threshold is set at 50 % of the luminance step between the
  before and after states, measured per placement during calibration (section 4).
- **Sample.** `latency = t1 − t0`. Each record carries `t0`, `t1`, the stimulus, the
  sensor placement identifier, the expected transition direction (dark to light or
  light to dark) and a validity flag.
- **Logging.** The MCU writes records to a local microSD card (preferred) or to a
  USB-to-serial adapter on an isolated logging computer designated by the owner. It
  never uses a network. RC-1 sees only the HID device. Logging is **one-way**: the MCU
  never forwards bytes that RC-1 originates (HID output and LED reports included) to the
  logger, and the logger accepts only the fixed record format. If the logging computer
  is the owner's personal computer, the binding privacy decision part B item 1 applies:
  separate owner permission per test, no access to personal data, raw logs only in
  private storage.
- **Firmware and flashing.** The rig firmware is project code with a recorded build
  hash. It is flashed only through the physical boot-select route from the
  owner-designated logging computer, never from RC-1. The firmware hash is part of every
  session record.
- **Fixed stimulus set.** The firmware can emit only the frozen interactions of section 7
  (including Alt+Tab and paste) and the S1 and frame-pacing stimuli. It has no
  free-text, programmable key-sequence or other OS-command path.
- **Physical arming.** A switch or jumper on the rig arms it; disarmed, it emits no
  reports. It is armed only after RC-1 shows the desktop marker, so it never sends input
  to firmware or the loader. The rig is unplugged from RC-1 outside sessions and during
  every other physical protocol, is never attached to the owner's personal computer, and
  is labelled as a keystroke-injection device.
- **Stimuli.**
  - **S1, calibrated test surface (diagnostic decomposition).** A TEST-only window
    whose 64 × 64 logical-pixel patch switches between black and white on each input,
    through the normal input, application and compositor path. The measurement image
    freezes clock, timer and banner repaints for S1.
  - **S2, real interface (acceptance).** The real interactions of section 7. The sensor
    covers the element that changes. An interaction whose luminance step under the
    sensor is too small for reliable detection (section 4, calibration C3) is reported
    as **not measurable**, never as passed. A sample starts only after at least 500 ms
    of static luminance under the sensor; a sample with any transition under the sensor
    that the input did not cause is invalid. (The repaint freeze of clock, timer and
    banner content applies to S1 only.)
- **Frame pacing.** A TEST-only surface alternates black and white on every presented
  frame for at least 20 s per configuration. The sensor records each transition; the
  MCU logs every interval.

## 3. Uncertainty budget (bound: at most 1 ms per interval)

Worst-case contributions, added linearly, for intervals up to 1 s (longer intervals
already fail every tier 1 latency target):

| Source | Bound | Basis and demonstration |
|---|---|---|
| Timer quantisation | 1 µs | MCU microsecond timer |
| Oscillator tolerance (≤ ±100 ppm assumed, checked) | 100 µs | C4: MCU timer against the logging computer over 1 h |
| `t0` stamping to report arming | 20 µs | C2: GPIO toggles at both points, measured with the same timer |
| Light detection: sensor rise, amplifier, comparator, interrupt latency, threshold jitter | 300 µs | C1: LED loopback, 99.9th percentile over 1000 trials |
| Backlight modulation and noise | 0 µs if C3 passes; otherwise the placement is refused | C3 |
| **Total bound** | **421 µs** | must stay at most 1000 µs; any calibration above its bound blocks the run |

Not uncertainty but part of the measured latency, and reported with every result: USB
polling interval, display pixel response, scan-out position of the sensor on the screen,
display model and refresh rate.

## 4. Calibration (before every measurement session; recorded with the session)

- **C1, light loopback.** The MCU drives a reference LED in the hood at a timestamped
  instant; the sensor path detects it. Over 1000 trials the 99.9th percentile of
  detection delay must be at most 300 µs. The median delay is reported; it is **not**
  subtracted from results.
- **C2, input stamping.** GPIO toggles at `t0` read and at report arming; the measured
  gap over 1000 trials must be at most 20 µs at the 99.9th percentile.
- **C3, placement check.** For each sensor placement and stimulus: 10 s of the static
  before-state and 10 s of the after-state at the session's brightness. Pass requires
  no threshold crossing during the static periods (no backlight modulation or noise
  trigger) and a detectable step for the stimulus. Brightness is fixed per session.
- **C4, timer rate.** The MCU timer is compared with the logging computer's clock over
  1 h; the measured rate error must be at most ±100 ppm.
- A failed calibration blocks the session. Calibration records are part of the evidence.

## 5. Energy, idle CPU and memory (methods)

- **Energy.** A logging AC power meter between the wall outlet and RC-1 records true
  power at least once per second during the idle window, the cold-start series and the
  24-hour run. It has no network or cloud function. Its stated accuracy is recorded;
  a meter worse than ±1 % of reading (or ±0.5 W, whichever is larger) in the 10 to
  300 W range is not suitable. Reported: mean idle power, energy per workload cycle and
  total energy of the 24-hour run, with display power excluded by measuring RC-1 only.
- **Idle CPU.** Measured inside the OS by kernel accounting (K): the fraction of
  non-idle scheduler time on each CPU over a 10-minute window, starting 5 minutes after
  the desktop is shown with no input. Tier 1 target: at most 1 % of one core.
- **Memory.** At the end of every workload cycle the OS reports committed memory per
  process and in use by the kernel frame allocator (K provides the reporting). After a
  warm-up of 1 hour, the first 5 cycles set the high-water mark. **Persistent growth**
  means any later end-of-cycle value above that mark, per process or for the kernel.
  Tier 1: no persistent growth.

## 6. Cold starts and the 24-hour run

- **Image.** One signed final image, identified by source commit and image SHA-256,
  booted from removable USB media (owner decision O3). No change to firmware settings,
  boot order or Secure Boot keys.
- **100 cold starts.** Each from power off: either the owner presses the physical
  power button, or an MCU-driven relay in parallel with the front-panel power switch
  does it, only if the owner permits that physical modification.
  - **Route to the removable medium.** Each start reaches the USB medium either (i) by
    the owner's manual selection in the firmware's one-time boot menu, or (ii) without
    any input, when RC-1's existing and unchanged firmware boot order already starts the
    removable medium. The boot order is never changed (`OD-HW-BOOT`), and the rig is
    disarmed during boot, so it never sends keys to the firmware. The route is recorded
    per start.
  - **Intervals.** I1: power-on (the power step in the power-meter log, ±1 s) to the
    loader's `BOOT:EBS_OK` serial marker; I1 includes the manual menu selection under
    route (i) and is reported but not budgeted. I2: `BOOT:EBS_OK` to the desktop marker
    (`SHELL_READY` or the image's named desktop marker), from run-relative serial
    capture times. No boot-time budget exists in tier 1; I2 is reported per start.
  - **Pass.** 100 of 100 starts reach the desktop marker and pass the hash check of the
    designated test data on isolated test storage. Every failure is recorded; none is
    retried silently.
- **24-hour run.** The rig injects the combined workload in cycles of fixed length
  for 24 hours. Recorded: every U02 sample, lost-input events (no reaction within 5 s),
  crashes, restarts, end-of-cycle memory, power, and a data-integrity check by hash at
  the end of every cycle and at the end of the run.
- **Combined workload.** The cycle consists of modules. Frozen now: the interaction
  module of section 7 and the storage module (create, edit, save, reopen and hash-check
  one document on isolated test storage). Open until the components exist on the final
  image: network, browser and download, media, app management, NAS and AI modules
  (FR-R01 rows). Each is frozen in an amendment before the first run that uses it.

## 7. U02 budget agreement (U with R)

U02 uses the tier 1 targets unchanged; U supplies the classes and measurement points;
R owns the method. Acceptance requires the physical profile of this protocol.

| Class | Measured interval | Target | Interactions (S2) |
|---|---|---|---|
| (a) regular local feedback | `t0` to the first visible change | p50 ≤ 50 ms, p95 ≤ 100 ms, p99 ≤ 200 ms | key in the calculator; key in a Materiaal text field; Tab focus move in Materiaal; pointer press on a button; pointer click that moves focus between windows |
| (b) light completion | `t0` to the visible finished result | p95 ≤ 250 ms | the finished results of the class (a) inputs; switcher shown; Alt+Tab switch completed; minimised window restored; clipboard paste shown |
| (c) external-I/O action | `t0` to visible feedback, and `t0` to a visible progress indication | both ≤ 250 ms | Materiaal save |
| (d) frame pacing | interval between presented frames | at the active refresh rate (60 Hz base, no cap): median interval within ±5 % of the refresh period; late frames (interval > 1.5 × period) at most 0.1 % of at least 1000 intervals; no interval above 2.0 × period | TEST surface of section 2 |

- Samples: at least 100 valid samples per class, from at least 4 **measurable**
  interactions with at least 25 valid samples each. Interactions that are not
  measurable (section 2) do not count towards the 4 but stay in the report. Classes (a)
  and (b) each need at least one keyboard and at least one pointer interaction
  measured; otherwise the class is not met. Class (c): at least 100 valid samples per
  sensor placement, with feedback and progress indication measured separately.
  Class (d): at least 1000 intervals per configuration. Nearest-rank percentiles over
  pooled samples of one class and configuration (ADR rule 4). No outlier removal.
- Configurations: RC-1's native resolution at 100 % and at 200 % (HiDPI), matching the
  window-session profiles; if the panel is at least 2560 pixels wide, also at its
  native recommended scale. The same targets apply; each configuration is evaluated
  separately.
- Every lost input fails class (a). A class is met only if every one of its targets is
  met with the required sample counts; S1 results never replace S2 results.
- U confirms this section by a GO on the pull request that introduces it.

## 8. Privacy and evidence pipeline (binding owner decision, 2 December 2026)

Conditions 1 to 10 of B's review of this method (#685, 2 December 2026) are written into
section 2 (rig) and this section (pipeline).

1. Execution only on isolated RC-1 hardware, never on the owner's daily computer; no
   network connection of the rig; no self-hosted runner or remote access.
2. Raw data (MCU logs, power logs, serial logs) stays local in private storage.
3. Sanitisation is **default-deny**: the sanitiser emits only the named fields of a
   fixed record schema and drops everything else; it does not redact raw logs. Allowed
   fields: run-relative timings, counts, calibration statistics, image, source and
   firmware hashes, power values, the date (day resolution) and model-level
   specifications of the dedicated test hardware (CPU model, display model, refresh
   rate, resolution, RAM size, firmware vendor and version). Never emitted: anything
   device-unique, explicitly including the display's EDID serial number and manufacture
   week and year, disk and USB serial numbers, SMBIOS UUIDs, MAC and IP addresses,
   hostnames, user names, paths, photos and wall-clock times of day. The schema drops
   EDID-derived fields by name because the OS may log EDID. The sanitiser's tests
   include negative fixtures containing each of these items, and its output must
   contain none of them. B reviews the sanitiser code.
4. A secret and privacy scan runs on the sanitised files.
5. The owner approves publication.
6. The owner signs the sanitised record with the separate hardware-evidence key
   (`ssh-keygen -Y sign ... -n baryonos-hw-evidence`, decision O2). The published
   `allowed_signers` principal is neutral (for example `baryonos-hw-evidence`), never a
   personal e-mail address or name. Records follow the hardware-evidence record schema
   that H defines for the privacy and isolation decision, including its optional `rig`
   object, and are checked by `tools/hw_evidence.py`. The earlier format that publishes
   a raw inventory and serial log is not used for R02 records; the sanitiser's fields are
   written against H's published schema.
7. Publication goes into a new `docs/verification/r02-physical-*-YYYYMMDD/` directory.
   No automatic upload exists at any step.

## 9. Cell status (ADR-R02-L1-BUDGETS rule 1)

| Cell | Status | Owner |
|---|---|---|
| Input-to-display method and uncertainty bound | **frozen** (sections 2 to 4) | R |
| Percentile definition and minimum sample counts | **frozen** (ADR rule 4; section 7) | R |
| Frame-pacing method | **frozen** (section 2) | R |
| Energy method | **frozen** (section 5) | R |
| Idle-CPU method | **frozen** (section 5); kernel accounting not yet implemented | R; implementation K |
| Memory budget | **frozen**: no new end-of-cycle high-water mark after warm-up (section 5); reporting not yet implemented | R with U; implementation K |
| Combined workload | **partly frozen**: interaction and storage modules; other modules open (section 6) | R with U |
| U02 classes and targets | **frozen** pending U's GO (section 7) | U with R |
| RC-1 identity, display, resolution, refresh rates | open | H with owner |
| Energy budget value | open: frozen before the first energy measurement, never derived from RC-1 results under this OS | R with owner |
| Purchases | open: per item (`PARTS.md`) | owner |
| Rig firmware and host tests | open (to be written; project code) | R |
| Registration in `docs/drivers/physical-protocols.json` | open | H |

A changed frozen value requires a dated amendment in a new directory before the
measurement that uses it, and may never relax a target.

## Sources

- #667 issuecomment-7342147227 (owner decisions O1 to O7 and the binding privacy decision, recorded by G).
- `docs/DECISIONS.md`: `ADR-R02-L1-BUDGETS-20261127`, `ADR-H-AUDIO-HW-OWNER-20261127`.
- `docs/drivers/physical-protocols.json` (baseline forbidden actions, record fields, signing).
- `docs/FULL-TEST-RELEASE.md` (FR-R02).
- `docs/verification/r02-u02-protocol-20261202/PROTOCOL.md` (#681, the KVM diagnostic counterpart).
