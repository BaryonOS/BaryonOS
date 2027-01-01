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

`Session` does all of this. The caller gives it registers and memory (`Hardware`) and the way of the
card to memory (`Access`: PCI command register and IOMMU), and calls it once per tick.

1. All pages of the pool to zero and bus mastering off. `start`, then `tick` on every tick of the kernel. No call waits, except for 10 microseconds after
   the reset bit.
2. `link` tells whether the cable works: unknown until the card says so, for at most 5 seconds.
3. `received` gives the place of a frame: copy it, then `release`. Each call looks at one
   descriptor, so the caller decides how much work a flood can cost.
4. If `can_send`, copy a frame into the transmit page and call `send`, then `sent` until it is no
   longer `Waiting`. Without that last answer there is no next frame.
5. `close`, and `closed` when the card is reset and cannot reach memory. `start` may follow. After an
   error of `received` or `sent` the caller closes; the next tick does it otherwise.

**A lost link** closes the card and starts it again after a pause: 1, 2, 4 and so on up to 30
seconds, and 1 second again after a link that held for a minute. It is never off for good. `link`
stays false until the new link, however short the loss was, and a frame under way ends as `Unknown`.

**What fails for good** is a card that does not end its requests, does not reset, or does not take
its settings, a card that is gone or that left its pages, and a way to memory that does not open or
close. Then the way is closed, or at least both halves of it were tried, and the card stays off until
the computer restarts.

The order is the one of the data sheet: the card ends its own requests, bus mastering goes off and
the IOMMU closes, the reset, the settings and rings, the IOMMU opens and bus mastering goes on, and
then the card gets its buffers.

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

`Taken` means that the card has taken the frame, not that it is on the cable. So every loss of the
link closes the card until a reset, or an old frame can be sent when the cable returns. The card
remembers a change until it is read, so a loss between two calls counts too. A frame that the card
already holds can still go out between the return of the cable and the next call; nothing here can
prevent that.

## Evidence

| Checked | Where |
|---|---|
| Descriptors, lengths, tails, addresses and registers that cannot be right; a card that is gone or does not answer; random memory | `tests/malformed.rs` |
| Order of start and stop, pauses after a lost link, a frame under way at that moment, every failure, a stop or start in the middle | `tests/session.rs` |
| Frames both ways around both rings, address filter, full ring, cable out and in, reset, no bus mastering | `tests/qemu.rs`, on the emulated card (`--ignored`) |

**Not shown:** anything on a real card. The emulator does not show the wait for the link, the
settings against known faults of the chip, the loading of the start values, the timing of the
write-back, or management firmware. The data sheet contradicts itself on the write-back of one
received frame at a time (RXDCTL), which only a real card can settle. The
link chip is left as the firmware and its own start values set it. Erratum 25 (about 1 in 30,000
frames lost) has no repair here; the repair turns off a power saving or changes the permanent memory.
Without an IOMMU a wrong address in a descriptor reaches any memory.
