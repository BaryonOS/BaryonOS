//! The check of the numbers in requests, in the ports above the NVMe disk.
//!
//! The registers for it lie in the part of configuration space that only memory reaches. The
//! kernel maps that one page of each port, and nothing of any other device. `pci_core::acs`
//! compares the page with the usual configuration space before it writes.
//!
//! Nothing depends on the answer yet: USB stays off beside a disk behind a bridge (U10), and
//! the disk goes on alone when a port does not check.
use super::paging::{Paging, PORT_CONFIG, PORT_PAGES};
use super::FRAME_COUNT;
use crate::serial;
use boot_protocol::{acpi::Discovery, MemoryMap};
use core::arch::asm;
use kernel_core::{Frames, PAGE};
use pci_core::acs::{AcsError, Checked, ExtendedConfig};
use pci_core::route::Route;
use pci_core::{ConfigError, Mechanism1, PciAddress, PciConfigAccess};

/// The ports above one device. Each of them checks the numbers.
pub struct Ports {
    space: Space,
    checked: Checked,
}

impl Ports {
    /// Lets every port above the device check, before the device gets its first entry. At most
    /// once in a start, for the one disk: the pages stay mapped. `None` for a device on bus 0.
    pub fn check(
        route: &Route,
        pci: &mut Mechanism1,
        discovery: &Discovery,
        memory: &MemoryMap,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut Paging,
    ) -> Option<Self> {
        route.root_bridge()?;
        let Some(space) = Space::map(route, pci, discovery, memory, frames, paging) else {
            serial::write(b"IOMMU:DISK:PORTS:NO_CONFIG\n");
            return None;
        };
        match route.check_source(&mut space.with(pci)) {
            Ok(checked) => {
                serial::write(b"IOMMU:DISK:PORTS:CHECKED\n");
                for (bridge, &missing) in checked.missing().iter().enumerate() {
                    if missing != 0 {
                        serial::hex(
                            b"IOMMU:DISK:PORT_MISSING:",
                            (bridge as u64) << 16 | u64::from(missing),
                        );
                    }
                }
                Some(Self { space, checked })
            }
            Err(error) => {
                serial::hex(b"IOMMU:DISK:PORTS:UNCHECKED:", number(error));
                None
            }
        }
    }

    /// Whether they still check. Ask before the device gets its entry again.
    pub fn hold(&self, pci: &mut Mechanism1) -> bool {
        let held = self.checked.holds(&mut self.space.with(pci));
        if let Err(error) = held {
            serial::hex(b"IOMMU:DISK:PORTS:LOST:", number(error));
        }
        held.is_ok()
    }

    /// Turns the check of the first port off, as a reset could.
    #[cfg(feature = "native-nvme-probe")]
    pub fn forget(&self, pci: &mut Mechanism1) -> bool {
        let Some(port) = self.space.ports[0] else {
            return false;
        };
        let mut space = self.space.with(pci);
        let mut at = 0x100;
        while at != 0 {
            let Ok(head) = space.read_extended(port, at) else {
                return false;
            };
            if head as u16 == 0x0d {
                return space.write_extended(port, at + 6, 0).is_ok();
            }
            at = (head >> 20) as u16;
        }
        false
    }
}

fn number(error: AcsError) -> u64 {
    match error {
        AcsError::Route(_) => 1,
        AcsError::Ports => 2,
        AcsError::Mismatch => 3,
        AcsError::Capabilities => 4,
        AcsError::Absent => 5,
        AcsError::Refused => 6,
        AcsError::Changed => 7,
    }
}

/// The ports whose page is mapped, in the order of the window.
struct Space {
    ports: [Option<PciAddress>; PORT_PAGES],
}

impl Space {
    fn map(
        route: &Route,
        pci: &mut Mechanism1,
        discovery: &Discovery,
        memory: &MemoryMap,
        frames: &mut Frames<FRAME_COUNT>,
        paging: &mut Paging,
    ) -> Option<Self> {
        let mut ports = [None; PORT_PAGES];
        let mut pages = [0; PORT_PAGES];
        // The root port and the lower port of each switch, as in `pci_core::acs`.
        let wanted = route.bridges().iter().step_by(2);
        for ((slot, page), &port) in ports.iter_mut().zip(&mut pages).zip(wanted) {
            *page = discovery.configuration_page(memory, [port.bus, port.device, port.function])?;
            *slot = Some(port);
        }
        // The table is of the firmware. A device with registers at that place would get what the
        // kernel writes there. Without an answer it counts as such a place.
        let ranges = pages.map(|page| {
            let page = if page == 0 { pages[0] } else { page };
            (true, page, page + PAGE)
        });
        if pci_core::windows::in_use(pci, ranges) != Ok(false) {
            return None;
        }
        for ((&page, _), at) in pages
            .iter()
            .zip(ports.iter().flatten())
            .zip((PORT_CONFIG..).step_by(PAGE as usize))
        {
            paging.map_native_device(frames, at, page).ok()?;
        }
        Some(Self { ports })
    }

    fn with<'a>(&'a self, pci: &'a mut Mechanism1) -> Extended<'a> {
        Extended { space: self, pci }
    }
}

/// Both ways to the configuration space.
struct Extended<'a> {
    space: &'a Space,
    pci: &'a mut Mechanism1,
}

impl Extended<'_> {
    /// Where the kernel sees this register of `bytes` bytes.
    fn at(&self, address: PciAddress, offset: u16, bytes: u16) -> Result<u64, ConfigError> {
        if !offset.is_multiple_of(bytes) || u64::from(offset) >= PAGE {
            return Err(ConfigError::InvalidOffset);
        }
        let port = (self.space.ports.iter()).position(|port| *port == Some(address));
        let port = port.ok_or(ConfigError::WrongFunction)?;
        Ok(PORT_CONFIG + port as u64 * PAGE + u64::from(offset))
    }
}

impl PciConfigAccess for Extended<'_> {
    fn read_u32(&mut self, address: PciAddress, offset: u8) -> Result<u32, ConfigError> {
        self.pci.read_u32(address, offset)
    }
    fn write_u32(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u32,
    ) -> Result<(), ConfigError> {
        self.pci.write_u32(address, offset, value)
    }
    fn write_u16(
        &mut self,
        address: PciAddress,
        offset: u8,
        value: u16,
    ) -> Result<(), ConfigError> {
        self.pci.write_u16(address, offset, value)
    }
}

impl ExtendedConfig for Extended<'_> {
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError> {
        let at = self.at(address, offset, 4)?;
        let value: u32;
        // SAFETY: `Space::map` mapped this page of the port here, supervisor, uncached and never
        // executable, and `at` keeps the aligned register inside it. Some processors reach this
        // space only through EAX, so the instruction is fixed.
        unsafe {
            asm!("mov eax, dword ptr [{at}]", at = in(reg) at, out("eax") value,
                options(nostack, preserves_flags, readonly));
        }
        Ok(value)
    }
    fn write_extended(
        &mut self,
        address: PciAddress,
        offset: u16,
        value: u16,
    ) -> Result<(), ConfigError> {
        let at = self.at(address, offset, 2)?;
        // SAFETY: As in `read_extended`. The port is no memory of the kernel, and the caller
        // reads the value back, which also waits for the write.
        unsafe {
            asm!("mov word ptr [{at}], ax", at = in(reg) at, in("ax") value,
                options(nostack, preserves_flags));
        }
        Ok(())
    }
}
