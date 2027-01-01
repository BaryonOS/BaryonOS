//! The volume broker serves one NVMe disk: the recorded one, or the only one as the target of
//! an installation. `nvme::held` keeps this to virtual machines. The IOMMU contains its DMA,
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
use nvme_driver::{Device, Error, Mapped};
use pci_core::bridge::PciPath;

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
    fn stop(&mut self) -> Result<(), Error> {
        let now = self.clock.now();
        self.device()?.begin_shutdown(now)?;
        loop {
            let now = self.clock.now();
            if self.device()?.poll_shutdown(now)? {
                return Ok(());
            }
            core::hint::spin_loop();
        }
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

/// Tells the disk that the power goes off or the computer restarts, and waits for its answer: 5 s,
/// or what the disk asks for, together at most 60 s. For the end of the session, when no process is left.
/// Without an answer the computer goes on: what was saved was flushed before, and the disk then
/// counts a loss of power.
#[cfg(not(any(
    feature = "native-window-session-probe",
    feature = "native-session-route",
    feature = "native-smp"
)))]
pub(in crate::m2) fn stop_nvme(_restart: bool) {
    let Some(port) = &mut runtime().lanes[0].nvme else {
        return;
    };
    #[cfg(feature = "acpi-s5-core")]
    crate::stop_screen::stopping_disk(_restart);
    serial::write(match port.stop() {
        Ok(()) => b"NVME:STOPPED\n",
        Err(Error::Timeout) => b"NVME:NOT_STOPPED:TIME\n",
        Err(_) => b"NVME:NOT_STOPPED\n",
    });
    port.disk.close(port.clock.now());
}

/// Why the disk did not start. Without a record there is no other disk that this one could be.
fn start_code(error: Error, recorded: bool) -> &'static [u8] {
    match error {
        Error::Timeout => b"NVME_START_TIME",
        Error::Invalid if cfg!(feature = "trial-computer") && !recorded => b"OTHER_SIZE",
        Error::Invalid if recorded => b"NVME_START_OTHER",
        Error::Invalid | Error::Unsupported => b"NVME_START_KIND",
        _ => b"NVME_START",
    }
}

pub(in crate::m2) fn open_nvme(
    discovery: &Discovery,
    path: &PciPath,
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
            && data.count > 0 =>
        {
            (nvme::find(last_bus, drive), Some(drive))
        }
        BootDisk::Installer { last_bus, .. } => (nvme::target(last_bus, path), None),
        _ => nvme::stop(b"NVME_RECORD"),
    };
    let found = found.unwrap_or_else(|_| match drive {
        Some(_) => nvme::stop(b"NVME_MOVED"),
        None => nvme::stop(b"NVME_ROUTE"),
    });
    let clock = Clock::calibrate().unwrap_or_else(|| super::super::no_clock(b"NVME_CLOCK"));
    let mut disk = found
        .open(discovery, frames, kernel, memory, clock.now())
        .unwrap_or_else(|refused| {
            nvme::stop(match refused {
                nvme::Refused::Isolation => b"NVME_ISOLATION",
                _ => b"NVME_OPEN",
            })
        });
    loop {
        match disk.poll(clock.now()) {
            Ok(true) => break,
            Ok(false) => core::hint::spin_loop(),
            Err(Error::Invalid)
                if !cfg!(feature = "trial-computer")
                    && drive.is_none()
                    && disk.rejected_sector_bytes() == Some(4096) =>
            {
                // The guard has revoked the route. Leave the target offline and
                // report the refusal through the ordinary installer.
                let r = runtime();
                r.lanes[0].offline = -14;
                r.target_sector_mismatch = true;
                return;
            }
            Err(error) => nvme::stop(start_code(error, drive.is_some())),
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
