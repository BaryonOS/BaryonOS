//! A scoped block capability as a `volume_core::Disk`, shared by the volume
//! service and the S09 archive portal. The kernel broker enforces the scope
//! and rights; this adapter only splits long reads into broker-sized requests.
use nieuw_os_sdk_runtime::{block::RUN_MAX, native, BlockDevice, Error};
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
        Error::Kernel(code) => Status::from_code(code),
        _ => Status::Protocol,
    }
}

pub struct NativeDisk {
    pub device: BlockDevice,
}

impl Disk for NativeDisk {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        self.read_run(sector, buffer)
    }
    fn read_run(&mut self, first: u64, buffer: &mut [u8]) -> Result<(), Status> {
        for (sector, run) in (first..)
            .step_by(RUN_MAX / SECTOR)
            .zip(buffer.chunks_mut(RUN_MAX))
        {
            tick();
            let ticket =
                native::block_read(self.device, sector, 0, run.len() as u64).map_err(status)?;
            native::block_wait(self.device, ticket, run, UNTIL_KERNEL).map_err(status)?;
        }
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        tick();
        let ticket = native::block_write(self.device, sector, buffer).map_err(status)?;
        native::block_wait(self.device, ticket, &mut [], UNTIL_KERNEL).map_err(status)
    }
    fn flush(&mut self) -> Result<(), Status> {
        tick();
        let ticket = native::block_flush(self.device).map_err(status)?;
        native::block_wait(self.device, ticket, &mut [], UNTIL_KERNEL).map_err(status)
    }
}
