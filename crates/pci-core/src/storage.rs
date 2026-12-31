//! Which disk an installation may use, from configuration space alone. Nothing is written.
//!
//! The only class that counts is that of an NVMe controller. SATA and every other storage class
//! never become a target. Classes are untrusted: they choose what is looked at, and the caller
//! still checks the controller and the disk itself.
use crate::bridge::{every, find, PciPath};
use crate::{ConfigError, PciConfigAccess};

/// Mass storage, non-volatile memory, NVM Express.
pub const NVME: [u8; 3] = [1, 8, 2];
/// Mass storage, RAID. Such a controller can stand before NVMe and SATA disks and hide them.
const RAID: [u8; 2] = [1, 4];

/// Why there is no target. Nothing was sent to a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTarget {
    /// No NVMe controller.
    Absent,
    /// More than one: nobody can say which is meant. Also the number of bridges as below.
    Several(u32),
    /// The number of bridges that were not followed. One of them can hide a second one.
    Unvisited(u32),
    /// The only one belongs to another root than bus 0.
    Elsewhere,
    /// A RAID controller can hide a disk behind another.
    Raid,
    /// Configuration space did not answer.
    Config(ConfigError),
}

/// The only NVMe controller of segment 0, which bus 0 must reach. Other segments are not seen.
/// For `last_bus`, see [`crate::bridge`].
pub fn only_nvme<A: PciConfigAccess>(access: &mut A, last_bus: u8) -> Result<PciPath, NoTarget> {
    let mut found = None;
    let mut unvisited =
        find(access, last_bus, NVME, |path, _| found = Some(path)).map_err(NoTarget::Config)?;
    let (mut count, mut raid) = (0, false);
    every(access, |class, known| {
        count += u32::from(class == NVME);
        raid |= class[..2] == RAID;
        unvisited += u32::from(!known);
    })
    .map_err(NoTarget::Config)?;
    match (count, found) {
        (0, None) => Err(NoTarget::Absent),
        (2.., _) => Err(NoTarget::Several(unvisited)),
        _ if raid => Err(NoTarget::Raid),
        _ if unvisited != 0 => Err(NoTarget::Unvisited(unvisited)),
        (1, Some(path)) => Ok(path),
        _ => Err(NoTarget::Elsewhere),
    }
}
