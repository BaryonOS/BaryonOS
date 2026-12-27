#![no_std]
#![forbid(unsafe_code)]
//! Read-only AHCI controller inventory (AHCI 1.3.1, sections 3.1 and 3.3).
//! A link observation does not identify a disk or grant access to it.

use driver_core::PciDeviceDescriptor;

const CAP: u32 = 0x00;
const GHC: u32 = 0x04;
const PI: u32 = 0x0c;
const AHCI_ENABLE: u32 = 1 << 31;
const HBA_RESET: u32 = 1;

/// Detection state from the low four bits of PxSSTS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    NoDevice,
    PresentNoLink,
    Established,
    Offline,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// Ports implemented by the controller, indexed by hardware port number.
    pub implemented: u32,
    /// Unimplemented ports are absent. Hotplug can change a link between reads.
    pub ports: [Option<Link>; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    WrongDevice,
    OutOfBounds,
    Unavailable,
    Inactive,
    InvalidPorts,
    ReservedDetection,
}

/// Sample the implemented links without changing controller state.
///
/// The caller binds BAR5 to this function, keeps its device mapping valid for
/// the call and supplies its size in bytes. Each read must perform one ordered,
/// aligned 32-bit device access at the given byte offset and return the value
/// in native byte order, or None on failure. The two GHC samples cannot rule
/// out a reset that starts and completes between them.
pub fn probe(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    mut read: impl FnMut(u32) -> Option<u32>,
) -> Result<Snapshot, Error> {
    if matches!(device.vendor_id, 0 | u16::MAX)
        || (device.class, device.subclass, device.programming_interface) != (0x01, 0x06, 0x01)
    {
        return Err(Error::WrongDevice);
    }

    let mut register = |offset: u32| {
        if u64::from(offset) + 4 > mapped_bytes {
            return Err(Error::OutOfBounds);
        }
        let value = read(offset).ok_or(Error::Unavailable)?;
        // PI can legitimately have all bits set on a 32-port controller.
        if value == u32::MAX && offset != PI {
            return Err(Error::Unavailable);
        }
        if offset == GHC && value & (AHCI_ENABLE | HBA_RESET) != AHCI_ENABLE {
            return Err(Error::Inactive);
        }
        Ok(value)
    };

    register(GHC)?;
    let capacity = (register(CAP)? & 0x1f) + 1;
    let implemented = register(PI)?;
    // CAP.NP bounds the count, not the highest port number in a sparse PI.
    if implemented == 0 || implemented.count_ones() > capacity {
        return Err(Error::InvalidPorts);
    }

    let mut ports = [None; 32];
    for (index, link) in ports.iter_mut().enumerate() {
        if implemented & (1 << index) == 0 {
            continue;
        }
        let ssts = 0x100 + 0x80 * index as u32 + 0x28;
        *link = Some(match register(ssts)? & 0x0f {
            0 => Link::NoDevice,
            1 => Link::PresentNoLink,
            3 => Link::Established,
            4 => Link::Offline,
            _ => return Err(Error::ReservedDetection),
        });
    }
    register(GHC)?;
    Ok(Snapshot { implemented, ports })
}
