//! RFC 4862 / RFC 7217 / RFC 8106 host rows for the SLAAC state; no I/O.
//! The test PRF is a deterministic mixer, not a cryptographic PRF: these rows
//! check the RFC 7217 input contract and state machine, not PRF strength.
use std::cell::RefCell;

use nieuw_os_net_config::slaac::{
    AddressState, Autoconfig, Error, IDGEN_RETRIES, MAX_DNS_SERVERS, StablePrf, TWO_HOURS,
    is_reserved_interface_identifier, stable_interface_identifier,
};
use nieuw_os_net_protocol::ndisc::{self, INFINITE_LIFETIME, RouterAdvertisement};

const ROUTER: [u8; 16] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
const OTHER_ROUTER: [u8; 16] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];
const ALL_NODES: [u8; 16] = [0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
const ROUTER_MAC: [u8; 6] = [2, 0, 0, 0, 0, 0xfe];
const PREFIX: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const PREFIX_B: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const IFACE: &[u8] = b"eth0";
const NETWORK: &[u8] = b"home";

/// FNV-1a over the input, stretched to 32 bytes. `reserved_counters` forces a
/// reserved identifier (all zero) for chosen DAD_Counter values.
#[derive(Default)]
struct TestPrf {
    reserved_counters: Vec<u8>,
    inputs: RefCell<Vec<Vec<u8>>>,
}

impl StablePrf for TestPrf {
    fn derive(&self, input: &[u8]) -> [u8; 32] {
        self.inputs.borrow_mut().push(input.to_vec());
        let counter = *input.last().unwrap();
        if self.reserved_counters.contains(&counter) {
            return [0; 32];
        }
        let mut out = [0; 32];
        for (lane, chunk) in out.chunks_mut(8).enumerate() {
            let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ lane as u64;
            for byte in input {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            chunk.copy_from_slice(&hash.to_be_bytes());
        }
        out
    }
}

struct Ra {
    source: [u8; 16],
    router_lifetime: u16,
    options: Vec<u8>,
}

fn prefix(prefix: [u8; 16], len: u8, flags: u8, valid: u32, preferred: u32) -> Vec<u8> {
    let mut option = vec![3, 4, len, flags];
    option.extend_from_slice(&valid.to_be_bytes());
    option.extend_from_slice(&preferred.to_be_bytes());
    option.extend_from_slice(&[0; 4]);
    option.extend_from_slice(&prefix);
    option
}

fn rdnss(lifetime: u32, servers: &[[u8; 16]]) -> Vec<u8> {
    let mut option = vec![25, 1 + 2 * servers.len() as u8, 0, 0];
    option.extend_from_slice(&lifetime.to_be_bytes());
    for server in servers {
        option.extend_from_slice(server);
    }
    option
}

fn dns(index: u8) -> [u8; 16] {
    let mut address = PREFIX;
    address[15] = index;
    address
}

impl Ra {
    fn new(options: Vec<u8>) -> Self {
        Self {
            source: ROUTER,
            router_lifetime: 1800,
            options,
        }
    }

    fn parse(&self) -> RouterAdvertisement {
        let mut icmp = vec![134, 0, 0, 0, 64, 0];
        icmp.extend_from_slice(&self.router_lifetime.to_be_bytes());
        icmp.extend_from_slice(&[0; 8]);
        icmp.extend_from_slice(&[1, 1]);
        icmp.extend_from_slice(&ROUTER_MAC);
        icmp.extend_from_slice(&self.options);
        let checksum = ndisc::icmpv6_checksum(&self.source, &ALL_NODES, &icmp);
        icmp[2..4].copy_from_slice(&checksum.to_be_bytes());
        let mut frame = ndisc::multicast_mac(&ALL_NODES).to_vec();
        frame.extend_from_slice(&ROUTER_MAC);
        frame.extend_from_slice(&[0x86, 0xdd, 0x60, 0, 0, 0]);
        frame.extend_from_slice(&(icmp.len() as u16).to_be_bytes());
        frame.extend_from_slice(&[58, 255]);
        frame.extend_from_slice(&self.source);
        frame.extend_from_slice(&ALL_NODES);
        frame.extend_from_slice(&icmp);
        ndisc::parse_router_advertisement(&frame).unwrap()
    }
}

fn attached() -> Autoconfig<TestPrf> {
    let mut state = Autoconfig::new(TestPrf::default(), IFACE, NETWORK, 100).unwrap();
    let link_local = state.link_local().unwrap().address;
    state.dad_succeeded(&link_local, 101).unwrap();
    state
}

fn configured(valid: u32, preferred: u32) -> (Autoconfig<TestPrf>, [u8; 16]) {
    let mut state = attached();
    let applied = state
        .apply_advertisement(
            &Ra::new(prefix(PREFIX, 64, 0xc0, valid, preferred)).parse(),
            200,
        )
        .unwrap();
    let address = applied.new_tentative.unwrap();
    state.dad_succeeded(&address, 201).unwrap();
    (state, address)
}

#[test]
fn rfc7217_identifier_is_stable_and_bound_to_every_input() {
    let prf = TestPrf::default();
    let prefix_a = [0x20, 1, 0xd, 0xb8, 0, 1, 0, 0];
    let prefix_b = [0x20, 1, 0xd, 0xb8, 0, 2, 0, 0];
    let id = |prefix: &[u8; 8], iface: &[u8], network: &[u8], counter: u8| {
        stable_interface_identifier(&prf, prefix, iface, network, counter)
            .unwrap()
            .unwrap()
    };
    let base = id(&prefix_a, IFACE, NETWORK, 0);
    assert_eq!(base, id(&prefix_a, IFACE, NETWORK, 0));
    assert_ne!(base, id(&prefix_b, IFACE, NETWORK, 0));
    assert_ne!(base, id(&prefix_a, b"eth1", NETWORK, 0));
    assert_ne!(base, id(&prefix_a, IFACE, b"cafe", 0));
    assert_ne!(base, id(&prefix_a, IFACE, NETWORK, 1));
    // Length prefixes keep ("eth0", "home") apart from ("eth0h", "ome").
    assert_ne!(base, id(&prefix_a, b"eth0h", b"ome", 0));
    let inputs = prf.inputs.borrow();
    assert_eq!(
        inputs[0],
        [&prefix_a[..], &[4], IFACE, &[4], NETWORK, &[0]].concat()
    );
    assert_eq!(
        stable_interface_identifier(&prf, &prefix_a, b"", NETWORK, 0),
        Err(Error::InvalidNetIface)
    );
    assert_eq!(
        stable_interface_identifier(&prf, &prefix_a, &[1; 17], NETWORK, 0),
        Err(Error::InvalidNetIface)
    );
    assert_eq!(
        stable_interface_identifier(&prf, &prefix_a, IFACE, &[1; 33], 0),
        Err(Error::InvalidNetworkId)
    );
}

#[test]
fn rfc5453_reserved_identifiers_are_detected_at_their_bounds() {
    assert!(is_reserved_interface_identifier(&[0; 8]));
    assert!(is_reserved_interface_identifier(&[
        2, 0, 0x5e, 0xff, 0xfe, 0, 0, 0
    ]));
    assert!(is_reserved_interface_identifier(&[
        2, 0, 0x5e, 0xff, 0xfe, 0xff, 0xff, 0xff
    ]));
    assert!(!is_reserved_interface_identifier(&[
        2, 0, 0x5e, 0xff, 0xfd, 0xff, 0xff, 0xff
    ]));
    assert!(is_reserved_interface_identifier(&[
        0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x80
    ]));
    assert!(is_reserved_interface_identifier(&[
        0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff
    ]));
    assert!(!is_reserved_interface_identifier(&[
        0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f
    ]));
    assert!(!is_reserved_interface_identifier(&[0, 0, 0, 0, 0, 0, 0, 1]));
}

#[test]
fn attachment_starts_with_a_tentative_stable_link_local_address() {
    let state = Autoconfig::new(TestPrf::default(), IFACE, NETWORK, 7).unwrap();
    let link_local = state.link_local().unwrap();
    assert_eq!(link_local.address[..8], [0xfe, 0x80, 0, 0, 0, 0, 0, 0]);
    assert_eq!(link_local.state, AddressState::Tentative);
    assert!(!link_local.usable());
    assert_eq!(link_local.dad_counter, 0);
    let again = Autoconfig::new(TestPrf::default(), IFACE, NETWORK, 9).unwrap();
    assert_eq!(again.link_local().unwrap().address, link_local.address);
    assert!(state.global().is_none() && state.router().is_none());
}

#[test]
fn reserved_identifiers_advance_the_dad_counter() {
    let prf = TestPrf {
        reserved_counters: vec![0, 1],
        ..TestPrf::default()
    };
    let state = Autoconfig::new(prf, IFACE, NETWORK, 0).unwrap();
    assert_eq!(state.link_local().unwrap().dad_counter, 2);

    let all = TestPrf {
        reserved_counters: (0..=IDGEN_RETRIES).collect(),
        ..TestPrf::default()
    };
    let mut disabled = Autoconfig::new(all, IFACE, NETWORK, 0).unwrap();
    assert!(disabled.disabled() && disabled.link_local().is_none());
    assert_eq!(
        disabled.apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 600, 300)).parse(), 1),
        Err(Error::Disabled)
    );
}

#[test]
fn advertised_prefix_forms_a_tentative_global_then_preferred_deprecated_gone() {
    let mut state = attached();
    let ra = Ra::new(prefix(PREFIX, 64, 0xc0, 600, 300)).parse();
    let applied = state.apply_advertisement(&ra, 200).unwrap();
    let address = applied.new_tentative.unwrap();
    assert_eq!(address[..8], PREFIX[..8]);
    assert_ne!(address[8..], state.link_local().unwrap().address[8..]);
    let global = state.global().unwrap();
    assert_eq!(global.state, AddressState::Tentative);
    assert_eq!(
        (global.preferred_until, global.valid_until),
        (Some(500), Some(800))
    );
    // A repeat advertisement does not create another tentative address.
    assert_eq!(
        state.apply_advertisement(&ra, 200).unwrap().new_tentative,
        None
    );
    assert_eq!(state.dad_succeeded(&[0; 16], 202), Err(Error::NotTentative));
    state.dad_succeeded(&address, 202).unwrap();
    assert_eq!(state.global().unwrap().state, AddressState::Preferred);
    assert_eq!(state.dad_succeeded(&address, 203), Err(Error::NotTentative));
    state.expire(499).unwrap();
    assert_eq!(state.global().unwrap().state, AddressState::Preferred);
    state.expire(500).unwrap();
    assert_eq!(state.global().unwrap().state, AddressState::Deprecated);
    assert!(state.global().unwrap().usable());
    state.expire(800).unwrap();
    assert!(state.global().is_none());
}

#[test]
fn rfc4862_ignore_rows_form_no_address() {
    let rows = [
        prefix(PREFIX, 64, 0x80, 600, 300),
        prefix(ROUTER, 64, 0xc0, 600, 300),
        prefix(ALL_NODES, 64, 0xc0, 600, 300),
        prefix(PREFIX, 64, 0xc0, 300, 600),
        prefix(PREFIX, 48, 0xc0, 600, 300),
        prefix(PREFIX, 64, 0xc0, 0, 0),
    ];
    for row in rows {
        let mut state = attached();
        let applied = state
            .apply_advertisement(&Ra::new(row).parse(), 200)
            .unwrap();
        assert_eq!(applied.new_tentative, None);
        assert_eq!(applied.ignored_prefixes, 1);
        assert!(state.global().is_none());
    }
    // One global address: a second prefix waits for the first to expire.
    let (mut state, address) = configured(600, 300);
    let applied = state
        .apply_advertisement(&Ra::new(prefix(PREFIX_B, 64, 0xc0, 600, 300)).parse(), 300)
        .unwrap();
    assert_eq!((applied.new_tentative, applied.ignored_prefixes), (None, 1));
    assert_eq!(state.global().unwrap().address, address);
    state.expire(800).unwrap();
    let applied = state
        .apply_advertisement(&Ra::new(prefix(PREFIX_B, 64, 0xc0, 600, 300)).parse(), 800)
        .unwrap();
    assert_eq!(applied.new_tentative.unwrap()[..8], PREFIX_B[..8]);
}

#[test]
fn rfc4862_two_hour_rule_limits_unauthenticated_shortening() {
    let day = 86_400;
    // Remaining 1 day, advertised 0: clamp to two hours, never immediate loss.
    let (mut state, _) = configured(day, day);
    state
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 0, 0)).parse(), 300)
        .unwrap();
    let global = state.global().unwrap();
    assert_eq!(global.valid_until, Some(300 + TWO_HOURS));
    assert_eq!(global.state, AddressState::Deprecated);
    // Remaining <= two hours: a shorter advertisement is ignored.
    state
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 60, 0)).parse(), 400)
        .unwrap();
    assert_eq!(state.global().unwrap().valid_until, Some(300 + TWO_HOURS));
    // Longer than remaining: accepted; preferred lifetime revives the address.
    state
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 7000, 50)).parse(), 500)
        .unwrap();
    let global = state.global().unwrap();
    assert_eq!(global.valid_until, Some(7500));
    assert_eq!(global.state, AddressState::Preferred);
    // More than two hours: accepted, including a shortening from infinity.
    let (mut infinite, _) = configured(INFINITE_LIFETIME, INFINITE_LIFETIME);
    assert_eq!(infinite.global().unwrap().valid_until, None);
    infinite
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 1800, 0)).parse(), 300)
        .unwrap();
    assert_eq!(
        infinite.global().unwrap().valid_until,
        Some(300 + TWO_HOURS)
    );
    infinite
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 9000, 9000)).parse(), 400)
        .unwrap();
    assert_eq!(infinite.global().unwrap().valid_until, Some(9400));
}

#[test]
fn dad_conflicts_regenerate_until_the_retry_bound() {
    let mut state = attached();
    let applied = state
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 600, 300)).parse(), 200)
        .unwrap();
    let mut address = applied.new_tentative.unwrap();
    for counter in 1..=IDGEN_RETRIES {
        let next = state.dad_failed(&address, 201).unwrap().unwrap();
        assert_ne!(next, address);
        assert_eq!(next[..8], PREFIX[..8]);
        let global = state.global().unwrap();
        assert_eq!(
            (global.dad_counter, global.state),
            (counter, AddressState::Tentative)
        );
        address = next;
    }
    assert_eq!(state.dad_failed(&address, 202), Ok(None));
    assert!(state.global().is_none());
    // The exhausted prefix is not retried on this attachment.
    let applied = state
        .apply_advertisement(&Ra::new(prefix(PREFIX, 64, 0xc0, 600, 300)).parse(), 203)
        .unwrap();
    assert_eq!((applied.new_tentative, applied.ignored_prefixes), (None, 1));
    assert_eq!(state.dad_failed(&address, 204), Err(Error::NotTentative));
}

#[test]
fn link_local_dad_exhaustion_disables_ipv6_on_the_interface() {
    let mut state = Autoconfig::new(TestPrf::default(), IFACE, NETWORK, 0).unwrap();
    let mut address = state.link_local().unwrap().address;
    for _ in 0..IDGEN_RETRIES {
        address = state.dad_failed(&address, 1).unwrap().unwrap();
    }
    assert_eq!(state.dad_failed(&address, 2), Ok(None));
    assert!(state.disabled());
    assert!(state.link_local().is_none() && state.global().is_none());
    assert_eq!(state.dad_succeeded(&address, 3), Err(Error::Disabled));
    assert_eq!(
        state.apply_advertisement(&Ra::new(Vec::new()).parse(), 4),
        Err(Error::Disabled)
    );
}

#[test]
fn default_router_follows_lifetime_and_admits_one_router() {
    let mut state = attached();
    state
        .apply_advertisement(&Ra::new(Vec::new()).parse(), 200)
        .unwrap();
    let router = state.router().unwrap();
    assert_eq!(
        (router.address, router.link_layer),
        (ROUTER, Some(ROUTER_MAC))
    );
    assert_eq!(router.valid_until, 2000);
    let mut other = Ra::new(Vec::new());
    other.source = OTHER_ROUTER;
    state.apply_advertisement(&other.parse(), 300).unwrap();
    assert_eq!(state.router().unwrap().address, ROUTER);
    let mut leaving = Ra::new(Vec::new());
    leaving.router_lifetime = 0;
    state.apply_advertisement(&leaving.parse(), 400).unwrap();
    assert!(state.router().is_none());
    state.apply_advertisement(&other.parse(), 500).unwrap();
    assert_eq!(state.router().unwrap().address, OTHER_ROUTER);
    state.expire(2300).unwrap();
    assert!(state.router().is_none());
}

#[test]
fn rdnss_entries_follow_rfc8106_lifetimes_and_bound() {
    let mut state = attached();
    state
        .apply_advertisement(&Ra::new(rdnss(600, &[dns(1), dns(2)])).parse(), 200)
        .unwrap();
    let list = state.dns_servers();
    assert_eq!(list[0].unwrap().address, dns(1));
    assert_eq!(list[0].unwrap().valid_until, Some(800));
    assert_eq!(list[1].unwrap().address, dns(2));
    assert!(list[2].is_none());
    // Update in place, then remove with lifetime 0.
    state
        .apply_advertisement(&Ra::new(rdnss(900, &[dns(1)])).parse(), 300)
        .unwrap();
    assert_eq!(state.dns_servers()[0].unwrap().valid_until, Some(1200));
    state
        .apply_advertisement(&Ra::new(rdnss(0, &[dns(2)])).parse(), 310)
        .unwrap();
    assert!(state.dns_servers()[1].is_none());
    // Fill, then a longer-lived server replaces the one expiring first.
    state
        .apply_advertisement(&Ra::new(rdnss(100, &[dns(3), dns(4)])).parse(), 320)
        .unwrap();
    assert!(state.dns_servers().iter().all(Option::is_some));
    let applied = state
        .apply_advertisement(&Ra::new(rdnss(50, &[dns(5)])).parse(), 330)
        .unwrap();
    assert_eq!(applied.ignored_dns_servers, 1);
    state
        .apply_advertisement(&Ra::new(rdnss(INFINITE_LIFETIME, &[dns(6)])).parse(), 340)
        .unwrap();
    let addresses: Vec<_> = state
        .dns_servers()
        .iter()
        .map(|entry| entry.unwrap().address)
        .collect();
    assert_eq!(addresses.len(), MAX_DNS_SERVERS);
    assert!(addresses.contains(&dns(6)) && addresses.contains(&dns(1)));
    assert!(!addresses.contains(&dns(5)));
    state.expire(10_000).unwrap();
    let left: Vec<_> = state
        .dns_servers()
        .iter()
        .flatten()
        .map(|s| s.address)
        .collect();
    assert_eq!(left, vec![dns(6)]);
}

#[test]
fn clock_rollback_is_rejected_without_state_change() {
    let (mut state, address) = configured(600, 300);
    let before = state.global();
    assert_eq!(state.expire(150), Err(Error::ClockWentBackwards));
    assert_eq!(
        state.apply_advertisement(&Ra::new(Vec::new()).parse(), 150),
        Err(Error::ClockWentBackwards)
    );
    assert_eq!(
        state.dad_failed(&address, 150),
        Err(Error::ClockWentBackwards)
    );
    assert_eq!(state.global(), before);
}
