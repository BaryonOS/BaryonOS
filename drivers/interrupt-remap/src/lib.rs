//! Pure non-active staging; the root API encodes Intel VT-d IRTEs, not authority.
//!
//! Encoding follows Intel VT-d revision 5.0 (August 2024), D51397-017,
//! sections 9.9 and 11.4.3:
//! <https://cdrdv2-public.intel.com/831418/vt-directed-io-spec.pdf>.
//! Only exact-source, fixed-delivery, physical-destination entries are supported.
//! Present and fault-suppression remain clear, including for prepared entries.
//!
//! Numeric capabilities, source IDs, destinations and vectors establish no authority.
//! The caller remains responsible for source and route authorization, exclusive
//! pinned tables, publication and invalidation ordering, compatibility-format
//! refusal, and hardware acknowledgments. Uncertain execution must retain tables
//! and mappings without index reuse. This crate performs none of those operations
//! and produces no live binding. Other Intel entry modes are not covered by this
//! root API; see [`amd`] for separate non-active AMD Basic32 staging.

#![no_std]
#![forbid(unsafe_code)]

pub mod amd;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Unsupported,
    Capabilities,
    Mode,
    Source,
    Vector,
    Destination,
}

/// A checked interpretation of supplied ECAP bits, not a hardware capability grant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capabilities {
    extended: bool,
    extended_required: bool,
}

impl Capabilities {
    /// Validates the IR/QI and EIMER/EIM relationships from section 11.4.3.
    /// No register is read, and a supplied value cannot identify or own a unit.
    pub fn from_ecap(ecap: u64) -> Result<Self, Error> {
        const QI: u64 = 1 << 1;
        const IR: u64 = 1 << 3;
        const EIM: u64 = 1 << 4;
        const EIMER: u64 = 1 << 61;
        if ecap == u64::MAX {
            return Err(Error::Capabilities);
        }
        if ecap & IR == 0 {
            return Err(Error::Unsupported);
        }
        if ecap & QI == 0 || (ecap & EIMER != 0 && ecap & EIM == 0) {
            return Err(Error::Capabilities);
        }
        Ok(Self {
            extended: ecap & EIM != 0,
            extended_required: ecap & EIMER != 0,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApicMode {
    XApic,
    X2Apic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trigger {
    Edge,
    Level,
}

/// Caller-selected field values. Width checks are not routing policy checks.
/// In particular, accepting an 8-bit vector does not reserve or authorize it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    pub source: u32,
    pub vector: u16,
    pub destination: u64,
    pub mode: ApicMode,
    pub trigger: Trigger,
}

/// A non-present IRTE. No table index, resource ownership or live binding is held.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreparedEntry([u64; 2]);

impl PreparedEntry {
    pub const fn absent() -> Self {
        Self([0; 2])
    }

    /// Logical words in Intel table order; this does not publish them to hardware.
    pub const fn words(self) -> [u64; 2] {
        self.0
    }
}

/// Encodes section 9.9 with SVT=01, SQ=00, IM=0, DM=0, RH=0, DLM=000.
/// P=0 blocks requests; FPD=0 preserves fault reporting even while absent.
pub fn prepare_entry(capabilities: Capabilities, route: Route) -> Result<PreparedEntry, Error> {
    if route.source > u16::MAX as u32 {
        return Err(Error::Source);
    }
    if route.vector > u8::MAX as u16 {
        return Err(Error::Vector);
    }
    let destination = match route.mode {
        ApicMode::XApic => {
            if capabilities.extended_required {
                return Err(Error::Mode);
            }
            if route.destination > u8::MAX as u64 {
                return Err(Error::Destination);
            }
            route.destination << 40
        }
        ApicMode::X2Apic => {
            if !capabilities.extended {
                return Err(Error::Mode);
            }
            if route.destination > u32::MAX as u64 {
                return Err(Error::Destination);
            }
            route.destination << 32
        }
    };
    let trigger = u64::from(route.trigger == Trigger::Level) << 4;
    Ok(PreparedEntry([
        destination | (u64::from(route.vector) << 16) | trigger,
        u64::from(route.source) | (1 << 18),
    ]))
}
