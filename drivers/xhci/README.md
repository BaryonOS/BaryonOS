# xHCI USB controller

This crate has two parts: `controller`, the driver for one controller, and the older
capability probe that the QEMU fixture of the kernel uses. The kernel does not use the
driver yet, so Baryon OS cannot use a USB keyboard on a normal PC with this crate alone.

## Driver

`controller` runs one xHCI 1.x controller and gives the input of boot keyboards and boot
mice on its USB 2 ports, also behind hubs. It has no `unsafe` and no allocation. It works by polling,
and no function waits: each step gets the time in milliseconds and has a limit.

| Step | Functions |
|---|---|
| Memory | `pages_needed`, which depends on the controller |
| Start | `Controller::start`, which also takes the controller over from the firmware |
| Work | `poll`: again directly after an event, otherwise every few milliseconds |
| Stop, and after any error | `begin_stop`, then `poll_stop` until `true` |

- `Ready`, `Input`, `Removed` and `Refused` are the events. A device that leaves or fails
  releases everything that it held down before `Removed`.
- One device can be a keyboard and a mouse, as a wireless receiver often is.
- A device that fails gets three attempts, then it is refused until it is plugged in again.
- A device that does not answer delays only the start and the removal of other devices, not
  the input of devices that already work.
- Up to five hubs in one line work, with the first 15 ports of each. A hub gives no events
  of its own. When it leaves, everything behind it is released and removed.
- A hub that fails starts again with all that is behind it. After three failures, each
  within 10 seconds of its start, it is refused.
- Failed or timed-out enumeration EP0 transfers to an addressed low/full-speed child
  stop the child's EP0 and validate its command completion and quiescent output endpoint
  state before clearing both control directions in the nearest high-speed hub's
  transaction translator. The child is then removed and retried. A missing stop
  acknowledgement uses the existing command deadline and controller error/retention path;
  an invalid stop result retires the translator without clearing it. The requests use the
  controller-assigned USB address, not the xHCI slot ID. High-speed hubs must expose single-TT mode on alternate
  zero; its translator index is 1, including children behind intervening full-speed hubs.
  A failed, missing or disconnected cleanup retires the translator hub and its children
  through the existing stop/disable sequence before that translator can be reused.
- All ports take turns, so a hub that always reports a change does not stop the others.
- At most 16 devices work at the same time, and each hub is one of them.

### A USB stick, with the feature `usb-storage`

No build profile has this feature, and without it the driver refuses every stick and needs the same
memory as before. With it, `stick` gives the stick and its size, `stick_read` asks for at most one page
of blocks, `stick_take` copies them, and `stick_forget` wipes them when their user ends. Nothing can
write to a stick. The commands come from `storage` of the USB library.

- One stick at high speed. A second one is refused with `Reason::SecondStick`, and a stick on a USB 3
  port is not seen.
- A transfer that takes more than 5 seconds ends with a stop of its endpoint. The buffer is used again
  only after the controller confirmed that.
- The recovery works beside the input of other devices. It delays only their start and removal.
- The page for the blocks is wiped when the stick leaves. The controller can write that page; the
  command is in a page that it only reads.

### Not supported

A sixth hub in one line (refused with `Reason::Hub`), devices on USB 3 ports, keyboards without the boot
protocol, extra mouse buttons and the wheel, keyboard lights, interrupts, sleep, and
controllers that share their ports with an older EHCI controller. An overcurrent at a hub port
is cleared but not reported, and the driver does not give that port power again.
Transaction-translator cleanup is limited to child-slot enumeration EP0 failures;
pre-address commands, successful transfers with invalid descriptors and periodic input
reports do not issue CLEAR_TT_BUFFER. Hub-port control requests addressed to another
slot keep the existing parent-hub failure path. Multi-TT alternate settings are not selected.
A visible disconnect during an in-flight child EP0 retires its translator instead of
assuming the buffer is clean; an unobserved downstream disconnect can finish cleanup
before the normal hub-port status check removes the child.

### Duties of the kernel

1. Turn on memory decoding, turn off INTx, MSI and MSI-X, and map BAR0 uncached. One
   processor at a time uses the driver.
2. Give at least `pages_needed` pages for the driver only. The controller writes the pages
   for which `written` is true and only reads the others.
3. Contain the DMA before the first `poll`, with bus mastering off. Turn bus mastering on
   when `prepared` becomes true, before the next `poll`. Work that the firmware left then
   never reaches memory.
4. Pass a monotonic clock in milliseconds, and a `name` that no other controller and no
   other start gets. Otherwise two devices can have the same identity.
5. After an error from `poll`, and before `begin_stop`, release all keys and buttons,
   because no more events come.
6. `poll_stop` returns `true` when the controller reports that it stopped. Before the pages
   get another use, also turn off bus mastering and take them out of the DMA containment,
   with the invalidation finished. Without `true`, turn off bus mastering and keep them
   reserved until the computer restarts.

### Untrusted controller and devices

The driver bounds every reported offset, length, count and time. A result counts only for
the exact entry that is in progress, so late, double and invented events have no effect. A
slot that is not free, a lost event and a fault in the controller end in an error.
Without an IOMMU, a controller can still write to all memory. A device can always type:
a keyboard is not proof of a person.

### Tests

```sh
cargo +1.101.0 test --locked --manifest-path drivers/xhci/Cargo.toml
cargo +1.101.0 test --locked --manifest-path drivers/xhci/Cargo.toml --test qemu -- --ignored
cargo +1.101.0 test --locked --manifest-path drivers/xhci/Cargo.toml --features usb-storage -- --include-ignored stick
```

The first command runs the driver against a model, with faults, lies, devices and
hubs that are pulled at every moment, and random values. The second needs `qemu-system-x86_64` (or the
program in `XHCI_TEST_QEMU`) and uses its two emulated controllers and its hub, which is a
full-speed one. Neither shows behaviour
in the kernel or with physical devices.

## Capability probe


The probe matches PCI class `0c:03:30`, validates the
matched controller's non-prefetchable memory BAR0, and reads only the xHCI
capability registers. It checks the capability, operational, doorbell,
runtime-register, and extended-capability offsets against the granted BAR.
BARs smaller than one page are rejected because the current kernel PCI mapper
grants complete 4-KiB pages.

The probe does not take ownership from firmware, write controller registers,
enable bus mastering, allocate or expose DMA, set up interrupts, create rings,
enumerate USB devices, or start class drivers. It is not a USB host-controller driver.

PCI BAR sizing is not a passive configuration read: the probe temporarily
writes the matched function's BAR registers, restores their original values,
and leaves PCI I/O decode, memory decode, and bus mastering disabled. The
xHCI-controller MMIO accesses themselves are read-only.

The parser bounds the complete operational range, including the port-register
area sized by `max_ports`; it rejects zero slot/interrupter/port limits and
rejects overlaps between capability, operational, doorbell, runtime, and the
first extended-capability header.

The crate is deliberately outside the root workspace and adds no third-party
dependency. Hardware support is not demonstrated by the host models or
freestanding compile check.

## Primary sources

- PCI-SIG, *PCI Code and ID Assignment Specification*, revision 1.10,
  28 November 2017, §1.2 (USB host-controller class codes):
  <https://pcisig.com/PCIExpress/Specs/Base/CodeandIDAssignment_1.10>.
- Intel, *eXtensible Host Controller Interface for Universal Serial Bus (xHCI)
  Requirements Specification*, revision 1.2c, October 2025, §§5.2 and 5.3:
  <https://cdrdv2-public.intel.com/868295/xHCI__Rev1.2c.pdf>.
- USB Implementers Forum, *USB 2.0 Specification* and *HID 1.11*:
  <https://www.usb.org/documents>.

The PCI class tuple and register layout follow the specification. No
specification text or implementation code is copied.
