//! Makes PCI Express ports refuse a request that carries the number of a device elsewhere,
//! with Access Control Services (ACS, PCI Express Base Specification, "ACS Extended
//! Capability").
//!
//! An IOMMU knows a device only by that number. Two devices behind ports can therefore share
//! one safely only when each port checks it. A port checks the bus and not the device or
//! function, so [`Route::new`] accepts one device on each bus.
//!
//! The kernel uses this for the ports above an NVMe disk. A caller finds the way anew with
//! [`Route::new`], sets the bits before the first device behind the ports gets an entry, and
//! asks [`Checked::holds`] after a reset and before each new entry. A port that lies about its
//! settings is not found out.

use crate::bridge::MAX_PATH;
use crate::route::{Route, RouteError};
use crate::{ConfigError, PciAddress, PciConfigAccess};

const BUS_NUMBERS: u16 = 0x18;
const ACS: u16 = 0x0d;
/// Source Validation.
const SOURCE: u16 = 1;
/// Translation Blocking: only requests with an ordinary address pass. The kernel lets no device
/// translate addresses by itself.
pub const TRANSLATED: u16 = 1 << 1;
/// Request Redirect, Completion Redirect and Upstream Forwarding: traffic between devices
/// goes up to the IOMMU instead of straight across. Completions with relaxed order still can.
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
    /// A bit did not take the value that was written, or lost it.
    Refused,
    /// A port passes other buses on than when the way was found.
    Changed,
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

/// The ports above a function and what they were set to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Checked {
    route: Route,
    missing: [u16; MAX_PATH],
}

impl Checked {
    /// For each bridge from bus 0 down, the bits of [`REDIRECT`] and [`TRANSLATED`] that a port
    /// does not offer. An upstream port of a switch has none of this and stays 0. A switch
    /// without Upstream Forwarding below a root port redirects in a way that is not defined.
    pub fn missing(&self) -> &[u16] {
        &self.missing[..self.route.bridges().len()]
    }

    /// The way for which the ports were set.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// Whether every port still has what [`Route::check_source`] gave it. It writes nothing.
    pub fn holds<A: ExtendedConfig>(&self, access: &mut A) -> Result<(), AcsError> {
        for (port, &missing) in self
            .route
            .ports(access)?
            .zip(self.missing.iter().step_by(2))
        {
            let at = self.route.port(access, port)?;
            let control = (access.read_extended(port, at + 4)? >> 16) as u16;
            if control & DECIDED != wanted(missing) {
                return Err(AcsError::Refused);
            }
        }
        Ok(())
    }
}

impl Route {
    /// Makes every port above the function check the numbers, and reads each setting back.
    ///
    /// A function on bus 0 has no port, so nothing checks its number: that is
    /// [`AcsError::Ports`].
    pub fn check_source<A: ExtendedConfig>(&self, access: &mut A) -> Result<Checked, AcsError> {
        let mut checked = Checked {
            route: *self,
            missing: [0; MAX_PATH],
        };
        for (port, missing) in self
            .ports(access)?
            .zip(checked.missing.iter_mut().step_by(2))
        {
            let at = self.port(access, port)?;
            let now = access.read_extended(port, at + 4)?;
            if now as u16 & SOURCE == 0 {
                return Err(AcsError::Absent);
            }
            *missing = (TRANSLATED | REDIRECT) & !(now as u16);
            let old = (now >> 16) as u16;
            access.write_extended(port, at + 6, old & !DECIDED | wanted(*missing))?;
        }
        checked.holds(access)?;
        Ok(checked)
    }

    /// The root port and the downstream port of each switch. The upstream port between them has
    /// no such check.
    fn ports<A: ExtendedConfig>(
        &self,
        access: &mut A,
    ) -> Result<impl Iterator<Item = PciAddress> + use<'_, A>, AcsError> {
        if self.bridges().is_empty() || !self.keeps_requester(access)? {
            return Err(AcsError::Ports);
        }
        Ok(self.bridges().iter().step_by(2).copied())
    }

    /// The place of ACS in a port that is the same one in both spaces, with the same buses.
    fn port<A: ExtendedConfig>(&self, access: &mut A, port: PciAddress) -> Result<u16, AcsError> {
        if !self.unchanged(access)? {
            return Err(AcsError::Changed);
        }
        place(access, port)
    }
}

/// What a port offers (low half) and has on (high half). It writes nothing.
pub fn settings<A: ExtendedConfig>(access: &mut A, port: PciAddress) -> Result<u32, AcsError> {
    let at = place(access, port)?;
    Ok(access.read_extended(port, at + 4)?)
}

/// The place of ACS in a bridge that is the same one in both spaces.
fn place<A: ExtendedConfig>(access: &mut A, port: PciAddress) -> Result<u16, AcsError> {
    for register in [0, BUS_NUMBERS] {
        if access.read_u32(port, register as u8)? != access.read_extended(port, register)? {
            return Err(AcsError::Mismatch);
        }
    }
    find(access, port)
}

fn wanted(missing: u16) -> u16 {
    (SOURCE | TRANSLATED | REDIRECT) & !missing
}

/// The place of the only ACS capability.
fn find<A: ExtendedConfig>(access: &mut A, port: PciAddress) -> Result<u16, AcsError> {
    let (mut at, mut found) = (0x100, None);
    // As many as fit behind the usual space, so a loop ends.
    for _ in 0..(4096 - 0x100) / 8 {
        let head = access.read_extended(port, at)?;
        // No extended space.
        if head == u32::MAX {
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
