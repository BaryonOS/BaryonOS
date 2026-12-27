//! Window init and the apps use the same monotonic clock and expiry boundary.
pub const CONTROL_TICKS: u64 = 200;

/// Reject future timestamps as well as requests init has given up.
pub fn current(sent: u64, now: u64) -> bool {
    now.checked_sub(sent).is_some_and(|age| age < CONTROL_TICKS)
}

pub fn sent(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}
