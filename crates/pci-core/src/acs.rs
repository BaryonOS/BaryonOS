//! Makes PCI Express ports refuse a request that carries the number of a device elsewhere,
//! with Access Control Services (ACS, PCI Express Base Specification, "ACS Extended
//! Capability").
//!
//! An IOMMU knows a device only by that number. Two devices behind ports can therefore share
//! one safely only when each port checks it. A port checks the bus and not the device or
//! function, so [`Route::new`] accepts one device on each bus.
//!
//! Nothing uses this yet. A caller sets the bits before the first device behind the ports gets
//! an entry, and asks [`Route::source_checked`] again after a reset and before each new entry.

use crate::route::{Route, RouteError};
use crate::{ConfigError, PciAddress, PciConfigAccess};

const BUS_NUMBERS: u8 = 0x18;
const ACS: u16 = 0x0d;
/// Source Validation.
const SOURCE: u16 = 1;
/// Requests with an address that the device says is translated already are blocked.
const TRANSLATED: u16 = 1 << 1;
/// Request Redirect, Completion Redirect and Upstream Forwarding: traffic between devices
/// goes up to the IOMMU instead of straight across.
pub const REDIRECT: u16 = 0b1_1100;
/// The bits decided here. Egress Control and Direct Translated, both of which let traffic
/// pass the IOMMU by, are turned off.
const DECIDED: u16 = 0x7f;

/// The whole configuration space of 4,096 bytes, through the memory that the MCFG table names.
pub trait ExtendedConfig: PciConfigAccess {
    /// Reads one aligned 32-bit register.
    fn read_extended(&mut self, address: PciAddress, offset: u16) -> Result<u32, ConfigError>;
    /// Writes one aligned 16-bit register.
    fn write_extended(
        &mut self,
        address: PciAddress,
        offset: u16,
        value: u16,
    ) -> Result<(), ConfigError>;
}

/// Why the ports do not check the numbers. Some of them can have the bits set by then, which
/// only refuses more.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcsError {
    /// The way to the function cannot be read.
    Route(RouteError),
    /// Not a root port with whole switches and an endpoint behind it.
    Ports,
    /// The extended space shows another device than the usual one.
    Mismatch,
    /// The list of extended capabilities is malformed, or has ACS twice.
    Capabilities,
    /// A port has no ACS, or cannot check numbers.
    Absent,
    /// A bit did not take the value that was written.
    Refused,
}

impl From<RouteError> for AcsError {
    fn from(error: RouteError) -> Self {
        Self::Route(error)
    }
}
impl From<ConfigError> for AcsError {
    fn from(error: ConfigError) -> Self {
        Self::Route(error.into())
    }
}

impl Route {
    /// Makes every port above the function check the numbers, and reads each setting back.
    ///
    /// Returns the [`REDIRECT`] bits that at least one port does not offer. A function on bus 0
    /// has no port, so nothing checks its number: that is [`AcsError::Ports`].
    pub fn check_source<A: ExtendedConfig>(&self, access: &mut A) -> Result<u16, AcsError> {
        self.each_port(access, true)
    }

    /// As [`Self::check_source`], without a write: a port that lost its setting is
    /// [`AcsError::Refused`].
    pub fn source_checked<A: ExtendedConfig>(&self, access: &mut A) -> Result<u16, AcsError> {
        self.each_port(access, false)
    }

    fn each_port<A: ExtendedConfig>(&self, access: &mut A, write: bool) -> Result<u16, AcsError> {
        if self.bridges().is_empty() || !self.keeps_requester(access)? {
            return Err(AcsError::Ports);
        }
        let mut missing = 0;
        // The root port and the downstream port of each switch. The upstream port between
        // them has no such check.
        for &port in self.bridges().iter().step_by(2) {
            missing |= set(access, port, write)?;
        }
        Ok(missing)
    }
}

fn set<A: ExtendedConfig>(access: &mut A, port: PciAddress, write: bool) -> Result<u16, AcsError> {
    let id = access.read_u32(port, 0)?;
    // The fourth byte is a timer.
    let buses = (access.read_u32(port, BUS_NUMBERS)? ^ access.read_extended(port, 0x18)?) << 8;
    if id as u16 == u16::MAX || access.read_extended(port, 0)? != id || buses != 0 {
        return Err(AcsError::Mismatch);
    }
    let at = find(access, port)?;
    let offered = access.read_extended(port, at + 4)? as u16;
    if offered & SOURCE == 0 {
        return Err(AcsError::Absent);
    }
    let wanted = offered & (SOURCE | TRANSLATED | REDIRECT);
    if write {
        let old = (access.read_extended(port, at + 4)? >> 16) as u16;
        access.write_extended(port, at + 6, old & !DECIDED | wanted)?;
    }
    if (access.read_extended(port, at + 4)? >> 16) as u16 & DECIDED != wanted {
        return Err(AcsError::Refused);
    }
    Ok(REDIRECT & !offered)
}

/// The place of the only ACS capability.
fn find<A: ExtendedConfig>(access: &mut A, port: PciAddress) -> Result<u16, AcsError> {
    let (mut at, mut found) = (0x100, None);
    // As many as fit behind the usual space, so a loop ends.
    for _ in 0..(4096 - 0x100) / 8 {
        let head = access.read_extended(port, at)?;
        // An empty list, or no extended space.
        if at == 0x100 && (head == 0 || head == u32::MAX) {
            return Err(AcsError::Absent);
        }
        if head as u16 == ACS && found.replace(at).is_some() {
            return Err(AcsError::Capabilities);
        }
        // The low two bits are reserved.
        at = (head >> 20) as u16 & !3;
        if at == 0 {
            return found.ok_or(AcsError::Absent);
        }
        if !(0x100..=0xff8).contains(&at) {
            return Err(AcsError::Capabilities);
        }
    }
    Err(AcsError::Capabilities)
}
