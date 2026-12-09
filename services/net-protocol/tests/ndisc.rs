//! RFC 4861 / RFC 8106 Router Advertisement validity rows; no network I/O.
use nieuw_os_net_protocol::ndisc::{self, Error, INFINITE_LIFETIME, MAX_DNS_SERVERS, MAX_PREFIXES};

const ROUTER_MAC: [u8; 6] = [2, 0, 0, 0, 0, 0xfe];
const LOCAL_MAC: [u8; 6] = [2, 0, 0, 0, 0, 1];
const ROUTER: [u8; 16] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
const ALL_NODES: [u8; 16] = [0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
const PREFIX: [u8; 16] = [0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const DNS_A: [u8; 16] = [
    0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x53,
];
const DNS_B: [u8; 16] = [
    0x20, 0x01, 0x0d, 0xb8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x53,
];

fn prefix_option(prefix: [u8; 16], len: u8, flags: u8, valid: u32, preferred: u32) -> Vec<u8> {
    let mut option = vec![3, 4, len, flags];
    option.extend_from_slice(&valid.to_be_bytes());
    option.extend_from_slice(&preferred.to_be_bytes());
    option.extend_from_slice(&[0; 4]);
    option.extend_from_slice(&prefix);
    option
}

fn rdnss_option(lifetime: u32, servers: &[[u8; 16]]) -> Vec<u8> {
    let units = 1 + 2 * servers.len() as u8;
    let mut option = vec![25, units, 0, 0];
    option.extend_from_slice(&lifetime.to_be_bytes());
    for server in servers {
        option.extend_from_slice(server);
    }
    option
}

fn slla_option(mac: [u8; 6]) -> Vec<u8> {
    let mut option = vec![1, 1];
    option.extend_from_slice(&mac);
    option
}

struct Frame {
    destination_mac: [u8; 6],
    source: [u8; 16],
    destination: [u8; 16],
    hop_limit: u8,
    icmp_type: u8,
    code: u8,
    router_lifetime: u16,
    options: Vec<u8>,
}

impl Frame {
    fn new(options: Vec<u8>) -> Self {
        Self {
            destination_mac: ndisc::multicast_mac(&ALL_NODES),
            source: ROUTER,
            destination: ALL_NODES,
            hop_limit: 255,
            icmp_type: 134,
            code: 0,
            router_lifetime: 1800,
            options,
        }
    }

    fn icmp(&self) -> Vec<u8> {
        let mut icmp = vec![self.icmp_type, self.code, 0, 0, 64, 0x40];
        icmp.extend_from_slice(&self.router_lifetime.to_be_bytes());
        icmp.extend_from_slice(&30_000u32.to_be_bytes());
        icmp.extend_from_slice(&1_000u32.to_be_bytes());
        icmp.extend_from_slice(&self.options);
        let checksum = ndisc::icmpv6_checksum(&self.source, &self.destination, &icmp);
        icmp[2..4].copy_from_slice(&checksum.to_be_bytes());
        icmp
    }

    fn bytes(&self) -> Vec<u8> {
        let icmp = self.icmp();
        let mut frame = Vec::new();
        frame.extend_from_slice(&self.destination_mac);
        frame.extend_from_slice(&ROUTER_MAC);
        frame.extend_from_slice(&[0x86, 0xdd, 0x60, 0, 0, 0]);
        frame.extend_from_slice(&(icmp.len() as u16).to_be_bytes());
        frame.extend_from_slice(&[58, self.hop_limit]);
        frame.extend_from_slice(&self.source);
        frame.extend_from_slice(&self.destination);
        frame.extend_from_slice(&icmp);
        frame
    }
}

fn typical() -> Vec<u8> {
    let mut options = slla_option(ROUTER_MAC);
    options.extend(prefix_option(PREFIX, 64, 0xc0, 2_592_000, 604_800));
    options.extend([5, 1, 0, 0, 0, 0, 0x05, 0xdc]);
    options.extend(rdnss_option(1200, &[DNS_A, DNS_B]));
    options
}

#[test]
fn typical_advertisement_exposes_prefix_router_and_rdnss() {
    let frame = Frame::new(typical()).bytes();
    let ra = ndisc::parse_router_advertisement(&frame).unwrap();
    assert_eq!(ra.source, ROUTER);
    assert_eq!(ra.source_mac, ROUTER_MAC);
    assert_eq!(ra.destination, ALL_NODES);
    assert_eq!(ra.destination_mac, [0x33, 0x33, 0, 0, 0, 1]);
    assert_eq!(ra.router_lifetime, 1800);
    assert!(!ra.managed);
    assert!(ra.other_configuration);
    assert_eq!(ra.current_hop_limit, 64);
    assert_eq!(ra.reachable_time_ms, 30_000);
    assert_eq!(ra.retransmit_timer_ms, 1_000);
    assert_eq!(ra.source_link_layer, Some(ROUTER_MAC));
    assert_eq!(ra.mtu, Some(1500));
    let prefixes = ra.prefixes();
    assert_eq!(prefixes.len(), 1);
    assert_eq!(prefixes[0].prefix, PREFIX);
    assert_eq!(prefixes[0].prefix_len, 64);
    assert!(prefixes[0].on_link && prefixes[0].autonomous);
    assert_eq!(prefixes[0].valid_lifetime, 2_592_000);
    assert_eq!(prefixes[0].preferred_lifetime, 604_800);
    let dns = ra.dns_servers();
    assert_eq!(dns.len(), 2);
    assert_eq!((dns[0].address, dns[0].lifetime), (DNS_A, 1200));
    assert_eq!((dns[1].address, dns[1].lifetime), (DNS_B, 1200));
    assert_eq!((ra.ignored_prefixes, ra.ignored_dns_servers), (0, 0));
}

#[test]
fn solicited_unicast_advertisement_to_link_local_is_accepted() {
    let mut frame = Frame::new(typical());
    frame.destination = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0xa, 0xb, 0xc, 0xd, 1, 2, 3, 4];
    frame.destination_mac = LOCAL_MAC;
    assert!(ndisc::parse_router_advertisement(&frame.bytes()).is_ok());
    frame.destination_mac = [0x33, 0x33, 1, 2, 3, 4];
    assert_eq!(
        ndisc::parse_router_advertisement(&frame.bytes()),
        Err(Error::DestinationMacMismatch)
    );
}

#[test]
fn rfc4861_validity_rows_reject_the_whole_advertisement() {
    let mut off_link = Frame::new(typical());
    off_link.hop_limit = 254;
    assert_eq!(
        ndisc::parse_router_advertisement(&off_link.bytes()),
        Err(Error::InvalidHopLimit(254))
    );

    let mut global_source = Frame::new(typical());
    global_source.source = DNS_A;
    assert_eq!(
        ndisc::parse_router_advertisement(&global_source.bytes()),
        Err(Error::SourceNotLinkLocal)
    );

    let mut code = Frame::new(typical());
    code.code = 1;
    assert_eq!(
        ndisc::parse_router_advertisement(&code.bytes()),
        Err(Error::InvalidCode(1))
    );

    let mut solicit = Frame::new(typical());
    solicit.icmp_type = 133;
    assert_eq!(
        ndisc::parse_router_advertisement(&solicit.bytes()),
        Err(Error::NotRouterAdvertisement(133))
    );

    let mut global_destination = Frame::new(typical());
    global_destination.destination = PREFIX;
    global_destination.destination_mac = LOCAL_MAC;
    assert_eq!(
        ndisc::parse_router_advertisement(&global_destination.bytes()),
        Err(Error::InvalidDestination)
    );

    let mut wrong_group_mac = Frame::new(typical());
    wrong_group_mac.destination_mac = [0x33, 0x33, 0, 0, 0, 2];
    assert_eq!(
        ndisc::parse_router_advertisement(&wrong_group_mac.bytes()),
        Err(Error::DestinationMacMismatch)
    );

    let mut corrupted = Frame::new(typical()).bytes();
    let last = corrupted.len() - 1;
    corrupted[last] ^= 1;
    assert_eq!(
        ndisc::parse_router_advertisement(&corrupted),
        Err(Error::InvalidChecksum)
    );

    let mut zero_option = typical();
    zero_option.extend([200, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(zero_option).bytes()),
        Err(Error::ZeroLengthOption)
    );

    let mut overrun = typical();
    overrun.extend([200, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(overrun).bytes()),
        Err(Error::OptionOverrun)
    );
}

#[test]
fn header_and_length_rows_are_bounded() {
    let frame = Frame::new(typical()).bytes();
    for cut in 0..70 {
        assert!(matches!(
            ndisc::parse_router_advertisement(&frame[..cut]),
            Err(Error::Truncated { .. })
        ));
    }
    assert!(matches!(
        ndisc::parse_router_advertisement(&frame[..frame.len() - 8]),
        Err(Error::PayloadLengthMismatch { .. })
    ));
    let mut padded = frame.clone();
    padded.extend([0; 4]);
    assert!(matches!(
        ndisc::parse_router_advertisement(&padded),
        Err(Error::PayloadLengthMismatch { .. })
    ));

    let mut ipv4 = frame.clone();
    ipv4[12..14].copy_from_slice(&[8, 0]);
    assert_eq!(
        ndisc::parse_router_advertisement(&ipv4),
        Err(Error::NotIpv6EtherType(0x0800))
    );
    let mut version = frame.clone();
    version[14] = 0x40;
    assert_eq!(
        ndisc::parse_router_advertisement(&version),
        Err(Error::IpVersion(4))
    );
    let mut hop_by_hop = frame.clone();
    hop_by_hop[20] = 0;
    assert_eq!(
        ndisc::parse_router_advertisement(&hop_by_hop),
        Err(Error::UnsupportedNextHeader(0))
    );
}

#[test]
fn malformed_known_options_are_rejected() {
    let mut short_prefix = vec![3, 3, 64, 0xc0];
    short_prefix.extend([0; 20]);
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(short_prefix).bytes()),
        Err(Error::MalformedOption(3))
    );
    assert_eq!(
        ndisc::parse_router_advertisement(
            &Frame::new(prefix_option(PREFIX, 129, 0xc0, 1, 1)).bytes()
        ),
        Err(Error::MalformedOption(3))
    );
    let mut even_rdnss = rdnss_option(60, &[DNS_A]);
    even_rdnss[1] = 4;
    even_rdnss.extend([0; 8]);
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(even_rdnss).bytes()),
        Err(Error::MalformedOption(25))
    );
    let empty_rdnss = vec![25, 1, 0, 0, 0, 0, 0, 60];
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(empty_rdnss).bytes()),
        Err(Error::MalformedOption(25))
    );
    let mut double_slla = slla_option(ROUTER_MAC);
    double_slla.extend(slla_option(LOCAL_MAC));
    assert_eq!(
        ndisc::parse_router_advertisement(&Frame::new(double_slla).bytes()),
        Err(Error::MalformedOption(1))
    );
}

#[test]
fn unknown_options_are_skipped_and_excess_entries_counted() {
    let mut options = vec![200, 1, 9, 9, 9, 9, 9, 9];
    for index in 0..(MAX_PREFIXES as u8 + 2) {
        let mut prefix = PREFIX;
        prefix[7] = index;
        options.extend(prefix_option(prefix, 64, 0x40, 600, 300));
    }
    let loopback = {
        let mut address = [0; 16];
        address[15] = 1;
        address
    };
    let mut servers = vec![[0; 16], loopback, ALL_NODES];
    for index in 0..(MAX_DNS_SERVERS as u8 + 1) {
        let mut server = DNS_A;
        server[14] = index;
        servers.push(server);
    }
    options.extend(rdnss_option(INFINITE_LIFETIME, &servers));
    let ra = ndisc::parse_router_advertisement(&Frame::new(options).bytes()).unwrap();
    assert_eq!(ra.prefixes().len(), MAX_PREFIXES);
    assert_eq!(ra.prefixes()[1].prefix[7], 1);
    assert_eq!(ra.ignored_prefixes, 2);
    assert_eq!(ra.dns_servers().len(), MAX_DNS_SERVERS);
    assert!(ra
        .dns_servers()
        .iter()
        .all(|server| server.lifetime == INFINITE_LIFETIME && server.address[..14] == DNS_A[..14]));
    // Three unusable addresses plus one beyond the retained bound.
    assert_eq!(ra.ignored_dns_servers, 4);
}

#[test]
fn every_single_byte_corruption_is_bounded_and_never_panics() {
    let frame = Frame::new(typical()).bytes();
    for index in 0..frame.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut copy = frame.clone();
            copy[index] ^= flip;
            let _ = ndisc::parse_router_advertisement(&copy);
        }
    }
}
