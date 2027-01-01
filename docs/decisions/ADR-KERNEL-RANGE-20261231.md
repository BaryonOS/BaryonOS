# ADR-KERNEL-RANGE-20261231 — The kernel gets 32 MiB less one page

**Status:** Accepted, 31 December 2026, by the Builder role
([decision](https://github.com/BaryonOS/BaryonOS/pull/2507#issuecomment-8267357087), from issue #1717). It changes the
range of ADR-020 in the historical register and the limit of the loader in ADR-KEPT-DISK-FORMAT-20261231.

## Context

The kernel with a separate process for passwords (ADR-SECRET-ENTRY-20261231) ended 18 KB past its range of 16 MiB.
The kernel of the product had 1.1 MiB of that range left.

**Decision:** the range is `[0x02000000, 0x03FFF000)`, and a signed image has at most 32 MiB.

1. **The missing page.** The record of a session is on the page directly behind the range. With a full 32 MiB it would be at
   `0x04000000`, where the firmware of some computers may keep memory of its own: the start would go on, but without the
   automatic restart, and nobody would notice. Now range and record end together at 64 MiB.
2. **Old and new refuse each other.** The kernel compares the length in BootInfo with its own. The ABI version stays 1.1.
   The loader refuses an ELF file with a segment outside the range before it writes; the linker script and the build check
   refuse such a kernel. One test compares the three places that hold the number.
   Such a kernel stops before there is a screen, so a person sees nothing. It takes a loader and a kernel of different
   releases, which no kept disk has. A later release that changes this number needs the lowest loader number of
   ADR-LOADER-REPLACEMENT-20261231.
3. **Image file.** A signed image has at most 32 MiB, the file buffer of the loader. While the range and that buffer are both
   in use, 192 MiB of the first 256 MiB is left for everything else.
4. **Warning in time.** A build prints what is left, and a product build with less than 1 MiB left fails.

## Cost

The kernel keeps the whole range and hands out only the first 256 MiB, so programs have 4,095 pages (16 MiB)
less. Measured on 31 December 2026 in a virtual machine, after the whole group of programs had
started: 40,908 pages (160 MiB) free in the signed desktop, 40,736 in the sign-in test profile and 40,668 in the
installed product. Each had 4,095 more before, by the same account. So no pages behind the kernel are given back.

## Risk

The firmware must have the whole range free. Otherwise the loader stops with `KERNEL_RESERVATION` and changes
nothing, and that computer cannot start the system. It happens in a virtual machine with 128 MiB, where the firmware
keeps 128 KiB at `0x03B6C000`; the trial that uses up all memory therefore has 144 MiB, 16 MiB more, as the kernel has.
With 256 MiB, the least that any other trial has, the range is free. A virtual machine does not show what the firmware
of a physical computer does. So the range is on `main`
before the next image for a physical computer is built, or it waits until the trial there is over. It is never new in
the image that installs.

**Rollback:** set the three places and the two limits of an image back together. After the first kept installation that
needs a new loader on the disk (ADR-LOADER-REPLACEMENT-20261231).
