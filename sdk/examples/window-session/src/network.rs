//! Read-only connection observations copied into this compositor's private
//! startup page after its readiness acknowledgement. No NIC, socket, endpoint
//! or configuration authority is carried by this record.
use nieuw_os_graphics::text::labels::UI;

pub const MAGIC: u64 = u64::from_le_bytes(*b"BARYNET1");
pub const OFFSET: u64 = 832;
pub const SEQUENCE: u64 = OFFSET + 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkStatus {
    pub available: bool,
    /// Kernel broker and carrier are usable; NIC presence alone is not enough.
    pub link_up: bool,
    /// Network-order octets represented as an integer, e.g. 0x0a00020f.
    pub ipv4: u32,
    pub gateway: u32,
    pub prefix: u8,
}
impl NetworkStatus {
    pub const fn label(self) -> &'static str {
        if !self.available {
            UI.network_unavailable
        } else if !self.link_up {
            UI.network_down
        } else if self.ipv4 == 0 {
            UI.network_wait
        } else {
            UI.network_up
        }
    }
}

/// One bounded attempt; a racing publication is retried in a later desktop
/// turn. The sequence is checked before, inside and after the eight words.
/// The trusted kernel pins the destination process; this reader cannot grant
/// authority, and never sends the record back as an authentication claim.
pub fn read(mut word: impl FnMut(u64) -> u64) -> Option<NetworkStatus> {
    let before = word(SEQUENCE);
    if before == 0 || !before.is_multiple_of(2) {
        return None;
    }
    let words: [u64; 8] = core::array::from_fn(|i| word(OFFSET + i as u64 * 8));
    let after = word(SEQUENCE);
    if words[0] != MAGIC
        || before != words[1]
        || before != after
        || words[2] > 1
        || words[3] > u32::MAX as u64
        || words[4] > u32::MAX as u64
        || words[5] > 32
        || (words[2] == 0 && words[3..6].iter().any(|v| *v != 0))
        || (words[3] == 0 && (words[4] != 0 || words[5] != 0))
    {
        return None;
    }
    Some(NetworkStatus {
        available: true,
        link_up: words[2] == 1,
        ipv4: words[3] as u32,
        gateway: words[4] as u32,
        prefix: words[5] as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode(words: [u64; 8]) -> Option<NetworkStatus> {
        read(|at| words[((at - OFFSET) / 8) as usize])
    }
    #[test]
    fn reports_only_link_and_address_without_claiming_internet_access() {
        let [unavailable, down, waiting, up] = match UI.language_tag {
            "en" => [
                "Network unavailable",
                "No network",
                "Getting an address",
                "Network connected",
            ],
            "nl" => [
                "Netwerk niet beschikbaar",
                "Geen netwerk",
                "Adres verkrijgen",
                "Netwerk verbonden",
            ],
            tag => panic!("missing network labels for {tag}"),
        };
        assert_eq!(NetworkStatus::default().label(), unavailable);
        assert_eq!(decode([MAGIC, 2, 0, 0, 0, 0, 0, 0]).unwrap().label(), down);
        assert_eq!(
            decode([MAGIC, 2, 1, 0, 0, 0, 0, 0]).unwrap().label(),
            waiting
        );
        let connected = decode([MAGIC, 2, 1, 0x0a00020f, 0x0a000202, 24, 1, 0]).unwrap();
        assert_eq!(connected.label(), up);
        assert_eq!(connected.ipv4.to_be_bytes(), [10, 0, 2, 15]);
    }
    #[test]
    fn malformed_stale_and_torn_records_never_become_a_connection_status() {
        let good = [MAGIC, 2, 1, 0x0a00020f, 0x0a000202, 24, 1, 0];
        for (index, bad) in [
            (0, 0),
            (1, 0),
            (1, 3),
            (2, 2),
            (3, 1u64 << 32),
            (4, 1u64 << 32),
            (5, 33),
        ] {
            let mut words = good;
            words[index] = bad;
            assert!(decode(words).is_none());
        }
        assert!(decode([MAGIC, 2, 0, 1, 0, 0, 1, 1]).is_none());
        assert!(decode([MAGIC, 2, 1, 0, 1, 24, 1, 0]).is_none());
        for change_at in 1..=9 {
            let mut calls = 0;
            assert!(read(|at| {
                calls += 1;
                let mut value = good[((at - OFFSET) / 8) as usize];
                if at == SEQUENCE && calls > change_at {
                    value = 4;
                }
                value
            })
            .is_none());
            assert!(calls <= 10);
        }
    }
}
