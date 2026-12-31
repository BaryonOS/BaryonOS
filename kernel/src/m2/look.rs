//! A first look at the NVMe disk of one computer: takes USB from the firmware, closes the other
//! ports, lets the IOMMU keep the disk to its own pages, starts the disk, asks what it is and stops
//! it. This kernel is without the hold of `nvme::held`, so it can do nothing else:
//!
//! - `nvme-driver/look-only` can only send Identify and Get Features, and makes no queue that a
//!   read or a write could use. No sector is read.
//! - It works on the computer of the build setting `BARYON_LOOK_TARGET` only. That is a guard against
//!   a mistake and no protection.
//! - Step 1 only reads, beside the timer that measures the time. What cannot go on ends there.
//!
//! Every line is on the screen before its step begins, so after a hang the last line names the
//! step. No name or serial number of the disk is shown.
use super::{
    clock::{rdtsc, Clock},
    computer, nvme, ports, xhci, FRAME_COUNT,
};
use crate::serial::{self, Line};
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::{arch::asm, hint::spin_loop};
use kernel_core::Frames;
use nvme_driver::{Error, WriteCache};
use pci_core::PciConfigAccess;

pub(super) fn run(
    discovery: &Discovery,
    memory: &MemoryMap,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut super::paging::Paging,
) -> ! {
    step(1, b"LOOKING, NO CHANGES", 5);
    let clock = Clock::calibrate().unwrap_or_else(|| stop(1, b"NO_CLOCK"));
    let last_bus = super::pci_root().last_bus;
    let found = computer::find(discovery, last_bus).unwrap_or_else(|code| {
        stop(
            1,
            match code {
                b"OTHER_PLACE" | b"OTHER_DISK" | b"OTHER_PORT" | b"OTHER_USB" => b"OTHER_COMPUTER",
                b"NVME_NUMBER" | b"NVME_RESERVED" | b"NVME_UNIT" => b"NVME_ISOLATION",
                other => other,
            },
        )
    });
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
