//! Issue 1755: kernel-only trial of `nvme` with an emulated disk (QEMU, IF=0, one CPU).
//!
//! The probe boots separately from its disposable disks. It requires a unique controller
//! at a known fixture path before checking the synthetic disk and writing the test pattern.
//! The host compares every image afterwards. This is no evidence for a physical disk.
use super::clock::Clock;
use super::nvme::{self, NvmeDisk, Pages, Refused};
use super::paging::{Paging, NVME_MMIO};
use super::FRAME_COUNT;
use crate::serial;
use boot_protocol::boot_disk::{Drive, Guid, Identity, Kind, Path};
use boot_protocol::MemoryMap;
use core::hint::spin_loop;
use kernel_core::Frames;
use nvme_driver::{Completion, Error, Operation, IDENTITY_BYTES};

/// The machine of the fixture has one root bus.
const LAST_BUS: u8 = 0xff;
const DISK_BYTES: u64 = 64 << 20;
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

struct Trial {
    disk: NvmeDisk,
    clock: Clock,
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
    fn now(&self) -> u64 {
        self.clock.now()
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
            let device = self.disk.device().ok_or(Error::Offline)?;
            if let Some(completion) = device.poll_into(now, output)? {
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

    fn restart(&mut self) {
        let now = self.now();
        self.disk.restart(now);
        if self.disk.device().is_some() {
            stop(b"OPEN_IN_RESET");
        }
        if self.start().is_err() {
            stop(b"RESTART");
        }
        serial::write(b"NVME:RESTART:SAME_DISK\n");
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

pub fn run(
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
    pages: Pages,
    memory: &MemoryMap,
) {
    serial::write(b"NVME:BEGIN\n");
    let clock = Clock::calibrate().unwrap_or_else(|| stop(b"NO_TSC_RATE_FROM_PIT_OR_CPUID"));
    let path = match nvme::only_path(LAST_BUS) {
        Ok(path) => path,
        Err(Refused::Absent) => return serial::write(b"NVME:ABSENT\n"),
        Err(Refused::Multiple { skipped }) => {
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
        let found = match nvme::find(LAST_BUS, drive) {
            Ok(found) => found,
            Err(Refused::Absent) => stop(b"ROUTE"),
            Err(_) => stop(b"KIND"),
        };
        serial::write(b"NVME:PLACE:");
        serial::decimal(index as u64);
        serial::write(b"\n");
        let now = clock.now();
        match found.open(frames, paging, pages, memory, now) {
            Ok(disk) => {
                // SAFETY: `open` mapped the registers here and nothing uses them before the
                // first `poll`. CC is at 0x14, aligned, and reading it changes nothing.
                let cc = unsafe { ((NVME_MMIO + 0x14) as *const u32).read_volatile() };
                serial::write(if cc & 1 == 1 {
                    b"NVME:FOUND:RUNNING\n"
                } else {
                    b"NVME:FOUND:STOPPED\n"
                });
                with_disk(Trial { disk, clock })
            }
            Err(Refused::StillOpen) => stop(b"STILL_OPEN"),
            Err(Refused::Overlap) => serial::write(b"NVME:REFUSED:OVERLAP\n"),
            Err(_) => serial::write(b"NVME:REFUSED:ROUTE\n"),
        }
        return;
    }
    stop(b"UNEXPECTED_PATH");
}

fn with_disk(mut trial: Trial) {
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
    serial::write(b"NVME:READY\n");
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
    serial::write(b"NVME:CLOSED\n");
}
