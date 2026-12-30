//! Non-active AMD Basic32 interrupt-remapping entry staging.
//!
//! Field layout: AMD IOMMU Specification 48882, revision 3.10 (February 2025),
//! Figure 15 and Table 20. The inspected AMD-authored document was a mirror copy;
//! the official download was unavailable and official byte identity was not verified.
//!
//! The caller establishes actual Basic32 mode, source DTE and routing authority,
//! CPU/vector allocation, exclusive pinned table ownership, atomic publication,
//! invalidation and acknowledgments. Numeric fields confer none of these rights.
//! RqEoi encodes only the requested field, not a trigger or reverse-routing policy.
//! RemapEn=0 target-aborts requests; SupIOPF=0 does not suppress fault reporting.
//! No live binding, x2APIC, guest/128-bit format or hardware execution is provided.

use crate::Error;

/// Supplied field values, not an authorized interrupt route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Route {
    pub vector: u16,
    pub destination: u64,
    pub request_eoi: bool,
}

/// A non-active four-byte Basic32 entry, with no table ownership or live index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreparedEntry(u32);

impl PreparedEntry {
    pub const fn absent() -> Self {
        Self(0)
    }

    pub const fn word(self) -> u32 {
        self.0
    }

    /// Explicit table byte order; this does not publish an entry.
    pub const fn to_le_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

/// Stage fixed-delivery, physical-destination fields without activating remapping.
/// All byte vectors are encodable; acceptance does not reserve or authorize them.
pub fn prepare_basic_entry(route: Route) -> Result<PreparedEntry, Error> {
    if route.vector > u8::MAX as u16 {
        return Err(Error::Vector);
    }
    if route.destination > u8::MAX as u64 {
        return Err(Error::Destination);
    }
    Ok(PreparedEntry(
        (u32::from(route.vector) << 16)
            | ((route.destination as u32) << 8)
            | (u32::from(route.request_eoi) << 5),
    ))
}
