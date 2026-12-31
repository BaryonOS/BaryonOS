//! Read-only connection observations copied into this compositor's private
//! startup page after its readiness acknowledgement. No NIC, socket, endpoint
//! or configuration authority is carried by this record.
use core::fmt::Write;
use nieuw_os_graphics::text::labels::UI;

pub const MAGIC: u64 = u64::from_le_bytes(*b"BARYNET2");
pub const OFFSET: u64 = 832;
pub const SEQUENCE: u64 = OFFSET + 8;
/// Report word: the state that this compositor shows, printed by the kernel as NET:SHOWN.
pub const REPORT: u64 = 944;
const TICKS_PER_MINUTE: u64 = 6000;

/// The kernel decides this (kernel/src/m2/m3/window_net.rs, `state`); the numbers are shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// No record: this session has no network.
    #[default]
    Unavailable = 0,
    /// The network service starts, or is being replaced.
    Starting = 1,
    /// The service, or its link, stays off until the next start of the computer.
    Stopped = 2,
    /// No adapter, or one that stopped.
    NoAdapter = 3,
    NoCable = 4,
    /// The link works, without an address yet.
    Waiting = 5,
    Connected = 6,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetworkStatus {
    pub state: State,
    /// Network-order octets represented as an integer, e.g. 0x0a00020f.
    pub ipv4: u32,
    pub gateway: u32,
    pub prefix: u8,
    pub name_server: u32,
    /// Until the lease of the address ends, unless it is renewed before.
    pub minutes: u64,
}
impl NetworkStatus {
    /// For the bar at the top.
    pub fn label(self) -> &'static str {
        match self.state {
            State::Unavailable => UI.network_unavailable(),
            State::Waiting => UI.network_wait(),
            State::Connected => UI.network_up(),
            _ => UI.network_down(),
        }
    }

    /// For the page Network: the reason, or the facts of the connection with " · " between
    /// them. None of them says that the internet works.
    pub fn describe(self, out: &mut impl Write) -> core::fmt::Result {
        out.write_str(match self.state {
            State::Starting => UI.network_starting(),
            State::Stopped => UI.network_stopped(),
            State::NoAdapter => UI.network_no_adapter(),
            State::NoCable => UI.network_no_cable(),
            _ => self.label(),
        })?;
        if self.state != State::Connected {
            return Ok(());
        }
        let [a, b, c, d] = self.ipv4.to_be_bytes();
        write!(out, " · IPv4 {a}.{b}.{c}.{d}/{}", self.prefix)?;
        for (name, address) in [
            ("Gateway", self.gateway),
            (UI.network_name_server(), self.name_server),
        ] {
            if address != 0 {
                let [a, b, c, d] = address.to_be_bytes();
                write!(out, " · {name} {a}.{b}.{c}.{d}")?;
            }
        }
        let (hours, minutes) = (self.minutes / 60, self.minutes % 60);
        write!(out, " · {} ", UI.network_time_left())?;
        if hours >= 24 {
            write!(out, "{} d {} h", hours / 24, hours % 24)?;
        } else {
            write!(out, "{hours} h {minutes} min")?;
        }
        write!(out, " · {}", UI.internet_unverified())
    }
}

/// One bounded attempt; a racing publication is retried in a later desktop
/// turn. The sequence is checked before, inside and after the eight words.
/// The trusted kernel pins the destination process; this reader cannot grant
/// authority, and never sends the record back as an authentication claim.
pub fn read(mut word: impl FnMut(u64) -> u64, now: u64) -> Option<NetworkStatus> {
    let before = word(SEQUENCE);
    if before == 0 || !before.is_multiple_of(2) {
        return None;
    }
    let words: [u64; 8] = core::array::from_fn(|i| word(OFFSET + i as u64 * 8));
    let after = word(SEQUENCE);
    if words[0] != MAGIC || before != words[1] || before != after {
        return None;
    }
    // A complete record that makes no sense is "unavailable", never the status before it.
    Some(parse(words, now).unwrap_or_default())
}

fn parse(words: [u64; 8], now: u64) -> Option<NetworkStatus> {
    let [_, _, state, ipv4, gateway, prefix, name_server, expires] = words;
    let state = match state {
        1 => State::Starting,
        2 => State::Stopped,
        3 => State::NoAdapter,
        4 => State::NoCable,
        5 => State::Waiting,
        6 => State::Connected,
        _ => return None,
    };
    if state != State::Connected {
        return words[3..]
            .iter()
            .all(|word| *word == 0)
            .then_some(NetworkStatus {
                state,
                ..NetworkStatus::default()
            });
    }
    if ipv4 == 0 || prefix > 32 {
        return None;
    }
    Some(NetworkStatus {
        state,
        ipv4: ipv4.try_into().ok()?,
        gateway: gateway.try_into().ok()?,
        prefix: prefix as u8,
        name_server: name_server.try_into().ok()?,
        minutes: expires.saturating_sub(now).div_ceil(TICKS_PER_MINUTE),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    const DAY: u64 = 24 * 60 * TICKS_PER_MINUTE;
    const GOOD: [u64; 8] = [MAGIC, 2, 6, 0x0a00020f, 0x0a000202, 24, 0x0a000203, DAY + 7];
    fn decode(words: [u64; 8]) -> Option<NetworkStatus> {
        read(|at| words[((at - OFFSET) / 8) as usize], 7)
    }
    fn text(status: NetworkStatus) -> String {
        let mut text = String::new();
        status.describe(&mut text).unwrap();
        text
    }

    #[test]
    fn each_state_gives_its_own_reason_and_no_claim_about_the_internet() {
        for (state, label, reason) in [
            (1, UI.network_down(), UI.network_starting()),
            (2, UI.network_down(), UI.network_stopped()),
            (3, UI.network_down(), UI.network_no_adapter()),
            (4, UI.network_down(), UI.network_no_cable()),
            (5, UI.network_wait(), UI.network_wait()),
        ] {
            let status = decode([MAGIC, 2, state, 0, 0, 0, 0, 0]).unwrap();
            assert_eq!((status.label(), text(status).as_str()), (label, reason));
        }
        let none = NetworkStatus::default();
        assert_eq!(
            (none.label(), text(none).as_str()),
            (UI.network_unavailable(), none.label())
        );
        let connected = decode(GOOD).unwrap();
        assert_eq!(connected.label(), UI.network_up());
        assert_eq!(
            text(connected).split(" · ").collect::<std::vec::Vec<_>>(),
            [
                UI.network_up(),
                "IPv4 10.0.2.15/24",
                "Gateway 10.0.2.2",
                &std::format!("{} 10.0.2.3", UI.network_name_server()),
                &std::format!("{} 1 d 0 h", UI.network_time_left()),
                UI.internet_unverified(),
            ]
        );
    }

    #[test]
    fn the_time_left_is_rounded_up_and_never_below_zero() {
        for (expires, shown) in [
            (0, "0 h 0 min"),
            (8, "0 h 1 min"),
            (7 + TICKS_PER_MINUTE, "0 h 1 min"),
            (8 + 59 * TICKS_PER_MINUTE, "1 h 0 min"),
            (6 + DAY - TICKS_PER_MINUTE, "23 h 59 min"),
            (7 + 7 * DAY, "7 d 0 h"),
        ] {
            let mut words = GOOD;
            words[7] = expires;
            let text = text(decode(words).unwrap());
            assert!(
                text.contains(&std::format!("{} {shown} · ", UI.network_time_left())),
                "{text}"
            );
        }
        // The description of a page holds 256 bytes.
        let most = u64::from(u32::MAX);
        let longest = [MAGIC, 2, 6, most, most, 32, most, u64::MAX];
        assert!(text(decode(longest).unwrap()).len() <= 256);
    }

    #[test]
    fn malformed_stale_and_torn_records_never_become_a_connection_status() {
        let unavailable = Some(NetworkStatus::default());
        for (index, bad) in [(0, 0), (1, 0), (1, 3)] {
            let mut words = GOOD;
            words[index] = bad;
            assert!(decode(words).is_none());
        }
        for (index, bad) in [
            (2, 0),
            (2, 7),
            (3, 0),
            (3, 1u64 << 32),
            (4, 1u64 << 32),
            (5, 33),
            (6, 1u64 << 32),
        ] {
            let mut words = GOOD;
            words[index] = bad;
            assert_eq!(decode(words), unavailable);
        }
        // An address belongs to a connection only.
        for state in 1..6 {
            for index in 3..8 {
                let mut words = [MAGIC, 2, state, 0, 0, 0, 0, 0];
                words[index] = 1;
                assert_eq!(decode(words), unavailable);
            }
        }
        for change_at in 1..=9 {
            let mut calls = 0;
            let torn = |at| {
                calls += 1;
                if at == SEQUENCE && calls > change_at {
                    return 4;
                }
                GOOD[((at - OFFSET) / 8) as usize]
            };
            assert!(read(torn, 7).is_none());
            assert!(calls <= 10);
        }
    }
}
