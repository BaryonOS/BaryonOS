# Parts list for the R02 and U02 physical measurements (2 December 2026)

**No purchase is authorised by this list.** The project owner gives or refuses
permission per item (owner decision O4, #667 issuecomment-7342147227). Existing,
borrowed or refurbished items are preferred (decision O1). Every candidate type must be
checked against its manufacturer datasheet for the stated requirement before purchase;
a part that cannot be shown to meet its requirement is not suitable. No item may need a
network connection, a cloud account or vendor telemetry.

Cost classes (EUR, indicative, per item, excluding shipping): **C0** already available
or zero cost; **C1** under 25; **C2** 25 to 100; **C3** 100 to 500; **C4** above 500.

| # | Item | Requirement (must be demonstrable) | Candidate type | Class | Needed for | Permission |
|---|---|---|---|---|---|---|
| P1 | Microcontroller board with native USB device port | USB HID keyboard and mouse device; free-running timer with 1 µs resolution; at least 2 interrupt-capable GPIOs; open toolchain | RP2040- or RP2350-based board (full-speed USB, 1 ms polling); alternative: a board with high-speed USB (125 µs polling) | C1 (C2 for high-speed) | input side and clock of the rig | per item |
| P2 | Light sensor front end | 10 to 90 % rise time at most 100 µs at the chosen gain; output into a comparator with adjustable threshold and hysteresis | silicon PIN photodiode with a transimpedance amplifier and comparator, or an integrated light-to-voltage sensor with a documented response time | C1 | display side | per item |
| P3 | Opaque sensor hood and mount | blocks ambient light; holds the sensor without pressure on the panel; removable without residue | 3D-printed or foam hood with low-tack mount | C0 or C1 | display side | per item |
| P4 | Reference LED and passives | LED switched directly by an MCU GPIO; resistors, breadboard, wires | standard components | C0 or C1 | calibration C1 and C2 | per item |
| P5 | Local logging | stores records without any network | microSD breakout and card (preferred), or a USB-to-serial adapter for an owner-designated isolated logging computer | C1 | logging | per item |
| P6 | Logging AC power meter | true power; accuracy ±1 % of reading or ±0.5 W, whichever is larger, in 10 to 300 W; at least 1 sample per second; local data export only | bench power analyser with local USB or serial export; consumer plug meters usually do not state this accuracy and are then not suitable | C3 | energy and idle power (section 5) | per item |
| P7 | Display for RC-1 | known actual refresh rate of at least 60 Hz (120 or 144 Hz optional); no backlight modulation at the measurement brightness (checked by calibration C3); model published as dedicated test hardware | an existing monitor if it passes C3; otherwise a monitor documented as flicker-free | C0, or C3 if purchased | latency and frame pacing | per item |
| P8 | Removable boot medium | USB mass storage for the signed image (decision O3) | USB flash drive dedicated to testing | C1 | cold starts, install transport | per item |
| P9 | Isolated test storage | designated, empty, dedicated test drive for install/wipe and integrity data; never a user disk | dedicated SSD or USB drive used only for tests | C2 | cold-start integrity, 24-hour run, R01 | per item |
| P10 | Power-cycle relay (optional) | MCU-driven relay or optocoupler in parallel with the front-panel power switch, removable, no change to the mains side | low-voltage relay or optocoupler module | C1 | automating the 100 cold starts | per item, plus permission for the physical modification |
| P11 | Oscilloscope (optional) | at least 2 channels and 10 MHz bandwidth, to cross-check calibration C1 and C2 | borrowed bench oscilloscope | C0 if borrowed; C3 if bought | independent check of the rig | per item |
| P12 | RC-1 reference computer | identified by H under decision O1 (Intel, preferably existing, borrowed or refurbished) | not chosen by R | H states the class | everything | per item |

**Minimum set** for input-to-display and frame pacing: P1 to P5 and P7 (classes C0 to
C1 except P7). **Energy** adds P6. **Cold starts and the 24-hour run** add P8 and P9;
P10 only if the owner prefers automation to pressing the power button 100 times.

Rig firmware, its host tests and the sanitiser are project code written by R; they need
no purchase.
