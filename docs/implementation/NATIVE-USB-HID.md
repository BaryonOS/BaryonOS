# USB keyboards and mice

The library `drivers/xhci` drives one xHCI controller: keyboards and mice on its
USB 2 ports, also behind hubs. The kernel side is `kernel/src/m2/xhci.rs`. It is in
the product (feature `usb-input`, part of `native-window-session-net`) and in the
test image `native-xhci-probe`, which shows each change of input on the serial line.
How the controller is contained is in [NATIVE-XHCI-DMA.md](NATIVE-XHCI-DMA.md).

## Limits

- The kernel uses only the first controller that an IOMMU can contain. It has at most
  1 MiB of registers.
- The controller is on PCI bus 0, or at the end of root ports and
  switches of PCI Express, as the only device on its bus. Refused are an older bridge in
  between, a second function of the same device, and a switch that shows more than one
  downstream port. So is every bridge when the loader does not know the buses.
- With an NVMe disk that the kernel uses, USB works when both are on PCI bus 0 and
  behind the same unit, or when the disk is behind ports that check its requests and the
  controller is built into an Intel computer. Each has its own memory there. Otherwise USB
  stays off (see [NATIVE-XHCI-DMA.md](NATIVE-XHCI-DMA.md)).
- USB works only behind an IOMMU that can contain the controller. Intel: one unit clearly
  stands before it, and no other device behind that unit has reserved memory. AMD: exactly
  one unit and no memory definitions. Otherwise USB stays off and the computer starts as
  before.
- There are no interrupts. The 100 Hz timer polls the controller.
- Keyboards and mice work only through the HID boot protocol.
- USB storage and every other kind of device are refused.
- When the PS/2 keyboard fails, a PS/2 mouse or touchpad stays off as well.
- A PS/2 keyboard that misses both attempts stays off until the input service or the
  computer starts again, also when no USB keyboard is connected. The driver looks at
  the USB controller only (#1899).
- There is QEMU evidence only. No physical controller has been tried.

## From the device to the application

1. The driver never waits. Each tick gives it four steps, and each step has a limit.
   Every value from the controller or a device is untrusted.
2. Each change goes into a queue of 128 records in the kernel. When the queue is full,
   all records go and the reader first gets "release everything".
3. Call 0x85 gives one record to the process that owns the input, or says that there
   is none. Another process gets a refusal, and so does the owner while neither PS/2
   nor USB gives input. A record has 4 bytes:

   | Bytes | Meaning |
   |---|---|
   | `[1, usage, down, 0]` | A key, by its HID usage |
   | `[2, button, down, 0]` | Mouse button 0 to 2 |
   | `[3, dx, dy, 0]` | Signed steps to the right and down |
   | `[4, 0, 0, 0]` | Release everything |

   Only in the TEST image for a security key, the last byte of a key record is 1 when the
   device also has the form of a security key (ADR-SECURITY-KEY-CALL-20261231).

4. The input service gets each record in one operation, `Change`, beside the PS/2
   samples. Its focus rules are the same for both.

A device that leaves releases its own keys and buttons first. It may come back on the same
port or on another one. A computer without a PS/2 controller, or without a working
keyboard on it, works when USB runs; the serial line then shows `PS2:ABSENT`. The kernel
turns bus mastering off before power-off and reset.

Serial lines: `USB:STARTED`, or `USB:UNAVAILABLE:` with the reason (`Error` in
`kernel/src/m2/xhci.rs`); `USB:READY` and `USB:REMOVED` for each device; `USB:REFUSED:`
with the reason; `USB:STOPPED:` when the controller fails; `USB:OFF`.

The window session also reports `USB:SUPPORT:U0` through `USB:SUPPORT:U11`
after a startup refusal or a controller failure. These codes describe the
controller, independently of any working PS/2 input. A refusal of a single
device on a working controller does not produce a support code.

| Code | Observation |
|---|---|
| U0 | The controller stopped or the cause cannot be narrowed down. |
| U1 | ACPI discovery reached the missing DMAR state and found no IVRS entry. |
| U2 | The kernel cannot use the protection tables or identify a suitable unit. |
| U3 | The display may depend on the same unit. |
| U4 | Reserved or protected memory prevents use of the unit. |
| U5 | A required hardware function is unavailable. |
| U6 | The protection is already in use. |
| U7 | Firmware did not release the controller. |
| U8 | The controller is behind a bridge that the kernel does not follow. |
| U9 | No supported controller was found. |
| U10 | The NVMe disk of the system goes first, and USB cannot share its unit: one of them is behind a bridge that gives no certainty, or has another unit. In a trial installation: USB is never started (`ADR-TRIAL-IMAGE-20261231`). |
| U11 | The registers of the controller are too large, or lie over memory, the platform, an IOMMU or another PCI device. |

U11 can also stop a correct address: some firmware lists a large part of the PCI address
space as reserved memory. NVMe refuses the same. Nobody has checked this on a real computer.

With the `session-xhci-hid` profile, `tools/run_window_session.py --smoke-only
--xhci-session --no-input no-iommu` checks U1. Use `--no-input invalid-ivrs`
for U2. Both retain numeric reason 9 and require the session to stop without
an input source. These checks cover serial output only.

## Per-port refusal

A device that is not used is refused once and does not disturb the other ports. It is
tried again only after it was unplugged. The reasons are `Reason` in
`drivers/xhci/src/controller.rs`: too many hubs in one line, no boot keyboard or mouse,
invalid descriptors, no correct answer after three attempts, or no room.

## Cases in QEMU

`tools/run_usb_hid.py --case` runs one image, `native-xhci-probe`. Each case demands
every USB line in the exact order, unchanged sources and the right IOMMU.

| Case | What it shows |
|---|---|
| `reports` | Keys, a modifier, movement and a button, behind an Intel IOMMU |
| `amd-reports`, `amd-port-reports` | The same behind an AMD IOMMU, on bus 0 and behind a root port |
| `neighbour`, `amd-neighbour` | Another device behind the same IOMMU cannot write to memory, and USB goes on |
| `fast-keyboard` | The same with a high-speed keyboard |
| `replug` | Three times: a held key and a held button are released when the device leaves, and the new device works |
| `hub` | A keyboard behind a hub, and the hub leaves while a key is held. The refusal of a sixth hub in one line is the host test `only_five_hubs_fit_in_one_line`, because QEMU cannot build that chain |
| `refuse-tablet`, `refuse-storage` | The device is refused, the mouse goes on, and a keyboard then works on that port |

`tools/run_window_session.py --smoke-only --xhci-session` runs the desktop of the image
`session-xhci-hid`. With `--av` the machine has no PS/2 controller: USB keys reach an
application, a held key is released on unplug, and a second keyboard works. Without
`--av` the session starts without a USB controller.

`tools/run_signed_desktop.py --case usb` starts the signed product on a machine with an
IOMMU, a USB keyboard and no PS/2 controller; a key must change the screen.
`tools/run_disk_layouts.py --case usb-switch` puts the controller behind a switch. The
system starts from an installed disk there, and the keys save a note. The loader records the
buses without such a disk too.

Every installation test with an NVMe disk, on bus 0 or behind a root port, has an Intel
IOMMU and a USB controller in the machine, also when it starts from the installed disk. On
bus 0 both must work. With the disk behind a root port, USB must stay off with U10, because
the emulated controller is not of Intel.
`tools/run_nvme.py` tests both starting orders with an Intel and an AMD IOMMU.

`native-xhci.yml` runs the cases of `run_usb_hid.py` and `run_xhci.py`.
`native-hid-input.yml` runs the host tests and four session runs: plain, `--av`,
`--no-input absent` and `--av --no-input stopped`.

## What replaced the synthetic HID image

The image `native-hid-input-probe` and `tools/run_hid_input.py` sent invented reports
through the input service. They are gone. A host test replaces a proof only where the
kernel has no part in it.
| Old proof | On the kernel | Host tests |
|---|---|---|
| BOOT | `--xhci-session --av`: `USB:STARTED` and two `USB:READY` | |
| KEYBOARD | `--xhci-session --av`: a key reaches the application; `reports`: a modifier | `usb_and_ps2_devices_work_side_by_side` |
| MOUSE | `--xhci-session --av`: a click gives a window the focus; `reports` | `mouse_is_bounded_ignores_oem_and_decodes_signed_displacements_exactly`, `the_pointer_moves_down_and_keys_without_a_place_do_nothing` |
| FOCUS | `--xhci-session --av`: only the window in front gets the keys, also after the lock | `a_held_key_does_not_follow_the_focus_or_a_new_start`, `stale_ack_cannot_remove_a_new_cancel_or_event` |
| RESET | `--xhci-session --av`: a key and a modifier that are down when the lock starts end there | `lost_input_releases_usb_keys_and_buttons_but_not_a_held_ps2_key`, `reset_with_held_keys_and_pending_input_cannot_revive_old_input` |
| DETACH | `--xhci-session --av`: release after unplug; `replug` and `hub` | `a_pulled_keyboard_releases_its_keys_and_works_again_many_times` |
| REATTACH | `--xhci-session --av`: the second keyboard starts; `replug` | `reattaching_at_the_same_device_identity_requires_a_new_generation` |
| REJECT: wrong sender | `run_display_probe.py`: a program without the input right calls 0x85, is refused, and its buffer does not change | `only_the_source_sends_changes_and_only_after_it_started` |
| CLEANUP | `--xhci-session --av` and `--xhci-session` end with `WINDOW:CLEANUP:PASS` and a power-off | |
| Bounds | | `only_the_four_kinds_of_change_with_valid_values_are_accepted`, `mouse_actual_length_cannot_exceed_its_endpoint_even_with_valid_boot_bytes` |
| Malformed reports | | `a_wrong_report_releases_the_keys_and_starts_the_device_again`, `matching_failed_or_malformed_reports_are_consumed_without_mutating_held_keys` |
| Late reports | | `events_that_belong_to_nothing_have_no_effect`, `detach_during_protocol_is_terminal_even_after_a_late_success` |
| A full queue | Both queues are library code without a kernel part | `a_full_queue_does_not_leave_a_key_down`, `lost_input_releases_everything_once_and_nothing_old_comes_back` |
| A restarted service | `--xhci-session --av`: the display group and the input service start again while a key is down | `a_held_key_does_not_follow_the_focus_or_a_new_start` |
| Held keys | `--xhci-session --av` and `replug`: released on unplug | `a_held_key_does_not_follow_the_focus_or_a_new_start` |

## A computer without any input

| Run of `run_window_session.py --xhci-session` | Expected |
|---|---|
| `--no-input absent`: no PS/2 controller and no USB controller | the screen gives reason U9, and the session stays |
| `--no-input no-iommu`, `--no-input invalid-ivrs`: a USB controller that is refused | the same with U1 and U2 |
| `--no-input connect`: a USB controller without a device; a keyboard is connected later | the screen asks for a keyboard, and closes when it is there |
| `--av --no-input stopped`: no PS/2 controller, and USB stops later | `USB:STOPPED`, the screen says that USB is off, and the session stays |

The kernel gives the answer "absent" to a PS/2 reset when that reset failed, also when USB
does not run. Ports that never gave anything but 0 or 0xff have no
controller. A controller that answered gets one more attempt first, two seconds later: many computers have
the controller but no keyboard on it, while the built-in keyboard of a laptop must not
stay off after one disturbance. USB input works during these attempts.

The session does not end without input, because an empty or stopped screen explains nothing
([#1854](https://github.com/BaryonOS/BaryonOS/issues/1854)). When neither kind gives input
for three seconds, the compositor covers the whole screen with a page: what is wrong, what
the user can do, how to turn the computer off, and the number of the `USB:SUPPORT` line. The
page closes by itself when a keyboard or mouse works. It takes no input and gives no access
to anything behind it.

When another keyboard or mouse works and only USB is off, the page Devices in Settings gives
the same reason, what to do and the number. One notification points to it. For U9 there is no
notification, because nothing was turned off: the computer has no USB ports of a kind that is
supported. USB does not start again without a restart, so the reason stays.

| Word of the compositor page | Written by | Meaning |
|---|---|---|
| 952 | kernel | 0, or 256 plus the reason: 0 to 11 as in `USB:SUPPORT`, or 12 when USB starts or runs and nothing usable is connected; 512 plus the reason 0 to 11 when only USB is off |
| 960 | compositor | the reason that is on the screen, or 0; only printed as `INPUT:SHOWN` |

## References

Intel Corporation. (2025). *Extensible host controller interface for Universal
Serial Bus* (Revision 1.2c).
https://cdrdv2-public.intel.com/868295/xHCI__Rev1.2c.pdf

USB Implementers Forum. (2001). *Device class definition for human interface
devices (HID)* (Version 1.11).
https://www.usb.org/sites/default/files/documents/hid1_11.pdf

QEMU Project. (2025). *USB HID and xHCI device implementations* (Version 10.0.0)
[Source code].
https://github.com/qemu/qemu/blob/v10.0.0/hw/usb/dev-hid.c
https://github.com/qemu/qemu/blob/v10.0.0/hw/usb/hcd-xhci.c
