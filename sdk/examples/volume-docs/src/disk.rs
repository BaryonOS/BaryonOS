//! A scoped block capability as a `volume_core::Disk`, shared by the volume
//! service and the S09 archive portal. The kernel broker enforces the scope
//! and rights; this adapter only splits long reads into broker-sized requests.
use nieuw_os_sdk_runtime::{
    block::{read_batch, Unflushed, READ_RUN_MAX, RUN_MAX},
    native, BlockDevice, Error,
};
use volume_core::{Disk, Status, SECTOR};

use crate::support;

pub const POLL_LIMIT: usize = 200_000;
/// The kernel ends every request within its own time budget. A number of polls ends
/// sooner the less the other processes do, and leaves the request outstanding.
const UNTIL_KERNEL: usize = usize::MAX;

pub fn tick() {
    support::put(8, support::word(8).wrapping_add(1));
}

pub fn status(error: Error) -> Status {
    match error {
        Error::Kernel(code) => Status::from_code(code.into()),
        _ => Status::Protocol,
    }
}

/// 100 Hz ticks: the longest flush of the kernel itself, the longest reset after it (of an
/// NVMe disk) and one second.
const WAIT_ENDS: u64 = 3_000 + 3_000 + 100;
/// A failed request resets the disk, and until that ends each new one gets -8, which the
/// kernel then did not take. Nobody may see that as another failure. The same answer comes
/// while the kernel asks this disk for a recovery start (0x95).
fn submit(request: impl Fn() -> Result<u64, Error>) -> Result<u64, Error> {
    let mut end = None;
    let mut polls = 0;
    loop {
        match request() {
            Err(error) if error.is_again() => {
                polls += 1;
                // Older profiles have no clock.
                let late = match native::monotonic_ticks() {
                    Ok(now) => now >= *end.get_or_insert(now + WAIT_ENDS),
                    Err(_) => polls >= POLL_LIMIT,
                };
                if late {
                    return Err(error);
                }
                native::yield_now()?;
            }
            result => return result,
        }
    }
}

pub struct NativeDisk {
    device: BlockDevice,
    unflushed: Unflushed,
    read_max: usize,
}

impl NativeDisk {
    pub fn new(device: BlockDevice) -> Self {
        Self {
            device,
            unflushed: Unflushed::default(),
            read_max: RUN_MAX,
        }
    }

    /// Enable larger reads only when this kernel explicitly advertises support.
    pub fn with_read_pair(mut self, available: bool) -> Self {
        self.read_max = if available { READ_RUN_MAX } else { RUN_MAX };
        self
    }
}

impl Disk for NativeDisk {
    fn read_batch_max(&self) -> usize {
        self.read_max
    }
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        self.read_run(sector, buffer)
    }
    fn read_run(&mut self, first: u64, buffer: &mut [u8]) -> Result<(), Status> {
        let mut offset = 0;
        while offset < buffer.len() {
            let length = read_batch(self.read_max, buffer.len() - offset);
            let run = &mut buffer[offset..offset + length];
            let sector = first + (offset / SECTOR) as u64;
            tick();
            let ticket = submit(|| native::block_read(self.device, sector, 0, run.len() as u64))
                .map_err(status)?;
            let resets =
                native::block_wait(self.device, ticket, run, UNTIL_KERNEL).map_err(status)?;
            self.unflushed.used(resets);
            offset += length;
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        tick();
        let ticket = submit(|| native::block_write(self.device, sector, buffer)).map_err(status)?;
        let resets =
            native::block_wait(self.device, ticket, &mut [], UNTIL_KERNEL).map_err(status)?;
        self.unflushed.used(resets);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        tick();
        let result = submit(|| native::block_flush(self.device))
            .and_then(|ticket| native::block_wait(self.device, ticket, &mut [], UNTIL_KERNEL));
        self.unflushed.flushed(result).map_err(status)
    }
    fn settle(&mut self) -> Result<(), Status> {
        if self.unflushed.is_empty() {
            return Ok(());
        }
        self.flush()
    }
}
