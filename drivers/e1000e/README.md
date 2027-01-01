# Wired network card (Intel 82574L)

Library for the network card 82574L (PCI 8086:10d3), which QEMU offers as `e1000e`. **Nothing uses
it yet:** there is no kernel part and no trial with Baryon OS. This one driver is to run in the
kernel, behind the existing network broker, and does not start without an IOMMU. The kernel has to
write the descriptors itself, so a driver process would only read status words. Frame content goes
to the network service, which is a process.

The code was written from Intel's data sheet (revision 2.5, April 2009) and specification update
(revision 4.1, February 2020). No code of another driver was used. The chip is from 2008. The I219
in newer computers is another chip, with its own data sheet, and is not supported.

## Registers

No process gets a register or a ring. The register at 0x102c writes the permanent memory of the card
without any check (data sheet, EEWR), and others reach the flash and the link chip. Whoever has them
can change the card for good, which no reset and no IOMMU undoes. Many registers also answer at a
second offset, so a list of forbidden offsets would not be enough. The library uses four register
pages and not the one with 0x102c.

## Use

1. `Card::begin_reset`, then `quiet` until true. Then, and after any error, bus mastering off and
   read back. `reset`, then `reset_acknowledged` until true. After an error of these calls the card
   stays in quarantine and its pages are never used again.
2. All pages of the pool to zero, IOMMU domain active, `start`, bus mastering on, `open`.
3. Call `link` regularly. `received` gives the place of a frame: copy it, then `release`. Each call
   looks at one descriptor, so the caller decides how much work a flood can cost.
4. If `can_send`, copy a frame into the transmit page and call `send`, then `sent` until true.
5. After an error that closes the card (`link` then fails too): step 1 again. No call waits by
   itself, except `reset`, for 10 microseconds.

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

`sent` means that the card has taken the frame, not that it is on the cable. So every loss of the
link closes the card until a reset, or an old frame can be sent when the cable returns. The card
remembers a change until it is read, so a loss between two calls counts too. A frame that the card already holds can
still go out between the return of the cable and the next call; nothing here can prevent that.

## Evidence

| Checked | Where |
|---|---|
| Descriptors, lengths, tails, addresses and registers that cannot be right; a card that is gone or does not answer; random memory | `tests/malformed.rs` |
| Frames both ways around both rings, address filter, full ring, cable out and in, reset, no bus mastering | `tests/qemu.rs`, on the emulated card (`--ignored`) |

**Not shown:** anything on a real card. The emulator does not show the wait for the link, the
settings against known faults of the chip, the loading of the start values, the timing of the
write-back, or management firmware. The data sheet contradicts itself on the write-back of one
received frame at a time (RXDCTL), which only a real card can settle. The
link chip is left as the firmware and its own start values set it. Erratum 25 (about 1 in 30,000
frames lost) has no repair here; the repair turns off a power saving or changes the permanent memory.
Without an IOMMU a wrong address in a descriptor reaches any memory.
