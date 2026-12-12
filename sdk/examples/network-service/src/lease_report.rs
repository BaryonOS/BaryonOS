use super::{bump, support};

/// Resident profile report words (manifest word 176 = 3). 584 is the leased
/// IPv4 address (0 without a lease); 688/696 its first router and prefix.
/// 712 binds the lease to the last carrier generation the service acted on.
/// 704 is odd while these words are being rewritten, so a reader that finds
/// it even sees one consistent lease and link generation.
pub(super) const RESIDENT_GATEWAY: u64 = 688;
pub(super) const RESIDENT_PREFIX: u64 = 696;
pub(super) const RESIDENT_SEQUENCE: u64 = 704;

type Route = ([u8; 4], u8, [u8; 4]);

pub(super) fn publish(previous: &mut Option<Route>, lease: Option<Route>, tick: u64) {
    if *previous == lease {
        return;
    }
    let (address, prefix, gateway) = lease.unwrap_or_default();
    let address = u64::from(u32::from_be_bytes(address));
    bump(RESIDENT_SEQUENCE);
    support::put(584, address);
    support::put(RESIDENT_GATEWAY, u64::from(u32::from_be_bytes(gateway)));
    support::put(RESIDENT_PREFIX, u64::from(prefix));
    // Route-only renewals refresh the snapshot without inventing an address transition.
    if previous.map(|route| route.0) != lease.map(|route| route.0) {
        if lease.is_some() {
            bump(560);
            if support::word(576) == 0 {
                support::put(576, address);
            }
            support::put(616, tick);
        } else {
            bump(568);
            support::put(592, tick);
        }
    }
    bump(RESIDENT_SEQUENCE);
    *previous = lease;
}
