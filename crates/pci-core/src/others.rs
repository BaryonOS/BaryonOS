//! Keeps what is behind the other ports of bus 0 away from memory while a disk is in use.
//!
//! An IOMMU knows a device only by the number in its requests. A device behind a port that does
//! not check that number can send the one of the disk. The kernel uses nothing behind these
//! ports beside an NVMe disk, so it does not ask which of them check: it turns bus mastering of
//! each port off. A port then passes no memory or I/O request up, whatever number is in it, and
//! no interrupt message, which is a memory write.
//!
//! It still passes completions. A false one that names the disk can replace what the disk is just
//! reading: data, but also a command. The worst case is the loss of what is on the disk. The disk
//! reaches only its own pages, so other memory stays out of reach. A port that lies about its
//! setting is not found out.

use crate::route::{change, Route, RouteError, BUS_MASTER, COMMAND};
use crate::{ConfigError, PciAddress, PciConfigAccess};

const HEADER: u8 = 0x0c;
const BUS_NUMBERS: u8 = 0x18;

/// The bridges of bus 0 that were closed, one bit for each `device << 3 | function`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Others([u32; 8]);

impl Others {
    fn addresses(&self) -> impl Iterator<Item = PciAddress> + '_ {
        (0..=u8::MAX)
            .filter(|&step| self.0[usize::from(step / 32)] >> (step % 32) & 1 != 0)
            .map(|step| at(0, step))
    }

    /// How many there are.
    pub fn count(&self) -> u32 {
        self.0.iter().map(|bits| bits.count_ones()).sum()
    }

    /// Whether each of them is still closed. It writes nothing. A bridge that answers nothing
    /// is no proof.
    pub fn hold<A: PciConfigAccess>(&self, access: &mut A) -> Result<bool, ConfigError> {
        for bridge in self.addresses() {
            let command = access.read_u32(bridge, COMMAND)?;
            if command == u32::MAX || command as u16 & BUS_MASTER != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl Route {
    /// Closes every bridge of bus 0 that is not above this function, also one with nothing behind
    /// it, and reads that back. A header of an unknown kind counts as a bridge. After an error the
    /// function must stay closed; some bridges can be closed by then.
    pub fn close_others<A: PciConfigAccess>(&self, access: &mut A) -> Result<Others, RouteError> {
        let mut others = Others([0; 8]);
        for step in 0..=u8::MAX {
            let bridge = at(0, step);
            if self.root_bridge() != Some(bridge)
                && header(access, bridge)?.is_some_and(|kind| kind != 0)
            {
                others.0[usize::from(step / 32)] |= 1 << (step % 32);
            }
        }
        for bridge in others.addresses() {
            // An honest device stops cleanly this way. The port alone is what counts.
            let _ = quiet(access, bridge);
            change(access, bridge, BUS_MASTER, 0)?;
        }
        Ok(others)
    }
}

/// Turns off bus mastering of all that is behind this bridge.
fn quiet<A: PciConfigAccess>(access: &mut A, bridge: PciAddress) -> Result<(), RouteError> {
    let [_, first, last, _] = access.read_u32(bridge, BUS_NUMBERS)?.to_le_bytes();
    // Bus 0 has the disk; firmware gives a port without buses that number. The highest bus comes
    // first, so a device stops before the bridge above it.
    for bus in (first.max(1)..=last).rev() {
        for device in (0..=u8::MAX).step_by(8) {
            if header(access, at(bus, device))?.is_none() {
                continue;
            }
            for step in device..=device + 7 {
                if header(access, at(bus, step))?.is_some() {
                    let _ = change(access, at(bus, step), BUS_MASTER, 0);
                }
            }
        }
    }
    Ok(())
}

/// The kind of header of this function, or `None` when nothing answers.
fn header<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
) -> Result<Option<u8>, ConfigError> {
    if access.read_u32(address, 0)? as u16 == u16::MAX {
        return Ok(None);
    }
    Ok(Some((access.read_u32(address, HEADER)? >> 16) as u8 & 0x7f))
}

fn at(bus: u8, step: u8) -> PciAddress {
    PciAddress {
        segment: 0,
        bus,
        device: step >> 3,
        function: step & 7,
    }
}
