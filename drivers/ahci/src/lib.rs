#![no_std]
#![forbid(unsafe_code)]
//! AHCI controller inventory (AHCI 1.3.1, sections 3.1 and 3.3), read-only
//! by default, with a separate explicitly opted-in controller-local Writer.
//! A link observation does not identify a disk or grant access to it.

pub mod command;
pub mod reader;

use driver_core::{PciAddress, PciDeviceDescriptor};

const CAP: u32 = 0x00;
const GHC: u32 = 0x04;
const PI: u32 = 0x0c;
const VS: u32 = 0x10;
const CAP2: u32 = 0x24;
const BOHC: u32 = 0x28;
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

/// Negotiated SATA generation, not a transfer-rate measurement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speed {
    Gen1,
    Gen2,
    Gen3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Power {
    Active,
    Partial,
    Slumber,
    DevSleep,
}

/// Fields from one PxSSTS sample. Neither link nor power proves disk readiness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortStatus {
    pub link: Link,
    pub speed: Option<Speed>,
    pub power: Option<Power>,
}

/// Read the same ports as [`probe`] under the same BAR5 and ordering contract.
/// An absent entry is an unimplemented port. Report speed and power only on
/// established links and leave unknown or reserved fields unset independently.
pub fn probe_ports(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<[Option<PortStatus>; 32], Error> {
    Ok(probe_controller(device, mapped_bytes, read)?.ports)
}

/// Host capabilities and port observations from one scan. Controller support
/// does not establish drive capabilities or grant permission to start DMA.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerStatus {
    /// Number of command slots per port, from 1 to 32.
    pub command_slots: u8,
    pub supports_64_bit: bool,
    /// Native command queuing support in the host controller.
    pub supports_ncq: bool,
    pub ports: [Option<PortStatus>; 32],
}

/// Sample the controller under the same BAR5 and ordering contract as [`probe`].
pub fn probe_controller(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<ControllerStatus, Error> {
    let mut ports = [None; 32];
    let (cap, _) = scan(device, mapped_bytes, read, |index, link, status| {
        // AHCI 1.3.1 section 3.3.10, SPD and IPM.
        let speed = match (link, (status >> 4) & 0xf) {
            (Link::Established, 1) => Some(Speed::Gen1),
            (Link::Established, 2) => Some(Speed::Gen2),
            (Link::Established, 3) => Some(Speed::Gen3),
            _ => None,
        };
        let power = match (link, (status >> 8) & 0xf) {
            (Link::Established, 1) => Some(Power::Active),
            (Link::Established, 2) => Some(Power::Partial),
            (Link::Established, 6) => Some(Power::Slumber),
            (Link::Established, 8) => Some(Power::DevSleep),
            _ => None,
        };
        ports[index] = Some(PortStatus { link, speed, power });
    })?;
    // AHCI 1.3.1 section 3.1.1. NCS is zero-based.
    Ok(ControllerStatus {
        command_slots: ((cap >> 8) & 0x1f) as u8 + 1,
        supports_64_bit: cap & (1 << 31) != 0,
        supports_ncq: cap & (1 << 30) != 0,
        ports,
    })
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
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<Snapshot, Error> {
    let mut ports = [None; 32];
    let (_, implemented) = scan(device, mapped_bytes, read, |index, link, _| {
        ports[index] = Some(link);
    })?;
    Ok(Snapshot { implemented, ports })
}

/// Check a type-0 snapshot against the complete firmware-assigned BAR5 range
/// in PCI bus addresses (AHCI 1.3.1 §2.1.11). No sizing writes or MMIO.
///
/// The caller must independently bind the snapshot and range to the same PCI
/// function, prove the extent and maintain ownership through the probe.
/// Success grants no mapping. Pass only the mapped length to the reader.
pub fn validate_abar(
    address: PciAddress,
    config: &[u8; 256],
    window: core::ops::Range<u64>,
) -> Result<PciDeviceDescriptor, Error> {
    let device =
        PciDeviceDescriptor::from_type0_config(address, config).map_err(|_| Error::WrongDevice)?;
    check_controller(&device)?;
    let command = u16::from_le_bytes([config[4], config[5]]);
    if command == u16::MAX || command & 2 == 0 {
        return Err(Error::Inactive);
    }

    // Walk the low words. A 64-bit BAR4 consumes the supposed ABAR.
    let mut offset = 0x10;
    while offset < 0x24 {
        offset += match config[offset] & 7 {
            4 => 8,
            6 => return Err(Error::WrongDevice),
            _ => 4,
        };
    }
    // BAR5 must be a non-prefetchable 32-bit memory BAR.
    if offset != 0x24 || config[0x24] & 0x0f != 0 {
        return Err(Error::WrongDevice);
    }

    let base = u32::from_le_bytes([config[0x24], config[0x25], config[0x26], config[0x27]]);
    // Even port zero needs the generic registers and one 128-byte port block.
    let size = window
        .end
        .checked_sub(window.start)
        .ok_or(Error::OutOfBounds)?;
    if base == 0
        || u64::from(base) != window.start
        || window.end > 1 << 32
        || size < 512
        || !size.is_power_of_two()
        || !window.start.is_multiple_of(size)
    {
        return Err(Error::OutOfBounds);
    }
    Ok(device)
}

fn check_controller(device: &PciDeviceDescriptor) -> Result<(), Error> {
    if matches!(device.vendor_id, 0 | u16::MAX)
        || (device.class, device.subclass, device.programming_interface) != (0x01, 0x06, 0x01)
    {
        return Err(Error::WrongDevice);
    }
    Ok(())
}

/// Independent semaphore and cleanup flags from a single BOHC read.
/// An OS request can coexist with BIOS ownership during a transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handoff {
    pub bios_owned: bool,
    pub os_owned: bool,
    pub bios_busy: bool,
}

/// Observe firmware handoff under the BAR5 and ordering contract of [`probe`].
/// Returns `None` if the controller does not advertise the mechanism. Neither
/// absence nor a sample grants ownership. No semaphore is set or cleared.
pub fn probe_handoff(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<Option<Handoff>, Error> {
    let mut register = registers(device, mapped_bytes, read)?;
    // AHCI 1.3.1 §§3.1.5, 3.1.10–11. CAP2 and BOHC first appear in 1.2.
    let supported = match register(VS)? {
        0x0000_0905 | 0x0001_0000 | 0x0001_0100 => false,
        0x0001_0200 | 0x0001_0300 | 0x0001_0301 => register(CAP2)? & 1 != 0,
        _ => return Err(Error::Unavailable),
    };
    let handoff = if supported {
        let flags = register(BOHC)?;
        Some(Handoff {
            bios_owned: flags & 1 != 0,
            os_owned: flags & 2 != 0,
            bios_busy: flags & (1 << 4) != 0,
        })
    } else {
        None
    };
    register(GHC)?;
    Ok(handoff)
}

fn registers(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    mut read: impl FnMut(u32) -> Option<u32>,
) -> Result<impl FnMut(u32) -> Result<u32, Error>, Error> {
    check_controller(device)?;
    let mut register = move |offset: u32| {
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
    Ok(register)
}

fn port_map(register: &mut impl FnMut(u32) -> Result<u32, Error>) -> Result<(u32, u32), Error> {
    let cap = register(CAP)?;
    let capacity = (cap & 0x1f) + 1;
    let implemented = register(PI)?;
    // CAP.NP bounds the count, not the highest port number in a sparse PI.
    if implemented == 0 || implemented.count_ones() > capacity {
        return Err(Error::InvalidPorts);
    }
    Ok((cap, implemented))
}

/// Initial device signature reported by the controller, not an identity or readiness test.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Signature {
    Ata,
    Atapi,
}

/// Sample PxSIG under the same mapping and ordering contract as [`probe`].
/// Only classify a known signature between matching active link samples.
/// Hotplug between samples can go undetected. Never use this to select a write target.
pub fn probe_signature(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    port: u8,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<Option<Signature>, Error> {
    Ok(
        match active_port_register(device, mapped_bytes, port, 0x24, read)? {
            Some(0x0000_0101) => Some(Signature::Ata),
            Some(0xeb14_0101) => Some(Signature::Atapi),
            _ => None,
        },
    )
}

/// Flags from the controller's last task file copy (AHCI 1.3.1 section 3.3.8).
/// They can be stale and do not establish readiness or permission to issue commands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskFile {
    pub busy: bool,
    pub data_request: bool,
    /// The error register only when the status ERR bit is set. Zero is possible.
    pub error: Option<u8>,
}

/// Sample PxTFD between matching active link samples under the mapping and
/// ordering contract of [`probe`]. A replacement between reads can go undetected.
pub fn probe_task_file(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    port: u8,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<Option<TaskFile>, Error> {
    Ok(
        active_port_register(device, mapped_bytes, port, 0x20, read)?.map(|value| TaskFile {
            busy: value & (1 << 7) != 0,
            data_request: value & (1 << 3) != 0,
            error: (value & 1 != 0).then_some((value >> 8) as u8),
        }),
    )
}

fn active_port_register(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    port: u8,
    offset: u32,
    read: impl FnMut(u32) -> Option<u32>,
) -> Result<Option<u32>, Error> {
    if port >= 32 {
        return Err(Error::InvalidPorts);
    }
    let mut register = registers(device, mapped_bytes, read)?;
    let (_, implemented) = port_map(&mut register)?;
    let mut sample = None;
    if implemented & (1 << port) != 0 {
        // AHCI 1.3.1 sections 3.3.9-10. DET=3 and IPM=1.
        let base = 0x100 + 0x80 * u32::from(port);
        let status = register(base + 0x28)?;
        if status & 0xf0f == 0x103 {
            let value = register(base + offset)?;
            if register(base + 0x28)? == status {
                sample = Some(value);
            }
        }
    }
    register(GHC)?;
    Ok(sample)
}

fn scan(
    device: &PciDeviceDescriptor,
    mapped_bytes: u64,
    read: impl FnMut(u32) -> Option<u32>,
    mut record: impl FnMut(usize, Link, u32),
) -> Result<(u32, u32), Error> {
    let mut register = registers(device, mapped_bytes, read)?;
    let (cap, implemented) = port_map(&mut register)?;
    for index in 0..32 {
        if implemented & (1 << index) == 0 {
            continue;
        }
        let ssts = 0x100 + 0x80 * index as u32 + 0x28;
        let status = register(ssts)?;
        let link = match status & 0x0f {
            0 => Link::NoDevice,
            1 => Link::PresentNoLink,
            3 => Link::Established,
            4 => Link::Offline,
            _ => return Err(Error::ReservedDetection),
        };
        record(index, link, status);
    }
    register(GHC)?;
    Ok((cap, implemented))
}
