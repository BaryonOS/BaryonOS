//! Bounded observational leaf-retirement publication; no recovery authority.

/// Startup-page byte offset in the compositor's private page.
pub const MASK_OFFSET: u64 = 536;

/// One bit per window leaf; every other bit is reserved.
pub const LEAF_MASK: u64 = 0b11;
const LEAVES: usize = LEAF_MASK.count_ones() as usize;

/// Latch one of the two leaf bits. Invalid indices or reserved bits are rejected.
pub const fn record(mask: u64, leaf: usize) -> Option<u64> {
    if mask & !LEAF_MASK != 0 || leaf >= LEAVES {
        return None;
    }
    Some(mask | (1u64 << leaf))
}

/// Record an ended leaf for the manifest's actual app count. Capacity alone
/// never authorizes observing another index; invalid or stale bits fail closed.
pub fn record_for_apps(mask: u64, leaf: usize, apps: usize) -> Option<u64> {
    if !(2..=crate::apps::MAX_APPS).contains(&apps) || leaf >= apps {
        return None;
    }
    let allowed = (1u64 << apps) - 1;
    (mask & !allowed == 0).then_some(mask | (1u64 << leaf))
}
