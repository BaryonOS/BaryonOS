# Wired network card (Intel 82574L)

Library for the network card 82574L (PCI 8086:10d3), which QEMU offers as `e1000e`. **Nothing uses
it yet:** there is no kernel part, no driver process and no trial with Baryon OS. It follows the
[driver isolation boundary](../../docs/drivers/DRIVER-ARCHITECTURE.md#driver-isolation-boundary):
the driver is to be a process from its first version, and does not start without an IOMMU.

The code was written from Intel's data sheet (revision 2.5, April 2009) and specification update
(revision 4.1, February 2020). No code of another driver was used. The chip is from 2008. The I219
in newer computers is another chip, with its own data sheet, and is not supported.

## Two halves

| Half | Runs in | Has |
|---|---|---|
| `Control` | Kernel | All registers: reset, address, ring places, settings, link state |
| `Rings` | Driver process | The ring page and the buffers. It asks the kernel for two things: move the tail of a ring, and the link state |

The process gets no register. The register at 0x102c writes the permanent memory of the card
without any check (data sheet, EEWR), and others reach the flash and the link chip. A taken-over
driver with a mapping could change the card for good, which no reset and no IOMMU undoes. Many
registers also answer at a second offset, so a list of forbidden offsets would not be enough.

## Use

1. Kernel: `Control::begin_reset`, then `quiet` until true. Then, and after any error, bus mastering
   off and read back. `reset`, then `reset_acknowledged` until true. After an error the card stays in
   quarantine and its pages are never used again.
2. Kernel: all pages of the pool to zero, IOMMU domain active, `Control::start`, bus mastering on.
3. Process: `Rings::start`. Then `received` and `release` for each frame, and `send` and `sent`.
4. Kernel: for each frame that the process reports, `received_frame`, then the copy. For each frame
   to send, the copy into the transmit page before the process calls `send`.
5. At the end of the process, whatever the reason: step 1 again, and a new `Rings`.

Pages: one with both rings, eight for receiving, one for sending. The card needs to write the first
nine and to read the first and the last.

## Limits

| Subject | Limit |
|---|---|
| Frame | 14 to 1,514 bytes, in one buffer |
| Receive ring | 16 entries, of which the card has 15 |
| Transmit | One frame at a time |
| End of the memory requests | 100 ms |
| Reset | 1 s |
| Off | Interrupts, checksum help, splitting, VLAN tags, pause frames, groups, wake, every-address mode |

`sent` means that the card has taken the frame, not that it is on the cable. So the kernel must
reset the card at every loss of the link, or an old frame can be sent when the cable returns.

## Evidence

| Checked | Where |
|---|---|
| Descriptors, lengths, tails, addresses and registers that cannot be right; a card that is gone or does not answer; random memory | `tests/malformed.rs` |
| Frames both ways around both rings, address filter, full ring, cable out and in, replacement, no bus mastering | `tests/qemu.rs`, on the emulated card (`--ignored`) |

**Not shown:** anything on a real card. The emulator does not show the wait for the link, the
settings against known faults of the chip, the loading of the start values, the timing of the
write-back, or management firmware. The data sheet contradicts itself on the write-back of one
received frame at a time (RXDCTL), which only a real card can settle. The
link chip is left as the firmware and its own start values set it. Erratum 25 (about 1 in 30,000
frames lost) has no repair here; the repair turns off a power saving or changes the permanent memory.
Without an IOMMU a wrong address in a descriptor reaches any memory.
