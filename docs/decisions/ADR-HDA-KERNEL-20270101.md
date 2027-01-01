# ADR-HDA-KERNEL-20270101 — Playback over Intel HD Audio from the kernel

**Status:** Proposed for virtual machines, in the test images `native-hda`, `native-hda-beside` and `test-h03-audio-hda` only. No product image contains it, and nothing here was tried on hardware.

## Context

Until now the kernel could only play through the sound device of a virtual machine. Most computers have a controller after the public Intel HD Audio specification. `drivers/hda` judges everything that such a card says, without `unsafe` and without a kernel. This record is about the part in the kernel: memory, registers and time.

**Decision:** The kernel drives the card itself, as it does the USB controller and the disk. It plays and never records.

- **No IOMMU, no sound.** There is no exception for a virtual machine. The card gets seven pages: it writes one, with the answers of the codecs, and only reads the other six.
- The entry in the IOMMU opens right before bus mastering goes on and closes right after it went off. After an error or a stop the card loses its registers too and does not start again before the computer restarts.
- **What the card does wrong is refused and not recorded.** The IOMMU has one short list of faults for all devices, and a full list closes the disk and USB, because a lost record can be one of theirs. A card that the computer can do without must not have that power. The driver still notices: the answer or the sound does not come.
- Interrupts stay off in all three forms, and the kernel looks at every tick. A tick does at most two steps of the driver and never waits for the card.
- One controller on bus 0, and one page of registers. The kernel refuses a card for which the firmware reserves memory, one whose registers touch something else, and a computer with two controllers.
- The card may not pass the caches of the processor by ("No Snoop" off, read back).
- **A computer that stops also stops the sound.** The card goes round its ring by itself and would repeat the last 80 ms for ever. So the end after a fault, the power-off and the restart first turn off the stream and bus mastering, in two writes, without a wait and without the state of the driver. The driver is out from then on. An image with a disk does this before it stops the disk, which takes time. An image that also records how a run ended must do it before that record.

## Limits

- After a plug goes in or out, the sound of the test service stays off: nothing opens the output again. A service for a product has to do that. No trial changes a plug in the kernel.
- A built-in device on bus 0 can use the number of another one. A hostile card could so reach the pages of the disk. A physical computer therefore needs its own approval from the project owner.
- An AMD IOMMU has other bits for "record nothing". Until the kernel sets them, there is no sound behind one.
- A card that writes to the addresses of interrupts is refused, and that is recorded whatever the entry says. Such a card can still close the disk and USB. This comes from the specification and is not tested: QEMU reports nothing about such a write of its sound card, so a trial would pass whatever the kernel does.
- Without free memory for its entry the card stays off, and the disk and USB that already have theirs go on. Its place in the IOMMU stays taken until the next start. An error of the IOMMU itself while the card gets its entry still ends the use of the whole IOMMU. So the sound comes after the disk and USB.
- A kernel that hangs without a fault turns nothing off. The last 80 ms of sound repeat until the watchdog restarts the computer, or for ever without one.
- Controllers behind a bridge, older computers with a second controller for the screen, and sound over USB, SoundWire or I2S are not covered.
- Only a test process plays through this, with the calls 0xC0 and 0xC1 that virtio-snd has. They do not name the card, so sound over USB can come behind them later. The service for a product comes in a later step.

## Verification

`python3 -B tools/build.py --kernel-feature native-hda` and `python3 -B tools/run_hda.py`: fifteen cases, each in a virtual machine of its own, in the job `native-xhci`. The recording of QEMU must hold the sound frame by frame.

| Case | What it shows |
| --- | --- |
| `normal`, `recorded` | All of the sound, once and in order. With faults recorded there are none |
| `no-iommu`, `no-device`, `two-cards` | No sound, and the start goes on |
| `used` | A card that the firmware left running is taken over |
| `silent-codec` | The first codec never answers; the second one plays |
| `astray`, `astray-recorded` | The card writes to a page of the kernel: the page does not change. The second case shows that the IOMMU does record this when asked |
| `halfway`, `stays-on` | A stop in the middle; and a card that does not confirm it, which loses its pages all the same |
| `cut-early` | A card that is cut off while it starts does not come back at the next tick |
| `fault`, `power-off`, `restart` | The sound ends within the periods that were sent, and nothing repeats in the 300 ms after it |

`native-hda-beside` has the same card with an NVMe disk and a USB keyboard behind one IOMMU. Eleven cases in `tools/run_nvme.py`, the first three below with sectors of 512 and of 4096 bytes:

| Case | What it shows |
| --- | --- |
| `sound` | The disk reads after every tick of the sound and USB works; all of the sound comes out once and in order. A disk that is slow on the host can cause whole periods of silence in between, and the kernel counts them |
| `sound-astray` | The card writes to a page of the kernel, and right after that another device fills the only fault record of this IOMMU. The disk reads and writes on, the keyboard works, and neither is blamed |
| `sound-recorded` | The same, but the faults of the card are recorded: a record is lost, and the disk and USB close. This is what "not recorded" prevents |
| `sound-no-memory` | No page is free when the card gets its entry: its entry is closed, its bus mastering is off, and the disk and USB go on |
| `sound-stays-on` | The card does not confirm its stop: it loses its pages, and the disk and USB go on |
| `sound-fault` | A fault halfway the sound, after a write that was not flushed: the sound ends, and the image of the disk holds exactly what was written |
| `sound-power-off`, `sound-restart` | The same moment, in order: silence, then the stop of the disk, then the end. The image holds exactly what was written. No write is under way at that moment. That it survives a cut of the power is not shown here |

`test-h03-audio-hda` has the test service of virtio-snd, unchanged, with this card. Two cases in `tools/run_hda.py`:

| Case | What it shows |
| --- | --- |
| `service-late` | The process sends one period through 0xC1 and then nothing for 200 ms: that period once, silence, and no repeat |
| `service-gone` | The process ends while sound waits: its own first period, and then periods that the kernel sends in its place until the process ends. The register of the stream says off within 100 us, in the same call. After that the card opens again. The recording does not show the moment of the end, and no second service plays |

The IOMMU and the card are those of QEMU. Its codec keeps up to 20 ms of sound, so the trial waits that long before an ordinary stop.

The longest tick took about 30,000 instructions, and the runners refuse more than 50,000, also beside the disk. That says nothing about the time on real hardware. Not tested: an AMD IOMMU, a card with memory reserved by the firmware, one with "No Snoop" on, and that the entry in the IOMMU opens before bus mastering and not after it.

**Rollback:** Remove the features `native-hda`, `native-hda-beside` and `test-h03-audio-hda` with `kernel/src/m2/hda.rs`, `hda_probe.rs`, `hda_service.rs`, `tools/run_hda.py` and its step in `native-xhci.yml`, and the cases with sound in `nvme_probe.rs` and `tools/run_nvme.py`. One change stays, because every kernel with USB or a disk behind an IOMMU has it: a device without memory for its entry no longer ends the IOMMU for the others (`establish` in `iommu.rs`). Nothing is stored on a disk.
