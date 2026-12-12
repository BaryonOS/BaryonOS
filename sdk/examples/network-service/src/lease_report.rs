use super::{bump, support};

/// Resident profile report words (manifest word 176 = 3). 584 is the leased
/// IPv4 address (0 without a lease); 688/696 its first router and prefix.
/// 712 binds the lease to the last carrier generation the service acted on.
/// 704 is odd while these words are being rewritten, so a reader that finds
/// it even sees one consistent lease and link generation.
pub(super) const RESIDENT_GATEWAY: u64 = 688;
pub(super) const RESIDENT_PREFIX: u64 = 696;
pub(super) const RESIDENT_SEQUENCE: u64 = 704;

pub(super) fn publish(leased: &mut Option<u64>, lease: Option<([u8; 4], u8, [u8; 4])>, tick: u64) {
    let address = lease.map(|(address, _, _)| u64::from(u32::from_be_bytes(address)));
    if address != *leased {
        // The resident report words (584 current address, 688/696
        // router and prefix, 704 even when consistent), so the window
        // session's C4 TEST profiles read the same status record.
        let (_, prefix, gateway) = lease.unwrap_or(([0; 4], 0, [0; 4]));
        bump(RESIDENT_SEQUENCE);
        support::put(584, address.unwrap_or(0));
        support::put(RESIDENT_GATEWAY, u64::from(u32::from_be_bytes(gateway)));
        support::put(RESIDENT_PREFIX, u64::from(prefix));
        if let Some(address) = address {
            bump(560);
            if support::word(576) == 0 {
                support::put(576, address);
            }
            support::put(616, tick);
        } else {
            bump(568);
            support::put(592, tick);
        }
        bump(RESIDENT_SEQUENCE);
        *leased = address;
    }
}
