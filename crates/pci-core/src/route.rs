//! Opens the way from the processor to one function and back: memory decoding and bus
//! mastering of the function and of every bridge above it.
//!
//! Firmware assigned the addresses. Nothing here moves a BAR or the window of a bridge: a
//! function whose registers do not lie inside every window above it is refused.
//!
//! The values in configuration space are untrusted, and each bit that matters is read back.
//! The caller keeps other users away from configuration space, and drives no other function
//! behind the same bridges: [`Route::close`] closes the bridges as well.

use crate::bridge::{walk, PathError, PciPath, MAX_PATH};
use crate::{ConfigError, PciAddress, PciConfigAccess};

pub(crate) const COMMAND: u8 = 0x04;
const IO: u16 = 1;
const MEMORY: u16 = 1 << 1;
pub(crate) const BUS_MASTER: u16 = 1 << 2;
const NO_INTERRUPT: u16 = 1 << 10;
/// Status bit 4 in the upper half of the command register: there is a capability list.
const CAPABILITIES: u32 = 1 << 20;
const BAR0: u8 = 0x10;
const BUS_NUMBERS: u8 = 0x18;
/// Capability of PCI Express, and the kinds of device and port in it.
const EXPRESS: u8 = 0x10;
const ENDPOINT: u8 = 0;
const LEGACY_ENDPOINT: u8 = 1;
const INTEGRATED_ENDPOINT: u8 = 9;
const INTEL: u16 = 0x8086;
/// Class, subclass and interface.
const XHCI: u32 = 0x0c_0330;
const ROOT_PORT: u8 = 4;
const UPSTREAM_PORT: u8 = 5;
const DOWNSTREAM_PORT: u8 = 6;

/// Why a function cannot be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouteError {
    /// A configuration access failed.
    Config(ConfigError),
    /// The path leads to no usable function.
    Path(PathError),
    /// Another function uses a bridge that closing the route would disable.
    Shared,
    /// BAR 0 is no memory of at least one page at an aligned address.
    Registers,
    /// A bridge does not pass the registers on.
    Window,
    /// The list of capabilities is malformed.
    Capabilities,
    /// A register did not take the value that was written.
    Refused,
    /// The caller does not accept the place of the registers.
    Place,
}

impl From<ConfigError> for RouteError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

/// Physical addresses of the registers behind BAR 0. This module knows neither the memory
/// map nor the registers of the platform: the caller checks those.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    /// First address, a multiple of `size`.
    pub base: u64,
    /// A power of two, at least 4096.
    pub size: u64,
}

/// The function at one path and the bridges above it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    addresses: [PciAddress; MAX_PATH],
    /// Bridges before the function.
    bridges: usize,
    /// The bus numbers of each bridge when the way was found.
    buses: [u32; MAX_PATH],
}

impl Route {
    /// Finds the function as [`crate::bridge::resolve`] does, without a write.
    pub fn new<A: PciConfigAccess>(
        access: &mut A,
        last_bus: u8,
        path: &PciPath,
        class: [u8; 3],
    ) -> Result<Self, RouteError> {
        const NOWHERE: PciAddress = PciAddress {
            segment: 0,
            bus: 0,
            device: 0,
            function: 0,
        };
        let mut route = Self {
            addresses: [NOWHERE; MAX_PATH],
            bridges: 0,
            buses: [0; MAX_PATH],
        };
        let mut next = route.addresses.iter_mut();
        walk(access, last_bus, path, class, |address| {
            if let Some(place) = next.next() {
                *place = address;
            }
        })
        .map_err(RouteError::Path)?;
        route.bridges = path.steps().len() - 1;
        for &target in &route.addresses[1..=route.bridges] {
            if !crate::bridge::alone(access, target)? {
                return Err(RouteError::Shared);
            }
        }
        for place in 0..route.bridges {
            route.buses[place] = bus_numbers(access, route.addresses[place])?;
        }
        Ok(route)
    }

    /// The function itself.
    pub fn function(&self) -> PciAddress {
        self.addresses[self.bridges]
    }

    /// The bridges above it, from bus 0 down.
    pub fn bridges(&self) -> &[PciAddress] {
        &self.addresses[..self.bridges]
    }

    /// Stops DMA, I/O and interrupts of the function and opens its registers, only when `accept`
    /// takes their place. After an error call [`Self::close`].
    pub fn open<A: PciConfigAccess>(
        &self,
        access: &mut A,
        accept: impl FnOnce(&Registers) -> bool,
    ) -> Result<Registers, RouteError> {
        let function = self.function();
        change(access, function, IO | MEMORY | BUS_MASTER, NO_INTERRUPT)?;
        no_message_interrupts(access, function)?;
        let registers = bar(access, function)?;
        self.passes_on(access, registers)?;
        if !accept(&registers) {
            return Err(RouteError::Place);
        }
        for &bridge in self.bridges() {
            change(access, bridge, BUS_MASTER, MEMORY)?;
        }
        change(access, function, 0, MEMORY)?;
        Ok(registers)
    }

    /// Every bridge passes these registers of the function on, and no other device claims their
    /// place. The function does not decode memory yet.
    pub fn passes_on<A: PciConfigAccess>(
        &self,
        access: &mut A,
        registers: Registers,
    ) -> Result<(), RouteError> {
        for &bridge in self.bridges() {
            if !passes(access, bridge, registers)? {
                return Err(RouteError::Window);
            }
        }
        // Only the forwarding windows of the bridges may span the registers, never their BARs.
        let range = (true, registers.base, registers.base + registers.size);
        if crate::windows::in_use_on_route(access, [range], &self.addresses[..=self.bridges])? {
            return Err(RouteError::Place);
        }
        Ok(())
    }

    /// Lets the bridges pass memory accesses of the processor on. Their bus mastering and the
    /// function stay as they are: firmware can still be the owner of the function.
    pub fn open_bridges<A: PciConfigAccess>(&self, access: &mut A) -> Result<(), RouteError> {
        for &bridge in self.bridges() {
            change(access, bridge, 0, MEMORY)?;
        }
        Ok(())
    }

    /// The bridge on bus 0, when the function is behind one.
    pub fn root_bridge(&self) -> Option<PciAddress> {
        self.bridges().first().copied()
    }

    /// Requests of the function keep its own number on the way to bus 0. An older bridge can
    /// put its own number on them, and then an IOMMU cannot tell its devices apart. So behind
    /// a bridge everything must be PCI Express: a root port, then whole switches, then an
    /// endpoint. The values come from the devices, which are untrusted: a dishonest switch
    /// can still send another number.
    pub fn keeps_requester<A: PciConfigAccess>(&self, access: &mut A) -> Result<bool, RouteError> {
        if self.bridges == 0 {
            return Ok(true);
        }
        for (place, &bridge) in self.bridges().iter().enumerate() {
            let wanted = match place {
                0 => ROOT_PORT,
                _ if place % 2 == 1 => UPSTREAM_PORT,
                _ => DOWNSTREAM_PORT,
            };
            if express_type(access, bridge)? != Some(wanted) {
                return Ok(false);
            }
        }
        // A switch has both kinds of port.
        Ok(self.bridges % 2 == 1
            && matches!(
                express_type(access, self.function())?,
                Some(ENDPOINT | LEGACY_ENDPOINT)
            ))
    }

    /// The function is an xHCI controller that is part of an Intel chipset or processor. The
    /// project owner lets the kernel rely on the number of such a controller, and of no other
    /// (issue 667). It is on bus 0, and it has no capability of PCI Express or says that it is
    /// integrated. The values come from the function itself. An old PCI card directly on bus 0
    /// looks the same; Intel computers with PCI Express have no such place.
    pub fn built_in_usb<A: PciConfigAccess>(&self, access: &mut A) -> Result<bool, RouteError> {
        let place = self.function();
        if self.bridges != 0 || (place.segment, place.bus) != (0, 0) {
            return Ok(false);
        }
        let vendor = access.read_u32(place, 0)? as u16;
        let class = access.read_u32(place, 8)? >> 8;
        Ok((vendor, class) == (INTEL, XHCI)
            && matches!(
                express_types(access, place)?,
                (_, 0) | (INTEGRATED_ENDPOINT, 1)
            ))
    }

    /// Every bridge still passes the same buses on as when the way was found.
    pub fn unchanged<A: PciConfigAccess>(&self, access: &mut A) -> Result<bool, RouteError> {
        for (&bridge, &buses) in self.bridges().iter().zip(&self.buses) {
            if bus_numbers(access, bridge)? != buses {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Lets the function reach memory by itself, or stops that. Turning it off goes on after
    /// an error and then reports the first one.
    pub fn set_bus_mastering<A: PciConfigAccess>(
        &self,
        access: &mut A,
        on: bool,
    ) -> Result<(), RouteError> {
        if !on {
            return self.clear(access, BUS_MASTER);
        }
        for &address in self.bridges().iter().chain([&self.function()]) {
            change(access, address, 0, BUS_MASTER)?;
        }
        Ok(())
    }

    /// Closes the function and every bridge above it, for memory and for DMA. Goes on after an
    /// error and then reports the first one: DMA may still be possible then.
    pub fn close<A: PciConfigAccess>(&self, access: &mut A) -> Result<(), RouteError> {
        self.clear(access, IO | MEMORY | BUS_MASTER)
    }

    fn clear<A: PciConfigAccess>(&self, access: &mut A, bits: u16) -> Result<(), RouteError> {
        let mut result = Ok(());
        // The function first, so that it stops before a bridge in front of it blocks it.
        for &address in [&self.function()]
            .into_iter()
            .chain(self.bridges().iter().rev())
        {
            result = result.and(change(access, address, bits, 0));
        }
        result
    }
}

/// The three bus numbers of a bridge. The fourth byte is a timer.
fn bus_numbers<A: PciConfigAccess>(access: &mut A, bridge: PciAddress) -> Result<u32, ConfigError> {
    Ok(access.read_u32(bridge, BUS_NUMBERS)? & 0xff_ffff)
}

/// Clears and sets bits of the command register, and checks that it took them.
pub(crate) fn change<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
    clear: u16,
    set: u16,
) -> Result<(), RouteError> {
    // Only the lower half is written: a one in the upper half clears a status bit.
    let wanted = access.read_u32(address, COMMAND)? as u16 & !clear | set;
    access.write_u16(address, COMMAND, wanted)?;
    let now = access.read_u32(address, COMMAND)? as u16;
    if now & (clear | set) != set {
        return Err(RouteError::Refused);
    }
    Ok(())
}

/// Gives `visit` the place and the first word of every capability.
fn capabilities<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
    mut visit: impl FnMut(&mut A, u8, u32) -> Result<(), RouteError>,
) -> Result<(), RouteError> {
    if access.read_u32(address, COMMAND)? & CAPABILITIES == 0 {
        return Ok(());
    }
    // The low two bits of a pointer are reserved.
    let mut at = access.read_u32(address, 0x34)? as u8 & !3;
    // As many as fit behind the header, so a loop ends.
    for _ in 0..48 {
        if at == 0 {
            return Ok(());
        }
        if at < 0x40 {
            return Err(RouteError::Capabilities);
        }
        let head = access.read_u32(address, at)?;
        visit(access, at, head)?;
        at = (head >> 8) as u8 & !3;
    }
    if at == 0 {
        return Ok(());
    }
    Err(RouteError::Capabilities)
}

/// The place of the only capability with this number. It writes nothing.
pub fn capability<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
    wanted: u8,
) -> Result<Option<u8>, RouteError> {
    let (mut place, mut count) = (0, 0);
    capabilities(access, address, |_, at, head| {
        if head as u8 == wanted {
            (place, count) = (at, count + 1);
        }
        Ok(())
    })?;
    match count {
        0 => Ok(None),
        1 => Ok(Some(place)),
        _ => Err(RouteError::Capabilities),
    }
}

/// Whether the function is in its working power state (D0), so that its registers can answer.
/// Memory decoding can stay on while it sleeps. Without the capability there is no other state.
/// It writes nothing.
pub fn awake<A: PciConfigAccess>(access: &mut A, address: PciAddress) -> Result<bool, RouteError> {
    match capability(access, address, 1)? {
        None => Ok(true),
        Some(place) => {
            let control = place.checked_add(4).ok_or(RouteError::Capabilities)?;
            Ok(access.read_u32(address, control)? & 3 == 0)
        }
    }
}

/// Turns MSI and MSI-X off. `change` has already turned INTx off.
fn no_message_interrupts<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
) -> Result<(), RouteError> {
    capabilities(access, address, |access, at, head| {
        let (off, mask) = match head as u8 {
            0x05 => (head & !(1 << 16), 1 << 16),
            // Also the bit that masks all vectors.
            0x11 => (head & !(1 << 31) | 1 << 30, 3 << 30),
            _ => return Ok(()),
        };
        access.write_u32(address, at, off)?;
        if (access.read_u32(address, at)? ^ off) & mask != 0 {
            return Err(RouteError::Refused);
        }
        Ok(())
    })
}

/// The kind of PCI Express device or port. `None` without that capability, or with two.
fn express_type<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
) -> Result<Option<u8>, RouteError> {
    let (kind, count) = express_types(access, address)?;
    Ok((count == 1).then_some(kind))
}

/// The kind in the last capability of PCI Express, and how many there are.
fn express_types<A: PciConfigAccess>(
    access: &mut A,
    address: PciAddress,
) -> Result<(u8, u32), RouteError> {
    let (mut kind, mut count) = (0, 0);
    capabilities(access, address, |_, _, head| {
        if head as u8 == EXPRESS {
            (kind, count) = ((head >> 20) as u8 & 15, count + 1);
        }
        Ok(())
    })?;
    Ok((kind, count))
}

/// Place and size of BAR 0. Memory decoding is off, so the probe moves nothing.
fn bar<A: PciConfigAccess>(access: &mut A, address: PciAddress) -> Result<Registers, RouteError> {
    let low = access.read_u32(address, BAR0)?;
    let wide = match low & 7 {
        0 => false,
        4 => true,
        _ => return Err(RouteError::Registers),
    };
    let high = if wide {
        access.read_u32(address, BAR0 + 4)?
    } else {
        0
    };
    access.write_u32(address, BAR0, u32::MAX)?;
    let low_mask = access.read_u32(address, BAR0);
    access.write_u32(address, BAR0, low)?;
    let mut high_mask = Ok(u32::MAX);
    if wide {
        access.write_u32(address, BAR0 + 4, u32::MAX)?;
        high_mask = access.read_u32(address, BAR0 + 4);
        access.write_u32(address, BAR0 + 4, high)?;
        if access.read_u32(address, BAR0 + 4)? != high {
            return Err(RouteError::Refused);
        }
    }
    if access.read_u32(address, BAR0)? != low {
        return Err(RouteError::Refused);
    }
    let mask = u64::from(high_mask?) << 32 | u64::from(low_mask? & !15);
    let base = u64::from(high) << 32 | u64::from(low & !15);
    let size = (!mask).wrapping_add(1);
    if size < 4096
        || !size.is_power_of_two()
        || base == 0
        || !base.is_multiple_of(size)
        || base.checked_add(size).is_none()
    {
        return Err(RouteError::Registers);
    }
    Ok(Registers { base, size })
}

/// The registers lie inside the memory window or the prefetchable window of the bridge.
fn passes<A: PciConfigAccess>(
    access: &mut A,
    bridge: PciAddress,
    registers: Registers,
) -> Result<bool, ConfigError> {
    let end = registers.base + (registers.size - 1);
    // Both windows count in units of 1 MiB; the limit is the last unit.
    let holds = |window: u32, high: [u32; 2]| {
        let first = u64::from(high[0]) << 32 | u64::from(window & 0xfff0) << 16;
        let last = u64::from(high[1]) << 32 | u64::from(window & 0xfff0_0000) | 0xf_ffff;
        first <= registers.base && end <= last
    };
    if holds(access.read_u32(bridge, 0x20)?, [0; 2]) {
        return Ok(true);
    }
    let window = access.read_u32(bridge, 0x24)?;
    let high = match window & 0x000f_000f {
        0 => [0; 2],
        0x0001_0001 => [
            access.read_u32(bridge, 0x28)?,
            access.read_u32(bridge, 0x2c)?,
        ],
        _ => return Ok(false),
    };
    Ok(holds(window, high))
}
