//! Finds PCI functions behind PCI-to-PCI bridges, without a write.
//!
//! Every value in configuration space is untrusted. A bridge is followed only when its
//! buses lie after its own bus and within those of the bridge above it, and no other
//! bridge on the same bus claims one of them. Bus numbers therefore only rise along a
//! path, so there are no loops. The search also enters each bus number at most once, even
//! when the values change while it runs; that bounds the number of reads.
//!
//! The answer is a snapshot. The caller keeps other users away from configuration space
//! and checks the device itself after it has started. This module does not tell whether a
//! bridge passes memory or DMA on, and does not change that.

use crate::{ConfigError, PciAddress, PciConfigAccess};

/// Most functions in a path, the last one included.
pub const MAX_PATH: usize = 8;

/// Where a function sits: device and function number of each bridge from bus 0, and then
/// of the function itself. Unlike a bus number, it does not depend on what firmware assigned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciPath {
    steps: [u8; MAX_PATH],
    len: u8,
}

impl PciPath {
    /// A path from steps of `device << 3 | function`. `None` when there is no step or
    /// more than [`MAX_PATH`].
    pub fn new(steps: &[u8]) -> Option<Self> {
        let mut path = Self {
            steps: [0; MAX_PATH],
            len: u8::try_from(steps.len()).ok()?,
        };
        path.steps.get_mut(..steps.len())?.copy_from_slice(steps);
        (!steps.is_empty()).then_some(path)
    }

    /// The steps, each `device << 3 | function`.
    pub fn steps(&self) -> &[u8] {
        &self.steps[..usize::from(self.len)]
    }
}

/// Why a path leads to no function.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathError {
    /// A configuration read failed.
    Config(ConfigError),
    /// No function answers at a step.
    Absent,
    /// A step before the last one is not a PCI-to-PCI bridge.
    NotABridge,
    /// The last step is not an ordinary function (header type 0).
    NotAnEndpoint,
    /// The buses of a bridge do not lie after its own bus and within those above it.
    /// A bridge that firmware left without buses also gives this.
    BusNumbers,
    /// Another bridge on the same bus claims one of the buses of the bridge.
    SharedBus,
}

impl From<ConfigError> for PathError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

/// Follows `path` from bus 0 of segment 0 and gives the present address of its function.
pub fn resolve<A: PciConfigAccess>(
    access: &mut A,
    path: &PciPath,
) -> Result<PciAddress, PathError> {
    let mut bus = Bus::ROOT;
    let steps = path.steps();
    let (&last, bridges) = steps.split_last().ok_or(PathError::Absent)?;
    for &step in bridges {
        let function = Function::read(access, bus.number, step)?.ok_or(PathError::Absent)?;
        let shared = bus.shared(access)?;
        bus = bus.behind(&function, &shared)?;
    }
    let function = Function::read(access, bus.number, last)?.ok_or(PathError::Absent)?;
    if function.header != 0 {
        return Err(PathError::NotAnEndpoint);
    }
    Ok(function.address)
}

/// Gives `visit` the path and address of every ordinary function (header type 0) with
/// `class` (base class, subclass, programming interface) that [`resolve`] would accept.
///
/// Returns the number of bridges that were not followed, because of their buses or
/// because the path would be too long. Devices behind those are not reported. A failed
/// configuration read ends the search, so a part is never taken for the whole.
pub fn find<A: PciConfigAccess>(
    access: &mut A,
    class: [u8; 3],
    mut visit: impl FnMut(PciPath, PciAddress),
) -> Result<u32, ConfigError> {
    let mut refused = 0;
    let mut steps = [0; MAX_PATH];
    // For each depth: the bus, the shared buses on it, and the next step to look at.
    let mut levels = [(Bus::ROOT, Buses::NONE, 0u16); MAX_PATH];
    levels[0].1 = Bus::ROOT.shared(access)?;
    let mut entered = Buses::NONE;
    let mut depth = 0;
    loop {
        let (bus, shared, next) = &mut levels[depth];
        let Ok(step) = u8::try_from(*next) else {
            if depth == 0 {
                return Ok(refused);
            }
            depth -= 1;
            continue;
        };
        *next += 1;
        let Some(function) = Function::read(access, bus.number, step)? else {
            continue;
        };
        steps[depth] = step;
        if function.header == 0 {
            if function.class == class {
                if let Some(path) = PciPath::new(&steps[..=depth]) {
                    visit(path, function.address);
                }
            }
        } else if function.is_bridge() {
            match bus.behind(&function, shared) {
                Ok(below) if depth + 1 < MAX_PATH && !entered.contains(below.number) => {
                    entered.insert(below.number);
                    depth += 1;
                    levels[depth] = (below, below.shared(access)?, 0);
                }
                _ => refused += 1,
            }
        }
    }
}

/// The part of a function's header that the search uses.
struct Function {
    address: PciAddress,
    class: [u8; 3],
    header: u8,
    /// Secondary and subordinate bus; meaningful only for a bridge.
    buses: [u8; 2],
}

impl Function {
    /// `None` when no function answers. Functions 1 to 7 count only when function 0 is
    /// present and says that there are more.
    fn read<A: PciConfigAccess>(
        access: &mut A,
        bus: u8,
        step: u8,
    ) -> Result<Option<Self>, ConfigError> {
        let address = PciAddress {
            segment: 0,
            bus,
            device: step >> 3,
            function: step & 7,
        };
        let first = PciAddress {
            function: 0,
            ..address
        };
        if step & 7 != 0
            && (access.read_u32(first, 0)? as u16 == u16::MAX
                || access.read_u32(first, 0x0c)? >> 16 & 0x80 == 0)
        {
            return Ok(None);
        }
        if access.read_u32(address, 0)? as u16 == u16::MAX {
            return Ok(None);
        }
        let [_, interface, sub, base] = access.read_u32(address, 0x08)?.to_le_bytes();
        let header = (access.read_u32(address, 0x0c)? >> 16) as u8 & 0x7f;
        let buses = if header == 0 {
            [0; 2]
        } else {
            let [_, secondary, subordinate, _] = access.read_u32(address, 0x18)?.to_le_bytes();
            [secondary, subordinate]
        };
        Ok(Some(Self {
            address,
            class: [base, sub, interface],
            header,
            buses,
        }))
    }

    fn is_bridge(&self) -> bool {
        self.header == 1 && self.class[..2] == [0x06, 0x04]
    }
}

/// One bus, and the last bus number below the same bridge.
#[derive(Clone, Copy)]
struct Bus {
    number: u8,
    last: u8,
}

impl Bus {
    const ROOT: Self = Self {
        number: 0,
        last: u8::MAX,
    };

    /// The bus behind a function on this one.
    fn behind(self, function: &Function, shared: &Buses) -> Result<Self, PathError> {
        if !function.is_bridge() {
            return Err(PathError::NotABridge);
        }
        let [secondary, subordinate] = function.buses;
        if secondary <= self.number || subordinate < secondary || subordinate > self.last {
            return Err(PathError::BusNumbers);
        }
        if (secondary..=subordinate).any(|bus| shared.contains(bus)) {
            return Err(PathError::SharedBus);
        }
        Ok(Self {
            number: secondary,
            last: subordinate,
        })
    }

    /// The bus numbers that more than one function on this bus claims. Header type 2
    /// (CardBus) has the same fields and also claims buses, although it is not followed.
    fn shared<A: PciConfigAccess>(self, access: &mut A) -> Result<Buses, ConfigError> {
        let (mut once, mut twice) = (Buses::NONE, Buses::NONE);
        for step in 0..=u8::MAX {
            let Some(function) = Function::read(access, self.number, step)? else {
                continue;
            };
            let [secondary, subordinate] = function.buses;
            // Without buses, as after a reset, a bridge claims none.
            if !matches!(function.header, 1 | 2) || subordinate == 0 {
                continue;
            }
            for bus in secondary..=subordinate {
                if once.contains(bus) {
                    twice.insert(bus);
                }
                once.insert(bus);
            }
        }
        Ok(twice)
    }
}

/// A set of bus numbers.
#[derive(Clone, Copy)]
struct Buses([u32; 8]);

impl Buses {
    const NONE: Self = Self([0; 8]);

    fn contains(&self, bus: u8) -> bool {
        self.0[usize::from(bus >> 5)] >> (bus & 31) & 1 != 0
    }

    fn insert(&mut self, bus: u8) {
        self.0[usize::from(bus >> 5)] |= 1 << (bus & 31);
    }
}
