//! The existing volume broker serves a synthetic NVMe disk on
//! bus zero or behind a root port. Its fixed geometry, path and controller
//! name are fixture checks. They do not authenticate hardware. The IOMMU contains its DMA,
//! except on a machine without one.
//! Single CPU with interrupts disabled. No process has a disk right here.
use super::{runtime, Completion, Operation};
use crate::m2::{clock::Clock, nvme, paging::Paging, FRAME_COUNT};
use crate::serial;
use boot_protocol::{
    acpi::Discovery,
    boot_disk::{BootDisk, Drive, Kind},
    MemoryMap,
};
use kernel_core::Frames;
use nvme_driver::{Device, Error, Mapped, IDENTITY_BYTES};

pub(super) struct Controller {
    pub(super) drive: Option<Drive>,
    pub(super) capacity: u64,
    pub(super) disk: nvme::NvmeDisk,
    pub(super) clock: Clock,
}
impl Controller {
    pub(super) fn device(&mut self) -> Result<&mut Device<Mapped>, Error> {
        self.disk.device().ok_or(Error::Offline)
    }
    pub(super) fn poll(&mut self, bytes: &mut [u8]) -> Result<Option<Completion>, Error> {
        self.disk.completion(self.clock.now(), bytes)
    }
    fn request(&mut self, op: Operation, input: Option<&[u8]>) -> Option<[u8; 512]> {
        let now = self.clock.now();
        self.device().ok()?.submit(op, input, now).ok()?;
        let mut bytes = [0; 512];
        loop {
            match self.poll(&mut bytes).ok()? {
                Some(Completion::Success) => return Some(bytes),
                Some(_) => return None,
                None => core::hint::spin_loop(),
            }
        }
    }
}

pub(in crate::m2) fn open_nvme(
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    kernel: &mut Paging,
    memory: &MemoryMap,
) {
    let (found, drive) = match crate::m2::disk() {
        BootDisk::Captured {
            drive,
            data,
            last_bus,
            ..
        } if drive.kind == (Kind::Nvme { namespace: 1 })
            && drive.identity.sector_bytes == 512
            && data.count > 0
            && nvme::vm_slot(last_bus).is_some()
            && matches!(drive.identity.size(), Some(524_288 | 67_108_864)) =>
        {
            (nvme::find(last_bus, drive), Some(drive))
        }
        BootDisk::Installer { last_bus, .. } => (nvme::target(last_bus), None),
        _ => serial::fail(b"NVME_FIXTURE"),
    };
    let found = found
        .ok()
        .filter(nvme::Found::vm_endpoint)
        .unwrap_or_else(|| serial::fail(b"NVME_ROUTE"));
    let clock = Clock::calibrate().unwrap_or_else(|| super::super::no_clock(b"NVME_CLOCK"));
    let mut disk = found
        .open(discovery, frames, kernel, memory, clock.now())
        .unwrap_or_else(|refused| {
            serial::fail(match refused {
                nvme::Refused::Isolation => b"NVME_ISOLATION",
                _ => b"NVME_OPEN",
            })
        });
    loop {
        match disk.poll(clock.now()) {
            Ok(true) => break,
            Ok(false) => core::hint::spin_loop(),
            Err(Error::Invalid)
                if drive.is_none() && disk.rejected_sector_bytes() == Some(4096) =>
            {
                // The guard has revoked the route. Leave the target offline and
                // report the refusal through the ordinary installer.
                let r = runtime();
                r.lanes[0].offline = -14;
                r.target_sector_mismatch = true;
                return;
            }
            Err(_) => serial::fail(b"NVME_START"),
        }
    }
    let capacity = disk
        .device()
        .and_then(|d| d.disk())
        .expect("guarded disk")
        .capacity;
    let mut device = Controller {
        drive,
        disk,
        clock,
        capacity,
    };
    const NAME: &[u8] = b"BARYON-TEST-EMPTY";
    let mut name = [0; IDENTITY_BYTES];
    name[..NAME.len()].copy_from_slice(NAME);
    if !device
        .request(Operation::Identity, None)
        .is_some_and(|reply| reply[..IDENTITY_BYTES] == name)
    {
        device.disk.close(clock.now());
        serial::fail(b"NVME_NAME");
    }
    if let BootDisk::Captured { store, .. } = crate::m2::disk() {
        match crate::m2::install_token::erase(store.first, |op, input| device.request(op, input)) {
            Ok(true) => serial::write(b"INSTALL_TOKEN:ERASED\n"),
            Ok(false) => {}
            Err(reason) => {
                device.disk.close(clock.now());
                super::token::stop(reason);
            }
        }
        serial::write(b"NVME:INSTALLED\n");
    } else {
        serial::write(b"NVME:TARGET\n");
    }
    let r = runtime();
    r.lanes[0].nvme = Some(device);
    r.lanes[0].policy.reset_completed(true).unwrap();
    r.confirmed = drive;
}
