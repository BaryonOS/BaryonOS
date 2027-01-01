//! Issue 1755: kernel-only trial of `nvme` with an emulated disk (QEMU, IF=0, one CPU).
//!
//! The probe boots separately from its disposable disks. It requires a unique controller
//! at a known fixture path before checking the synthetic disk and writing the test pattern.
//! The host compares every image afterwards. This is no evidence for a physical disk.
//!
//! With an IOMMU the trial ends with a disk that loses its pages, one that reaches for memory
//! that is not its own, or an orderly stop. A USB controller runs beside it: started before the
//! disk at an even place and after it at an odd one.
use super::clock::Clock;
use super::nvme::{self, NvmeDisk, Refused};
use super::paging::{self, Paging, NVME_MMIO};
use super::{iommu, ports, xhci, FRAME_COUNT};
use crate::serial;
use boot_protocol::acpi::Discovery;
use boot_protocol::boot_disk::{Drive, Guid, Identity, Kind, Path};
use boot_protocol::MemoryMap;
use core::hint::spin_loop;
use core::sync::atomic::Ordering;
use kernel_core::{dma_faults::Fault, Frames, Owner, PAGE};
use nvme_driver::{Completion, Error, Operation, Page, IDENTITY_BYTES};
use pci_core::storage::{only_nvme, NoTarget};

const DISK_BYTES: u64 = 192 << 20;
/// A test device at one of these places on bus 0: memory is reserved for the USB controller, and
/// this is how its firmware behaves.
pub const RESERVED: [(u8, u8); 3] = [
    (15, xhci::firmware::ANSWERS),
    (16, xhci::firmware::SILENT),
    (17, xhci::firmware::ABSENT),
];
/// A test device at one of these places on bus 0: an AMD machine asks for memory for these
/// devices, the first for some that are not there, the second for each disk on bus 0 and for
/// each port above a disk.
pub const ASKED: [(u8, u16, u16); 2] = [(22, 30 << 3, 30 << 3 | 7), (23, 4 << 3, 7 << 3 | 7)];
const GUID: [u8; 16] = *b"synthetic-disk-1";
/// Steps to each disk and its sector size: on bus 0, and behind a root port.
const PLACES: [(&[u8], u32); 4] = [
    (&[4 << 3], 512),
    (&[5 << 3], 4096),
    (&[6 << 3, 0], 512),
    (&[7 << 3, 0], 4096),
];
/// First sector of 512 bytes that the trial writes.
const FIRST: u64 = 4096;
/// Sector of 512 bytes with the end of the trial.
const LAST: u64 = 6144;

/// In the page that the disk may not reach.
const GUARD: u8 = 0x3c;
/// Longest wait for a keyboard, in milliseconds.
const KEYBOARD_MS: u64 = 20_000;
/// The USB controller beside the disk.
const USB: u16 = 9 << 3;

struct Trial {
    disk: NvmeDisk,
    clock: Clock,
    requester: u16,
    guard: u64,
    /// The IOMMU before the disk, and whether USB works beside it from the start.
    iommu: Iommu,
    usb: bool,
    #[cfg(feature = "native-hda-beside")]
    sound: Option<super::hda_probe::Opened>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Iommu {
    Absent,
    /// It records nothing of a device that lost its pages.
    Intel,
    /// It records that too, so the disk is then closed for good.
    Amd,
}

fn fill(page: u64) {
    paging::physical(page, |bytes| {
        // SAFETY: The caller has this page for itself; this is exactly its length.
        unsafe { bytes.write_bytes(GUARD, PAGE as usize) }
    });
}
fn intact(page: u64) -> bool {
    paging::physical_read(page, |bytes| {
        // SAFETY: Reads exactly this page.
        (0..PAGE as usize).all(|at| unsafe { bytes.add(at).read_volatile() } == GUARD)
    })
}

fn stop(reason: &[u8]) -> ! {
    serial::write(b"NVME:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::fail(b"NVME")
}

fn pattern(sector: u64, round: u8) -> [u8; 512] {
    core::array::from_fn(|at| (sector as u8).wrapping_mul(31) ^ (at as u8) ^ round)
}

impl Trial {
    /// The time. USB gets its turn first, so it also reads the faults first.
    fn now(&self) -> u64 {
        let now = self.clock.now();
        if self.usb {
            xhci::tick(now);
        }
        now
    }

    /// Whether the IOMMU lets the disk reach its pages is what it should be now.
    fn reaches(&self, wanted: bool) {
        let state = iommu::state(self.requester).map(|(open, _)| open);
        if self.iommu != Iommu::Absent && state != Some(wanted) {
            stop(b"ACCESS");
        }
    }

    fn start(&mut self) -> Result<(), Error> {
        while !self.disk.poll(self.now())? {
            spin_loop();
        }
        // A copy can have the same GPT. Ask the live controller again before writing.
        const NAME: &[u8] = b"synthetic";
        let mut expected = [0; IDENTITY_BYTES];
        expected[..NAME.len()].copy_from_slice(NAME);
        let mut reply = [0xff; IDENTITY_BYTES];
        let result = self.request(Operation::Identity, None, &mut reply);
        if result == Ok(Completion::Success) && reply == expected {
            serial::write(b"NVME:IDENTITY:OK\n");
            return Ok(());
        }
        let now = self.now();
        self.disk.close(now);
        if result? == Completion::Success {
            serial::write(b"NVME:IDENTITY:MISMATCH\n");
            return Err(Error::Invalid);
        }
        Err(Error::Io)
    }

    fn request(
        &mut self,
        operation: Operation,
        input: Option<&[u8]>,
        output: &mut [u8],
    ) -> Result<Completion, Error> {
        let now = self.now();
        let device = self.disk.device().ok_or(Error::Offline)?;
        device.submit(operation, input, now)?;
        loop {
            let now = self.now();
            if let Some(completion) = self.disk.completion(now, output)? {
                return Ok(completion);
            }
            spin_loop();
        }
    }

    /// Writes `count` sectors, at most four, with the pattern of this round.
    fn write(&mut self, sector: u64, count: u64, round: u8) {
        let mut bytes = [0; 2048];
        for (part, at) in bytes.chunks_exact_mut(512).zip(sector..) {
            part.copy_from_slice(&pattern(at, round));
        }
        let input = &bytes[..count as usize * 512];
        let operation = Operation::Write { sector, count };
        if self.request(operation, Some(input), &mut []) != Ok(Completion::Success) {
            stop(b"WRITE");
        }
    }

    /// Reads one sector at a time and compares it.
    fn holds(&mut self, sector: u64, count: u64, round: u8) {
        for sector in sector..sector + count {
            let mut bytes = [0; 512];
            let operation = Operation::Read {
                sector,
                offset: 0,
                length: 512,
            };
            if self.request(operation, None, &mut bytes) != Ok(Completion::Success) {
                stop(b"READ");
            }
            if bytes != pattern(sector, round) {
                stop(b"COMPARE");
            }
        }
    }

    fn holds_pair(&mut self, sector: u64, round: impl Fn(u64) -> u8) {
        let mut bytes = [0xa5; 8194];
        let operation = Operation::Read {
            sector,
            offset: 0,
            length: 8192,
        };
        if self.request(operation, None, &mut bytes[1..8193]) != Ok(Completion::Success) {
            stop(b"READ_PAIR");
        }
        if bytes[0] != 0xa5 || bytes[8193] != 0xa5 {
            stop(b"READ_PAIR_BOUNDS");
        }
        for (part, at) in bytes[1..8193].chunks_exact(512).zip(sector..) {
            if part != pattern(at, round(at)) {
                stop(b"READ_PAIR_COMPARE");
            }
        }
    }

    fn flush(&mut self) -> bool {
        match self.request(Operation::Flush, None, &mut []) {
            Ok(Completion::Success) => true,
            Ok(Completion::Unknown) => false,
            _ => stop(b"FLUSH"),
        }
    }

    fn reset_over(&self) {
        while xhci::resetting() {
            self.now();
            spin_loop();
        }
    }

    /// The disk was ready while USB was still being reset. When the reset ends, the kernel sees
    /// that the firmware has the controller: the next write is refused and the disk stays closed.
    fn taken_in_use(&mut self) {
        if !xhci::resetting() {
            stop(b"RESET_NOT_HELD");
        }
        self.last();
        xhci::firmware::HELD.store(false, Ordering::Relaxed);
        self.reset_over();
        let write = Operation::Write {
            sector: FIRST,
            count: 1,
        };
        if self.request(write, Some(&[0; 512]), &mut []).is_ok()
            || self.disk.device().is_some()
            || !self.disk.revoked()
        {
            stop(b"OPEN_AFTER_RESET");
        }
        self.reaches(false);
        serial::write(b"NVME:FIRMWARE:BOTH_CLOSED\n");
        serial::write(b"NVME:CLOSED\n");
    }

    fn restart(&mut self) {
        let now = self.now();
        self.disk.restart(now);
        if self.disk.device().is_some() {
            stop(b"OPEN_IN_RESET");
        }
        self.reaches(false);
        if self.start().is_err() {
            stop(b"RESTART");
        }
        self.reaches(true);
        serial::write(b"NVME:RESTART:SAME_DISK\n");
    }

    /// What the disk has to do at the end. The host wrote it on the disk.
    fn last(&mut self) -> u8 {
        let mut bytes = [0; 512];
        let operation = Operation::Read {
            sector: LAST,
            offset: 0,
            length: 512,
        };
        if self.request(operation, None, &mut bytes) != Ok(Completion::Success) {
            stop(b"LAST");
        }
        bytes[0]
    }

    /// Without its pages the controller can do nothing, also with bus mastering on.
    fn withheld(&mut self) {
        if iommu::withhold(self.requester).is_err() {
            stop(b"WITHHOLD");
        }
        self.reaches(false);
        let mut bytes = [0; 512];
        let read = Operation::Read {
            sector: FIRST,
            offset: 0,
            length: 512,
        };
        if self.request(read, None, &mut bytes).is_ok() || bytes != [0; 512] {
            stop(b"WITHHELD_BUT_READ");
        }
        if self.iommu == Iommu::Amd {
            serial::write(b"NVME:WITHHELD:STOPPED\n");
            let own = nvme::seen(Page::AdminSubmission)..nvme::seen(Page::Kept);
            return self.closed_for(|fault| own.contains(&fault.address));
        }
        serial::write(b"NVME:WITHHELD:NO_ANSWER\n");
        // A restart gives them back.
        self.restart();
        self.holds(FIRST, 3, 1);
    }

    /// The disk goes to memory that is not its own, and is closed for good.
    fn outside(&mut self, last: u8) {
        let usb = || xhci::own_page().unwrap_or_else(|| stop(b"USB_PAGE"));
        let (page, address) = match last {
            // Memory of the kernel, for its answers and for its commands.
            b'w' => (Page::AdminCompletion, self.guard),
            b'r' => (Page::AdminSubmission, self.guard),
            // Its own page that it may only read, for its answers.
            b'o' => (Page::AdminCompletion, nvme::seen(Page::Submission)),
            // A number that no page has, for its commands.
            b'n' => (Page::AdminSubmission, nvme::seen(Page::Kept)),
            // A page that only USB may read and write.
            b'W' => (Page::AdminCompletion, usb()),
            b'R' => (Page::AdminSubmission, usb()),
            _ => stop(b"UNKNOWN_END"),
        };
        // Beside a disk that has nothing there itself.
        if last.is_ascii_uppercase() && address <= nvme::seen(Page::Kept) {
            stop(b"USB_PAGE_SHARED");
        }
        let writes = page == Page::AdminCompletion;
        nvme::astray(page, address);
        let now = self.now();
        self.disk.restart(now);
        // `Io`: the kernel stopped it for the fault, before any end of the driver's patience.
        if self.start() != Err(Error::Io) {
            stop(b"OUTSIDE");
        }
        serial::write(b"NVME:OUTSIDE:STOPPED\n");
        self.closed_for(|fault| {
            fault.address == address && fault.write.is_none_or(|write| write == writes)
        });
    }

    /// A start does not use the second page of a read, so the disk starts and works. The controller
    /// reports the failed read as an error, and the driver would keep the disk after that. Only what
    /// the IOMMU recorded closes it.
    fn outside_later(&mut self) {
        nvme::astray_read_pair();
        let now = self.now();
        self.disk.restart(now);
        if self.start().is_err() {
            stop(b"LATER_START");
        }
        self.reaches(true);
        let read = Operation::Read {
            sector: FIRST,
            offset: 0,
            length: 8192,
        };
        let mut bytes = [0; 8192];
        if self.request(read, None, &mut bytes).is_ok()
            || bytes != [0; 8192]
            || self.disk.device().is_some()
        {
            stop(b"OPEN_WITH_FAULT");
        }
        serial::write(b"NVME:OUTSIDE:STOPPED\n");
        self.closed_for(|fault| {
            fault.address == nvme::seen(Page::Kept) && fault.write != Some(false)
        });
    }

    /// The disk sends an interrupt that names an entry of the table of the IOMMU, at the first
    /// command of its next start. All its other accesses are to its own pages.
    fn interrupts(&mut self) {
        /// The form of a message that names an entry, and here the first one. QEMU lets the old
        /// form pass whatever the kernel sets, so that form is not tried.
        const FIRST_ENTRY: u64 = iommu::INTERRUPTS | 1 << 4;
        if self.iommu == Iommu::Amd {
            // An ordinary interrupt, then NMI, INIT and one of the old controller. The unit of
            // QEMU refuses them without a record, so the disk goes on. The host reads from QEMU
            // that each was refused.
            for kind in [0, 4 << 8, 5 << 8, 7 << 8] {
                if !nvme::send_interrupts(self.requester, iommu::INTERRUPTS, kind) {
                    stop(b"NO_MESSAGES");
                }
                self.restart();
                self.holds(FIRST, 3, 1);
            }
            if iommu::state(self.requester) != Some((true, Ok(None))) {
                stop(b"FAULT");
            }
            return serial::write(b"NVME:INTERRUPT:SENT\n");
        }
        if !nvme::send_interrupts(self.requester, FIRST_ENTRY, 0) {
            stop(b"NO_MESSAGES");
        }
        let now = self.now();
        self.disk.restart(now);
        if self.start() != Err(Error::Io) {
            stop(b"INTERRUPT_PASSED");
        }
        serial::write(b"NVME:OUTSIDE:STOPPED\n");
        self.closed_for(|fault| fault.address == iommu::INTERRUPTS && fault.write == Some(true));
    }

    /// Two other devices have their interrupts on. Each is refused and recorded in the list that
    /// all devices share. The IOMMU of QEMU has one record, and keeps one for equal senders. So
    /// more of one device is only a fault of that device, but when both send before the kernel
    /// looked, a record is lost, and then the disk and USB stop too.
    fn neighbour(&mut self) {
        self.keyboard();
        send(0);
        send(0);
        self.holds(FIRST, 3, 1);
        if iommu::state(self.requester) != Some((true, Ok(None)))
            || iommu::state(USB) != Some((true, Ok(None)))
        {
            stop(b"NEIGHBOUR_BLAMED");
        }
        serial::write(b"NVME:NEIGHBOUR:REFUSED\n");
        send(0);
        send(1);
        self.stops_all();
    }

    /// A record was lost, so the disk and USB stop for good.
    fn stops_all(&mut self) {
        let lost = Err(iommu::Error::FaultOverflow);
        if [self.requester, USB]
            .iter()
            .any(|device| iommu::state(*device).map(|(_, fault)| fault) != Some(lost))
        {
            stop(b"NO_OVERFLOW");
        }
        self.usb_stops();
        // The disk finds it at its next request.
        if self.request(Operation::Flush, None, &mut []).is_ok() {
            stop(b"OPEN_WITH_FAULT");
        }
        self.stays_closed();
        serial::write(b"NVME:NEIGHBOUR:STOPS_ALL\n");
    }

    /// The sound card plays, or reaches for memory of the kernel, while the disk reads and USB
    /// works. Then a neighbour fills the one record of the IOMMU of QEMU after every tick of the
    /// sound, before anything reads it. One more fault in between would be a lost record.
    #[cfg(feature = "native-hda-beside")]
    fn sound(&mut self, lost: bool) {
        self.keyboard();
        match self.sound.take() {
            Some(opened) => self.beside(opened, lost),
            // The card found no memory. The disk was there before it, and goes on.
            None if super::hda_probe::no_memory() => {
                if !super::hda_probe::kept_off() {
                    stop(b"SOUND_REACHES");
                }
                self.holds(FIRST, 3, 1);
            }
            None => stop(b"NO_SOUND"),
        }
        if lost {
            return self.stops_all();
        }
        self.write(FIRST, 1, 1);
        if !self.flush()
            || iommu::state(self.requester) != Some((true, Ok(None)))
            || iommu::state(USB) != Some((true, Ok(None)))
        {
            stop(b"SOUND_BLAMED");
        }
        serial::write(b"NVME:SOUND_BESIDE:OK\n");
    }

    #[cfg(feature = "native-hda-beside")]
    fn beside(&mut self, opened: super::hda_probe::Opened, lost: bool) {
        let neighbour = nvme::marked(11);
        super::hda_probe::run(opened, |halfway| {
            if neighbour {
                if !lost && iommu::pending() {
                    stop(b"SOUND_RECORDED");
                }
                send(0);
                if !iommu::pending() {
                    stop(b"NEIGHBOUR_SILENT");
                }
            }
            if !lost {
                self.holds(FIRST, 3, 1);
            }
            if halfway {
                // Not flushed: the disk may still hold it when the computer ends.
                self.write(FIRST + 20, 1, 5);
                if let Some(end) = super::hda_probe::ending() {
                    // The sound first, because the card goes on by itself while the disk stops.
                    super::hda::cut();
                    if super::hda::runs() {
                        stop(b"SOUND_GOES_ON");
                    }
                    if self.shut_down().is_err() {
                        stop(b"SHUTDOWN");
                    }
                    serial::write(b"NVME:SHUT_DOWN:IN_SILENCE\n");
                    end();
                    stop(b"STILL_ON");
                }
            }
        });
    }

    fn usb_stops(&self) {
        let end = self.clock.now() + KEYBOARD_MS;
        while iommu::state(USB).is_some_and(|(open, _)| open) {
            if self.now() > end {
                stop(b"USB_OPEN");
            }
            spin_loop();
        }
        if xhci::running() {
            stop(b"USB_RUNS");
        }
    }

    /// The unit does not confirm a command for the disk in time. It then refuses the disk, USB
    /// and one more device for good, although it answers the next command.
    fn unconfirmed(&mut self) {
        const NEXT: u16 = 10 << 3;
        let failed = Err(iommu::Error::Timeout);
        self.keyboard();
        if iommu::state(USB) != Some((true, Ok(None))) || iommu::expire(self.requester) != failed {
            stop(b"EXPIRE");
        }
        if iommu::withhold(self.requester).is_err() {
            stop(b"WITHHOLD");
        }
        if [self.requester, USB].iter().any(|device| {
            iommu::state(*device).map(|(_, fault)| fault) != Some(failed.map(|()| None))
        }) || iommu::admit(NEXT) != failed
        {
            stop(b"UNIT_FORGOT");
        }
        self.usb_stops();
        self.stays_closed();
        serial::write(b"NVME:UNIT:REFUSES_ALL\n");
    }

    /// The port above the disk loses the check that USB relied on: neither of the two gets its
    /// entry back.
    fn unchecked(&mut self, lose: fn(), closed: &[u8]) {
        self.keyboard();
        lose();
        self.disk.restart(self.now());
        self.both_close(closed);
    }

    /// The disk has nothing to do and no restart, and it closes too.
    fn unchecked_idle(&mut self, lose: fn(), closed: &[u8]) {
        if xhci::starting() || xhci::running() {
            self.keyboard();
        }
        if self.disk.poll(self.now()) != Ok(true) {
            stop(b"NOT_IDLE");
        }
        lose();
        // What the disk broker asks at every tick.
        if self.disk.device().is_some() {
            stop(b"OPEN_WITHOUT_CHECK");
        }
        self.both_close(closed);
    }

    fn both_close(&mut self, closed: &[u8]) {
        while let Ok(ready) = self.disk.poll(self.now()) {
            if ready {
                stop(b"OPEN_WITHOUT_CHECK");
            }
            spin_loop();
        }
        let open = iommu::state(USB).is_some_and(|(open, _)| open);
        self.usb_stops();
        // Its pages closed first; the controller itself takes longer.
        if open && !xhci::stopping() {
            stop(b"USB_LATE");
        }
        let end = self.clock.now() + KEYBOARD_MS;
        while xhci::stopping() {
            if self.now() > end {
                stop(b"USB_STOPS");
            }
            spin_loop();
        }
        self.stays_closed();
        if iommu::state(USB).map_or(self.usb, |(open, _)| open) {
            stop(b"USB_ENTRY");
        }
        serial::write(closed);
    }

    /// This fault closed the disk: neither a restart nor a new start opens it again.
    fn closed_for(&mut self, expected: impl Fn(&Fault) -> bool) {
        let fault = iommu::state(self.requester).and_then(|(_, fault)| fault.ok()?);
        if !fault.is_some_and(|fault| {
            fault.requester == self.requester && fault.denied && expected(&fault)
        }) {
            stop(b"FAULT");
        }
        self.stays_closed();
    }

    fn stays_closed(&mut self) {
        self.reaches(false);
        if !intact(self.guard) {
            stop(b"GUARD");
        }
        let now = self.now();
        self.disk.restart(now);
        // `Io`: the request ended before the kernel saw the fault, so this start finds it.
        if !matches!(self.disk.poll(now), Err(Error::Io | Error::Offline))
            || self.disk.poll(now) != Err(Error::Offline)
            || self.disk.device().is_some()
            || !self.disk.revoked()
        {
            stop(b"OPEN_AFTER_FAULT");
        }
        self.reaches(false);
    }

    /// The keyboard works after all that the disk did.
    fn keyboard(&mut self) {
        let end = self.clock.now() + KEYBOARD_MS;
        self.usb = true;
        while !xhci::input_ready() {
            if self.now() > end {
                stop(b"KEYBOARD");
            }
            spin_loop();
        }
        self.now();
        if !xhci::running() {
            stop(b"USB_STOPPED");
        }
        serial::write(b"NVME:USB_BESIDE:OK\n");
    }

    fn shut_down(&mut self) -> Result<(), Error> {
        let now = self.now();
        self.disk
            .device()
            .ok_or(Error::Offline)?
            .begin_shutdown(now)?;
        loop {
            let now = self.now();
            let device = self.disk.device().ok_or(Error::Offline)?;
            if device.poll_shutdown(now)? {
                return Ok(());
            }
            spin_loop();
        }
    }
}

/// One interrupt of a test device that has no driver.
fn send(device: u64) {
    // SAFETY: `neighbour_interrupts` mapped this register of both test devices, which send one
    // message at each write. No driver uses them; the trial has the only processor.
    unsafe { ((nvme::NEIGHBOURS + device * PAGE + 0x60) as *mut u32).write_volatile(1) }
}

pub fn run(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    memory: &MemoryMap,
) {
    serial::write(b"NVME:BEGIN\n");
    let clock = Clock::calibrate().unwrap_or_else(|| stop(b"NO_TSC_RATE_FROM_PIT_OR_CPUID"));
    let path = match only_nvme(&mut nvme::config(), super::pci_root().last_bus) {
        Ok(path) => path,
        Err(NoTarget::Absent) => return serial::write(b"NVME:ABSENT\n"),
        Err(NoTarget::Several(skipped)) => {
            serial::hex(b"NVME:SCAN:LIMIT:", pci_core::bridge::MAX_PATH as u64);
            serial::hex(b"NVME:SCAN:SKIPPED:", u64::from(skipped));
            return serial::write(b"NVME:REFUSED:MULTIPLE\n");
        }
        Err(_) => stop(b"SCAN"),
    };
    for (index, (steps, sector_bytes)) in PLACES.into_iter().enumerate() {
        if steps != path.steps() {
            continue;
        }
        let drive = Drive {
            path: Path::new(steps).unwrap_or_else(|| stop(b"PATH")),
            kind: Kind::Nvme { namespace: 1 },
            identity: Identity {
                sector_bytes,
                sectors: DISK_BYTES / u64::from(sector_bytes),
                guid: Guid::new(GUID).unwrap_or_else(|| stop(b"GUID")),
            },
        };
        let found = match nvme::find(super::pci_root().last_bus, drive) {
            Ok(found) => found,
            Err(Refused::Absent) => stop(b"ROUTE"),
            Err(_) => stop(b"KIND"),
        };
        serial::write(b"NVME:PLACE:");
        serial::decimal(index as u64);
        serial::write(b"\n");
        let guard = frames
            .allocate(Owner::Kernel, fill)
            .unwrap_or_else(|_| stop(b"GUARD_PAGE"));
        if (iommu::IOVA_BASE..=nvme::seen(Page::Kept)).contains(&guard) {
            stop(b"GUARD_PLACE");
        }
        let place = nvme::place(steps).unwrap_or_else(|| stop(b"PLACE"));
        for (device, kind) in RESERVED {
            if nvme::marked(device) {
                xhci::firmware::KIND.store(kind, Ordering::Relaxed);
            }
        }
        // The sound fixture uses the same marker for a recorded fault, not a held USB reset.
        let held = nvme::marked(20) && !cfg!(feature = "native-hda-beside");
        xhci::firmware::IN_RESET.store(held || nvme::marked(18), Ordering::Relaxed);
        nvme::check_ports(discovery, &place, memory, frames, paging);
        let usb = |frames: &mut _, paging: &mut _| {
            xhci::start_session(discovery, Some(place), memory, frames, paging);
        };
        for (device, pretend) in [(13, iommu::FORBIDDEN), (14, iommu::NO_ANSWER)] {
            if nvme::marked(device) {
                iommu::PRETEND.store(pretend, Ordering::Relaxed);
            }
        }
        let first = index % 2 == 0;
        if first {
            usb(frames, paging);
        }
        // Not earlier: the takeover writes back what it read, and this bit would start a reset.
        xhci::firmware::HELD.store(held, Ordering::Relaxed);
        nvme::neighbour_interrupts(frames, paging);
        let requester = found.requester();
        let now = clock.now();
        let opened = found.open(discovery, frames, paging, memory, now);
        if !first {
            usb(frames, paging);
        }
        match opened {
            Ok(disk) => {
                #[cfg(feature = "native-hda-beside")]
                let sound = super::hda_probe::open(discovery, memory, frames, paging);
                // SAFETY: `open` mapped the registers here and nothing uses them before the
                // first `poll`. CC is at 0x14, aligned, and reading it changes nothing.
                let cc = unsafe { ((NVME_MMIO + 0x14) as *const u32).read_volatile() };
                serial::write(if cc & 1 == 1 {
                    b"NVME:FOUND:RUNNING\n"
                } else {
                    b"NVME:FOUND:STOPPED\n"
                });
                with_disk(Trial {
                    disk,
                    clock,
                    requester,
                    guard,
                    iommu: match (iommu::absent(discovery), discovery.has_ivrs) {
                        (true, _) => Iommu::Absent,
                        (_, false) => Iommu::Intel,
                        (_, true) => Iommu::Amd,
                    },
                    usb: first,
                    #[cfg(feature = "native-hda-beside")]
                    sound,
                })
            }
            Err(Refused::StillOpen) => stop(b"STILL_OPEN"),
            Err(Refused::Isolation) => serial::write(b"NVME:REFUSED:ISOLATION\n"),
            Err(Refused::Overlap) => serial::write(b"NVME:REFUSED:OVERLAP\n"),
            Err(_) => serial::write(b"NVME:REFUSED:ROUTE\n"),
        }
        return;
    }
    stop(b"UNEXPECTED_PATH");
}

// Its own frame: inlined, `run` would carry it on the 32-KiB stack while it opens the disk.
#[inline(never)]
fn with_disk(mut trial: Trial) {
    trial.reaches(false);
    // The kernel sees the new owner only after the reset, and a fast disk can be ready before that.
    let held = xhci::firmware::HELD.load(Ordering::Relaxed);
    if xhci::firmware::IN_RESET.load(Ordering::Relaxed) && !held {
        trial.reset_over();
    }
    if let Err(error) = trial.start() {
        serial::write(match error {
            Error::Invalid => b"NVME:REFUSED:OTHER_DISK\n",
            Error::Timeout => b"NVME:REFUSED:TIMEOUT\n",
            _ => b"NVME:REFUSED:FAULT\n",
        });
        if !trial.disk.revoked()
            || trial.disk.device().is_some()
            || trial.disk.poll(0) != Err(Error::Offline)
        {
            stop(b"OPEN");
        }
        return;
    }
    trial.reaches(true);
    serial::write(b"NVME:READY\n");
    if held {
        return trial.taken_in_use();
    }
    for sector in (FIRST..FIRST + 16).step_by(4) {
        trial.write(sector, 4, 1);
    }
    trial.holds(FIRST, 16, 1);
    trial.holds_pair(FIRST, |_| 1);
    // Parts of a larger sector, and a request over the edge between two of them.
    trial.write(FIRST + 3, 1, 2);
    trial.write(FIRST + 6, 4, 3);
    trial.holds(FIRST, 3, 1);
    trial.holds(FIRST + 3, 1, 2);
    trial.holds(FIRST + 4, 2, 1);
    trial.holds(FIRST + 6, 4, 3);
    trial.holds(FIRST + 10, 6, 1);
    serial::write(b"NVME:TRANSFER:OK\n");
    let end = Operation::Write {
        sector: DISK_BYTES / 512,
        count: 1,
    };
    if trial.request(end, Some(&[0; 512]), &mut []) != Err(Error::Range) {
        stop(b"RANGE");
    }
    if trial.flush() {
        serial::write(b"NVME:FLUSH:OK\n");
    } else {
        // The disk closed itself: the writes are uncertain and nothing more is sent.
        serial::write(b"NVME:FLUSH:UNKNOWN\n");
        if trial.request(Operation::Flush, None, &mut []).is_ok() {
            stop(b"OPEN_AFTER_FLUSH");
        }
    }
    trial.restart();
    trial.holds(FIRST + 6, 4, 3);
    trial.holds_pair(FIRST, |sector| match sector - FIRST {
        3 => 2,
        6..=9 => 3,
        _ => 1,
    });
    // A synthetic inbox on the same disk, after identity was checked again.
    let erased = super::install_token::erase(2048, |operation, input| {
        let mut data = [0; 512];
        match trial.request(operation, input, &mut data) {
            Ok(Completion::Success) => Some(data),
            _ => None,
        }
    });
    if erased != Ok(true) {
        let now = trial.now();
        trial.disk.close(now);
        stop(erased.err().unwrap_or(b"TOKEN_ABSENT"));
    }
    serial::write(b"NVME:TOKEN:ERASED\n");
    trial.write(FIRST + 16, 1, 4);
    if !trial.flush() {
        stop(b"SECOND_FLUSH");
    }
    if trial.iommu != Iommu::Absent {
        let last = trial.last();
        // On AMD that closes the disk, so it is an end of its own there.
        if trial.iommu == Iommu::Intel || last == b'a' {
            trial.withheld();
        }
        match last {
            b'a' | b'c' => {}
            b'p' if xhci::starting() || xhci::running() => {
                trial.unchecked(nvme::forget_ports, b"NVME:PORTS:BOTH_CLOSED\n");
                return serial::write(b"NVME:CLOSED\n");
            }
            // The disk is alone behind its port, so it goes on. The next start says nothing more.
            b'p' => {
                nvme::forget_ports();
                trial.restart();
                trial.restart();
                trial.holds(FIRST, 3, 1);
            }
            b'b' => {
                trial.unchecked(xhci::firmware::takes_back, b"NVME:FIRMWARE:BOTH_CLOSED\n");
                return serial::write(b"NVME:CLOSED\n");
            }
            b'i' => {
                trial.unchecked_idle(xhci::firmware::interrupts, b"NVME:FIRMWARE:BOTH_CLOSED\n");
                return serial::write(b"NVME:CLOSED\n");
            }
            b'q' => {
                trial.unchecked_idle(ports::open_other, b"NVME:PORTS:BOTH_CLOSED\n");
                return serial::write(b"NVME:CLOSED\n");
            }
            b'm' => {
                trial.unchecked_idle(
                    xhci::firmware::reaches_memory,
                    b"NVME:FIRMWARE:BOTH_CLOSED\n",
                );
                return serial::write(b"NVME:CLOSED\n");
            }
            #[cfg(feature = "native-hda-beside")]
            b'h' => trial.sound(false),
            #[cfg(feature = "native-hda-beside")]
            b'H' => {
                trial.sound(true);
                return serial::write(b"NVME:CLOSED\n");
            }
            b't' => trial.outside_later(),
            b'I' => trial.interrupts(),
            b'N' => trial.neighbour(),
            b'x' => trial.unconfirmed(),
            _ => trial.outside(last),
        }
        let goes_on =
            matches!(last, b'c' | b'p' | b'h') || last == b'I' && trial.iommu == Iommu::Amd;
        if !goes_on {
            if !matches!(last, b'x' | b'N') && (xhci::starting() || xhci::running()) {
                trial.keyboard();
            }
            return serial::write(b"NVME:CLOSED\n");
        }
    }
    if trial.shut_down().is_err() {
        stop(b"SHUTDOWN");
    }
    let now = trial.now();
    trial.disk.close(now);
    if !trial.disk.revoked()
        || trial.disk.device().is_some()
        || trial.disk.poll(now) != Err(Error::Offline)
    {
        stop(b"OPEN_AFTER_CLOSE");
    }
    trial.reaches(false);
    if trial.iommu != Iommu::Absent {
        serial::write(b"NVME:STOPPED:NO_ACCESS\n");
        if xhci::starting() || xhci::running() {
            trial.keyboard();
        }
    }
    serial::write(b"NVME:CLOSED\n");
}
