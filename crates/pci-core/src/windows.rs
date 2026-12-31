//! Whether a PCI function uses an address, without a write.
//!
//! The size of a window behind a base address register (BAR) can only be learned by
//! writing to it, which takes the device off the bus. This module reads instead. A
//! window starts at a multiple of its size, so the start gives the largest size it can
//! have, and it ends before the next window begins. Within that bound the answer is
//! "in use", so it can be too careful but not too generous, as long as firmware gave no
//! two devices the same address.
//!
//! Only windows of a function that answers to them now are counted. Not visible here:
//! addresses that a chipset function decodes through registers of its own, and a bridge
//! that passes on what nobody else claims.

use crate::{
    ConfigError, PciAddress, PciConfigAccess, BUS_COUNT, DEVICES_PER_BUS, FUNCTIONS_PER_DEVICE,
};

/// The most ports that one BAR can ask for.
const PORT_WINDOW: u64 = 256;

#[derive(Clone, Copy)]
struct Search {
    start: u64,
    end: u64,
    memory: bool,
    hit: bool,
    /// The last window that begins at or before `start`, and the largest end it can have.
    nearest: (u64, u64),
}

impl Search {
    /// A window with an unknown end.
    fn bar(&mut self, memory: bool, base: u64) {
        if memory != self.memory || base == 0 {
            return;
        }
        let largest = 1 << base.trailing_zeros();
        let size = if memory {
            largest
        } else {
            PORT_WINDOW.min(largest)
        };
        self.begins(base, base.saturating_add(size));
    }

    /// The window of a bridge; `last` is its last address.
    fn window(&mut self, memory: bool, base: u64, last: u64) {
        if memory == self.memory && base <= last {
            self.hit |= base < self.end && self.start <= last;
            self.begins(base, last.saturating_add(1));
        }
    }

    fn begins(&mut self, base: u64, end: u64) {
        if base > self.start {
            self.hit |= base < self.end;
        } else if base >= self.nearest.0 {
            let same = if base == self.nearest.0 {
                self.nearest.1
            } else {
                0
            };
            self.nearest = (base, end.max(same));
        }
    }
}

/// Whether any function of segment 0 uses part of one of `ranges`: in memory (`true`) or
/// as ports, first address, and the address after it. One search serves all of them.
/// An error says nothing about the rest: the caller treats it as in use.
pub fn in_use<A: PciConfigAccess, const N: usize>(
    access: &mut A,
    ranges: [(bool, u64, u64); N],
) -> Result<bool, ConfigError> {
    in_use_on_route(access, ranges, &[])
}

/// Whether no function claims memory in any of these pages, of which at least one must be there.
/// Without a full answer this is false.
pub fn pages_free<A: PciConfigAccess, const N: usize>(
    access: &mut A,
    pages: [Option<u64>; N],
) -> bool {
    let Some(first) = pages.iter().flatten().next().copied() else {
        return false;
    };
    let ranges = pages.map(|page| {
        let page = page.unwrap_or(first);
        (true, page, page.saturating_add(4096))
    });
    in_use(access, ranges) == Ok(false)
}

pub(crate) fn in_use_on_route<A: PciConfigAccess, const N: usize>(
    access: &mut A,
    ranges: [(bool, u64, u64); N],
    route: &[PciAddress],
) -> Result<bool, ConfigError> {
    let mut searches = ranges.map(|(memory, start, end)| Search {
        start,
        end,
        memory,
        hit: false,
        nearest: (0, 0),
    });
    let search = &mut searches[..];
    for bus in 0..BUS_COUNT {
        for device in 0..DEVICES_PER_BUS {
            for function in 0..FUNCTIONS_PER_DEVICE {
                let address = PciAddress {
                    segment: 0,
                    bus: bus as u8,
                    device,
                    function,
                };
                let present = access.read_u32(address, 0)? as u16 != u16::MAX;
                if present {
                    visit(access, address, search, route)?;
                }
                // The others exist only when the first says so.
                if function == 0 && (!present || access.read_u32(address, 0x0c)? & 0x0080_0000 == 0)
                {
                    break;
                }
            }
        }
    }
    Ok(searches
        .iter()
        .any(|search| search.hit || search.start < search.nearest.1))
}

fn bar(searches: &mut [Search], memory: bool, base: u64) {
    searches.iter_mut().for_each(|s| s.bar(memory, base));
}

fn window(searches: &mut [Search], memory: bool, base: u64, last: u64) {
    searches
        .iter_mut()
        .for_each(|s| s.window(memory, base, last));
}

fn visit<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
    searches: &mut [Search],
    route: &[PciAddress],
) -> Result<(), ConfigError> {
    let command = access.read_u32(address, 4)?;
    let target = route.last() == Some(&address);
    let on_route = route.contains(&address);
    let (ports, memory) = (command & 1 != 0, command & 2 != 0 || on_route);
    let header = (access.read_u32(address, 0x0c)? >> 16) as u8 & 0x7f;
    let (bars, rom) = match header {
        0 => (6, 0x30),
        1 => (2, 0x38),
        _ => {
            // Not known to this module.
            searches
                .iter_mut()
                .for_each(|search| search.hit |= ports || memory);
            return Ok(());
        }
    };
    let mut index = 0;
    while index < bars {
        let own = target && index == 0;
        let low = access.read_u32(address, 0x10 + 4 * index)?;
        if low & 1 != 0 {
            if ports {
                bar(searches, false, (low & !3).into());
            }
        } else {
            let mut base = u64::from(low & !0xf);
            if low & 6 == 4 && index + 1 < bars {
                index += 1;
                base |= u64::from(access.read_u32(address, 0x10 + 4 * index)?) << 32;
            }
            if own {
                // The assigned BAR bounds earlier windows just like any other BAR.
                // Its own bytes are the subject of the search, not an overlap.
                for search in searches.iter_mut().filter(|s| s.memory) {
                    search.begins(base, base);
                }
            } else if memory {
                bar(searches, true, base);
            }
        }
        index += 1;
    }
    let rom = access.read_u32(address, rom)?;
    if memory && rom & 1 != 0 {
        bar(searches, true, (rom & !0x7ff).into());
    }
    if header == 1 && !on_route {
        bridge(access, address, searches, ports, memory)?;
    }
    Ok(())
}

fn bridge<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
    searches: &mut [Search],
    ports: bool,
    memory: bool,
) -> Result<(), ConfigError> {
    if ports {
        let low = access.read_u32(address, 0x1c)?;
        let high = if low & 0xf == 1 {
            access.read_u32(address, 0x30)?
        } else {
            0
        };
        window(
            searches,
            false,
            u64::from((low & 0xf0) << 8 | (high & 0xffff) << 16),
            u64::from(low & 0xf000 | 0xfff | high & 0xffff_0000),
        );
    }
    if memory {
        let plain = access.read_u32(address, 0x20)?;
        window(
            searches,
            true,
            u64::from((plain & 0xfff0) << 16),
            u64::from(plain & 0xfff0_0000 | 0xf_ffff),
        );
        let ahead = access.read_u32(address, 0x24)?;
        let (base, last) = if ahead & 0xf == 1 {
            (
                access.read_u32(address, 0x28)?,
                access.read_u32(address, 0x2c)?,
            )
        } else {
            (0, 0)
        };
        window(
            searches,
            true,
            u64::from(base) << 32 | u64::from((ahead & 0xfff0) << 16),
            u64::from(last) << 32 | u64::from(ahead & 0xfff0_0000 | 0xf_ffff),
        );
    }
    Ok(())
}
