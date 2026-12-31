//! A first look at the NVMe disk of one computer: takes USB from the firmware, closes the other
//! ports, lets the IOMMU keep the disk to its own pages, starts the disk, asks what it is and stops
//! it. This is the only kernel without the hold of `nvme::held`, so it can do nothing else:
//!
//! - `nvme-driver/look-only` can only send Identify and Get Features, and makes no queue that a
//!   read or a write could use. No sector is read.
//! - It works on the computer of the build setting `BARYON_LOOK_TARGET` only. That is a guard against
//!   a mistake and no protection.
//! - Step 1 only reads, beside the timer that measures the time. What cannot go on ends there.
//!
//! The setting names the places and the vendor and device numbers of the port above the disk, the
//! disk and the USB controller: `ff:vvvvdddd/ff:vvvvdddd/ff:vvvvdddd` in hexadecimal, where `ff`
//! is device * 8 + function. A disk on bus 0 has `--:--------` for its port.
//!
//! Every line is on the screen before its step begins, so after a hang the last line names the
//! step. No name or serial number of the disk is shown.
use super::{
    clock::{rdtsc, Clock},
    iommu, nvme, ports, xhci, FRAME_COUNT,
};
use crate::serial::{self, Line};
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::{arch::asm, hint::spin_loop, ptr};
use kernel_core::Frames;
use nvme_driver::{Error, WriteCache};
use pci_core::{
    inventory,
    route::Route,
    storage::{only_nvme, NVME},
    PciAddress, PciConfigAccess,
};

const NONE: u32 = u32::MAX;
/// Port, disk and USB controller: the place, and the first word of its configuration space.
type Target = [[u32; 2]; 3];

const fn parse(text: &[u8]) -> Target {
    assert!(text.len() == 35, "BARYON_LOOK_TARGET");
    let mut target = [[NONE; 2]; 3];
    let mut part = 0;
    while part < 3 {
        let start = part * 12;
        assert!(text[start + 2] == b':' && (part == 2 || text[start + 11] == b'/'));
        if part != 0 || text[start] != b'-' {
            let place = number(text, start, 2);
            let device = number(text, start + 7, 4) << 16;
            target[part] = [place, device | number(text, start + 3, 4)];
        }
        part += 1;
    }
    target
}
const fn number(text: &[u8], start: usize, digits: usize) -> u32 {
    let (mut value, mut at) = (0, start);
    while at < start + digits {
        value = value << 4
            | match text[at] {
                digit @ b'0'..=b'9' => digit - b'0',
                digit @ b'a'..=b'f' => digit - b'a' + 10,
                _ => panic!("BARYON_LOOK_TARGET"),
            } as u32;
        at += 1;
    }
    value
}
/// Read as volatile, so that two builds differ in these bytes only and not in their code.
static TARGET: Target = parse(env!("BARYON_LOOK_TARGET").as_bytes());

/// What step 1 found, before anything changed.
struct Found {
    place: iommu::Place,
    route: Route,
    usb: [u8; 2],
    /// The firmware reserved memory for the USB controller, beside the disk.
    needed: bool,
}

pub(super) fn run(
    discovery: &Discovery,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut super::paging::Paging,
) -> ! {
    step(1, b"LOOKING, NO CHANGES", 5);
    let clock = Clock::calibrate().unwrap_or_else(|| stop(1, b"NO_CLOCK"));
    let last_bus = super::pci_root().last_bus;
    let found = find(discovery, last_bus).unwrap_or_else(|code| stop(1, code));
    let mut pci = nvme::config();

    step(2, b"TAKING USB OVER", 4);
    say(b"THE KEYBOARD STOPS NOW");
    let since = rdtsc();
    if let Err(error) = xhci::take(discovery, found.usb, found.needed, memory, frames, paging) {
        serial::hex(b"USB:NOT_RELEASED:", error as u64);
        // What the firmware did not give away loses its access to memory all the same.
        if xhci::controllers_off(None).is_err() {
            say(b"USB CAN STILL REACH MEMORY");
        }
        stop(2, b"USB_NOT_RELEASED");
    }
    took(clock, since);

    step(3, b"CLOSING THE OTHER PORTS", 0);
    if found.route.set_bus_mastering(&mut pci, false).is_err() {
        stop(3, b"NVME_OPEN");
    }
    ports::close_others(&found.route, &mut pci);
    if !ports::others_closed() || ports::lost() {
        stop(3, b"NVME_ISOLATION");
    }

    step(4, b"SETTING THE PORT ABOVE THE DISK", 0);
    if found.place.bridged {
        ports::check(&found.route, &mut pci, discovery, memory, frames, paging);
    }
    // A no does not end this start: USB stands still and gets no entry, so the disk is alone.
    say(if ports::checked() {
        b"THE PORT CHECKS: YES"
    } else {
        b"THE PORT CHECKS: NO"
    });

    // The unit gets a few waits of 1,000,000 register reads each, about a second at most.
    step(5, b"SHIELDING THE DISK", 30);
    let disk = nvme::target(last_bus, &found.place.path)
        .and_then(|disk| disk.open(discovery, frames, paging, memory, clock.now()));
    let mut disk = disk.unwrap_or_else(|refused| {
        stop(
            5,
            match refused {
                nvme::Refused::Isolation => b"NVME_ISOLATION",
                _ => b"NVME_OPEN",
            },
        )
    });

    // From here on a failure still stops and closes the disk.
    let mut failed = start(clock, &mut disk).err();
    step(8, b"STOPPING THE DISK", 60);
    let since = rdtsc();
    match halt(clock, &mut disk) {
        Ok(()) => took(clock, since),
        Err(error) => {
            say(b"THE DISK DID NOT SAY THAT IT STOPPED");
            failed = failed.or(Some((8, code(error))));
        }
    }
    step(9, b"CLOSING THE DISK", 0);
    disk.close(clock.now());
    let off = pci
        .read_u32(found.route.function(), 4)
        .is_ok_and(|command| command & 4 == 0);
    if !disk.revoked() || !off {
        failed = failed.or(Some((9, b"NVME_OPEN")));
    }
    match failed {
        Some((at, code)) => stop(at, code),
        None => {
            say(b"LOOK:COMPLETE");
            end(true)
        }
    }
}

/// Whether this is the computer of the setting and the look can go on to its end. Only reads.
#[inline(never)]
fn find(discovery: &Discovery, last_bus: u8) -> Result<Found, &'static [u8]> {
    // SAFETY: The static is initialized, `Copy` and never written.
    let [port, disk, usb] = unsafe { ptr::addr_of!(TARGET).read_volatile() };
    let pci = &mut nvme::config();
    let path = only_nvme(pci, last_bus).map_err(|_| b"NVME_ROUTE" as &[u8])?;
    let route = Route::new(pci, last_bus, &path, NVME).map_err(|_| b"NVME_ROUTE" as &[u8])?;
    let place = nvme::place(path.steps()).ok_or(b"NVME_ROUTE" as &[u8])?;
    if route.keeps_requester(pci) != Ok(true) {
        return Err(b"NVME_ISOLATION");
    }
    let other = b"OTHER_COMPUTER" as &[u8];
    let wanted = [port[0], disk[0]];
    let wanted = &wanted[usize::from(port[0] == NONE)..];
    if !path
        .steps()
        .iter()
        .map(|&step| u32::from(step))
        .eq(wanted.iter().copied())
        || pci.read_u32(route.function(), 0) != Ok(disk[1])
        || port[0] != NONE && pci.read_u32(on_root(port[0]), 0) != Ok(port[1])
    {
        return Err(other);
    }
    let (mut controllers, mut same) = (0, false);
    inventory(pci, |found| {
        if (found.class, found.subclass, found.prog_if) == (0x0c, 3, 0x30) {
            controllers += 1;
            same = found.address == on_root(usb[0])
                && u32::from(found.device) << 16 | u32::from(found.vendor) == usb[1];
        }
    })
    .map_err(|_| other)?;
    if controllers != 1 || !same {
        return Err(other);
    }
    let usb = [usb[0] as u8 >> 3, usb[0] as u8 & 7];
    // The answer that the disk will get once the firmware gave USB away.
    let needed = match discovery.reserved_beside(place.root, place.bridged) {
        None => false,
        Some(function) if function == usb => true,
        Some(_) => return Err(b"NVME_ISOLATION"),
    };
    let released = needed.then_some(usb);
    let unit = if place.bridged {
        discovery.intel_unit_behind(place.root, released)
    } else {
        discovery.intel_unit(place.root[0], place.root[1], released)
    };
    unit.map_err(|_| b"NVME_ISOLATION" as &[u8])?;
    let bridge = place.bridged.then_some(place.root);
    if crate::screen::base() == 0
        || xhci::stops_picture(discovery, route.function(), bridge, released) != Ok(false)
    {
        return Err(b"PICTURE");
    }
    Ok(Found {
        place,
        route,
        usb,
        needed,
    })
}

fn on_root(place: u32) -> PciAddress {
    PciAddress {
        segment: 0,
        bus: 0,
        device: place as u8 >> 3,
        function: place as u8 & 7,
    }
}

/// Steps 6 and 7: starts the disk and says what it answers.
#[inline(never)]
fn start(clock: Clock, disk: &mut nvme::NvmeDisk) -> Result<(), (u64, &'static [u8])> {
    step(6, b"STARTING THE DISK", nvme::START_LIMIT_MS / 1000);
    let mut since = rdtsc();
    let mut at = 6;
    loop {
        let opened = disk.poll(clock.now());
        if at == 6 && disk.controller().is_some_and(|disk| disk.asking()) {
            // The first question went out in the same step in which the disk became ready.
            took(clock, since);
            at = 7;
            step(at, b"ASKING WHAT IT IS", nvme::START_LIMIT_MS / 1000);
            since = rdtsc();
        }
        match opened {
            Ok(true) => break,
            Ok(false) => spin_loop(),
            Err(error) => return Err((at, code(error))),
        }
    }
    took(clock, since);
    let checks = rdtsc();
    let device = disk.device().ok_or((at, b"NVME_ISOLATION" as &[u8]))?;
    let checks = micros(clock, checks);
    let (disk, limits) = device
        .disk()
        .zip(device.limits())
        .ok_or((at, b"NVME_START" as &[u8]))?;
    fact(b"SECTOR SIZE IN BYTES: ", disk.sector_bytes.into());
    fact(b"SIZE IN GB: ", disk.capacity / 1_953_125);
    // The driver takes only disks whose smallest page is 4 KiB.
    fact(
        b"LARGEST TRANSFER IN KIB (0: NO LIMIT): ",
        match limits.largest_transfer {
            0 => 0,
            power => 1u64.checked_shl(u32::from(power) + 2).unwrap_or(u64::MAX),
        },
    );
    say(match disk.write_cache {
        WriteCache::Absent => b"WRITE CACHE: NONE",
        WriteCache::Off => b"WRITE CACHE: OFF",
        _ => b"WRITE CACHE: ON",
    });
    fact(b"LONGEST START IN MS: ", limits.ready_ms);
    fact(b"LONGEST STOP IN MS: ", limits.shutdown_ms);
    fact(b"OUR OWN CHECKS IN MICROSECONDS: ", checks);
    Ok(())
}

/// Tells the disk that the power goes off and waits until it is ready for that.
#[inline(never)]
fn halt(clock: Clock, disk: &mut nvme::NvmeDisk) -> Result<(), Error> {
    let device = disk.controller().ok_or(Error::Offline)?;
    device.begin_shutdown(clock.now())?;
    if cfg!(feature = "test-look-no-stop") {
        return Err(Error::Timeout);
    }
    while !device.poll_shutdown(clock.now())? {
        spin_loop();
    }
    Ok(())
}

fn code(error: Error) -> &'static [u8] {
    match error {
        Error::Timeout => b"NVME_START_TIME",
        Error::Unsupported => b"NVME_START_KIND",
        _ => b"NVME_START",
    }
}

fn micros(clock: Clock, since: u64) -> u64 {
    (rdtsc() - since).saturating_mul(1000) / clock.per_ms
}
fn took(clock: Clock, since: u64) {
    fact(b"DONE. MICROSECONDS: ", micros(clock, since));
}

/// The longest line fits on one row of the screen. `seconds` 0: the step does not wait for a device.
fn step(number: u64, text: &[u8], seconds: u64) {
    let mut line = Line::new();
    line.push(b"STEP ").decimal(number);
    line.push(b": ").push(text);
    if seconds != 0 {
        line.push(b". AT MOST ").decimal(seconds);
        line.push(b" SECONDS");
    }
    serial::write(line.push(b"\n").as_bytes());
}
fn fact(name: &[u8], value: u64) {
    let mut line = Line::new();
    line.push(name).decimal(value);
    serial::write(line.push(b"\n").as_bytes());
}
fn say(text: &[u8]) {
    serial::write(Line::new().push(text).push(b"\n").as_bytes());
}

fn stop(step: u64, code: &[u8]) -> ! {
    let mut line = Line::new();
    line.push(b"LOOK:STOPPED:STEP=").decimal(step);
    serial::write(line.push(b":").push(code).push(b"\n").as_bytes());
    end(false)
}
/// The page stays. The person turns the computer off with its button: nothing here depends on
/// the firmware for that.
fn end(complete: bool) -> ! {
    crate::screen::finish(complete);
    loop {
        // SAFETY: Terminal CPL0 path; IF stays clear.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
