//! Bounded IPv6 Router Advertisement parsing: RFC 4861 sections 4.2 and 6.1.2,
//! Prefix Information (RFC 4861 section 4.6.2), MTU (section 4.6.4) and
//! Recursive DNS Server options (RFC 8106 section 5.1). No I/O or authority.
//!
//! A Router Advertisement is unauthenticated on-link input with the same trust
//! as a DHCPv4 answer. A parsed prefix, router or DNS server grants no network
//! destination, process right or name-resolution permission. Only an IPv6
//! header directly followed by ICMPv6 is supported; extension headers are
//! reported as unsupported rather than skipped. Work is bounded by the frame.

use crate::ETHERNET_HEADER_BYTES;

pub const ETHERTYPE_IPV6: u16 = 0x86dd;
pub const IPV6_HEADER_BYTES: usize = 40;
pub const NEXT_HEADER_ICMPV6: u8 = 58;
pub const ICMPV6_ROUTER_ADVERTISEMENT: u8 = 134;
/// RFC 4861 section 6.1.2: ICMP length, without options, is at least 16.
pub const ROUTER_ADVERTISEMENT_BYTES: usize = 16;
/// RFC 4861 section 6.1.2: a router advertisement must arrive with hop limit 255.
pub const NDISC_HOP_LIMIT: u8 = 255;
/// Retained prefix options. A one-address client needs one; the second keeps
/// a renumbering advertisement (old prefix with lifetime 0, new prefix) whole.
pub const MAX_PREFIXES: usize = 2;
/// Retained RDNSS addresses per advertisement (RFC 8106 section 5.3.1 lets the
/// implementation bound its list). Excess addresses are counted, not stored.
pub const MAX_DNS_SERVERS: usize = 3;
/// RFC 4861 / RFC 8106: all-ones lifetime means infinity.
pub const INFINITE_LIFETIME: u32 = u32::MAX;

const OPTION_SOURCE_LINK_LAYER: u8 = 1;
const OPTION_PREFIX_INFORMATION: u8 = 3;
const OPTION_MTU: u8 = 5;
const OPTION_RDNSS: u8 = 25;
const PREFIX_FLAG_ON_LINK: u8 = 0x80;
const PREFIX_FLAG_AUTONOMOUS: u8 = 0x40;
const ALL_NODES: [u8; 16] = [0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated {
        needed: usize,
        available: usize,
    },
    NotIpv6EtherType(u16),
    IpVersion(u8),
    /// Includes every extension header; this parser does not walk them.
    UnsupportedNextHeader(u8),
    PayloadLengthMismatch {
        declared: u16,
        available: usize,
    },
    NotRouterAdvertisement(u8),
    InvalidCode(u8),
    InvalidHopLimit(u8),
    SourceNotLinkLocal,
    InvalidDestination,
    /// The Ethernet destination does not match the IPv6 destination's mapping.
    DestinationMacMismatch,
    InvalidChecksum,
    /// RFC 4861 section 6.1.2: a zero option length discards the whole packet.
    ZeroLengthOption,
    OptionOverrun,
    /// A known option whose fixed length or contents are malformed.
    MalformedOption(u8),
}

/// Untrusted prefix option fields. Lifetimes are in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefixInformation {
    pub prefix: [u8; 16],
    pub prefix_len: u8,
    pub on_link: bool,
    pub autonomous: bool,
    pub valid_lifetime: u32,
    pub preferred_lifetime: u32,
}

impl PrefixInformation {
    const EMPTY: Self = Self {
        prefix: [0; 16],
        prefix_len: 0,
        on_link: false,
        autonomous: false,
        valid_lifetime: 0,
        preferred_lifetime: 0,
    };
}

/// One RDNSS address with the lifetime of the option that carried it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DnsServer {
    pub address: [u8; 16],
    pub lifetime: u32,
}

impl DnsServer {
    const EMPTY: Self = Self {
        address: [0; 16],
        lifetime: 0,
    };
}

/// Borrow-free result; every field is an untrusted packet value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouterAdvertisement {
    pub source_mac: [u8; 6],
    pub destination_mac: [u8; 6],
    pub source: [u8; 16],
    pub destination: [u8; 16],
    pub current_hop_limit: u8,
    pub managed: bool,
    pub other_configuration: bool,
    pub router_lifetime: u16,
    pub reachable_time_ms: u32,
    pub retransmit_timer_ms: u32,
    pub source_link_layer: Option<[u8; 6]>,
    pub mtu: Option<u32>,
    prefixes: [PrefixInformation; MAX_PREFIXES],
    prefix_count: usize,
    /// Well-formed prefix options beyond `MAX_PREFIXES`.
    pub ignored_prefixes: u16,
    dns_servers: [DnsServer; MAX_DNS_SERVERS],
    dns_count: usize,
    /// RDNSS addresses beyond `MAX_DNS_SERVERS`, or unusable ones
    /// (unspecified, loopback, multicast), counted and not stored.
    pub ignored_dns_servers: u16,
}

impl RouterAdvertisement {
    pub fn prefixes(&self) -> &[PrefixInformation] {
        &self.prefixes[..self.prefix_count]
    }
    pub fn dns_servers(&self) -> &[DnsServer] {
        &self.dns_servers[..self.dns_count]
    }
}

pub fn is_link_local_unicast(address: &[u8; 16]) -> bool {
    address[0] == 0xfe && address[1] & 0xc0 == 0x80
}

pub fn is_multicast(address: &[u8; 16]) -> bool {
    address[0] == 0xff
}

/// Unspecified, loopback or multicast: never a usable unicast peer.
pub fn is_unusable_unicast(address: &[u8; 16]) -> bool {
    let mut loopback = [0; 16];
    loopback[15] = 1;
    *address == [0; 16] || *address == loopback || is_multicast(address)
}

/// RFC 2464 section 7: 33:33 followed by the low 32 bits of the group.
pub fn multicast_mac(group: &[u8; 16]) -> [u8; 6] {
    [0x33, 0x33, group[12], group[13], group[14], group[15]]
}

/// RFC 4443 section 2.3 checksum over the IPv6 pseudo-header and `message`.
/// Returns the value to store in the checksum field (with that field zero).
/// Error detection only; it does not authenticate a router.
pub fn icmpv6_checksum(source: &[u8; 16], destination: &[u8; 16], message: &[u8]) -> u16 {
    // Callers bound `message` by an Ethernet frame, far below u32::MAX.
    let length = (message.len() as u32).to_be_bytes();
    let pseudo_tail = [0, 0, 0, NEXT_HEADER_ICMPV6];
    crate::internet_checksum(&[source, destination, &length, &pseudo_tail, message])
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn copy16(bytes: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0; 16];
    out.copy_from_slice(&bytes[offset..offset + 16]);
    out
}

fn copy6(bytes: &[u8], offset: usize) -> [u8; 6] {
    let mut out = [0; 6];
    out.copy_from_slice(&bytes[offset..offset + 6]);
    out
}

/// Validate one FCS-stripped Ethernet frame carrying a Router Advertisement.
/// The frame must end exactly at the IPv6 payload: the smallest valid RA
/// (70 bytes) exceeds the 60-byte Ethernet minimum, so padding never applies.
/// The caller still checks that the Ethernet destination is this interface
/// (all-nodes multicast or its own MAC) before using the result.
pub fn parse_router_advertisement(frame: &[u8]) -> Result<RouterAdvertisement, Error> {
    let header_end = ETHERNET_HEADER_BYTES + IPV6_HEADER_BYTES;
    if frame.len() < header_end + ROUTER_ADVERTISEMENT_BYTES {
        return Err(Error::Truncated {
            needed: header_end + ROUTER_ADVERTISEMENT_BYTES,
            available: frame.len(),
        });
    }
    let ether_type = u16_at(frame, 12);
    if ether_type != ETHERTYPE_IPV6 {
        return Err(Error::NotIpv6EtherType(ether_type));
    }
    let ip = &frame[ETHERNET_HEADER_BYTES..];
    let version = ip[0] >> 4;
    if version != 6 {
        return Err(Error::IpVersion(version));
    }
    let payload_len = u16_at(ip, 4);
    let available = frame.len() - header_end;
    if usize::from(payload_len) != available {
        return Err(Error::PayloadLengthMismatch {
            declared: payload_len,
            available,
        });
    }
    if ip[6] != NEXT_HEADER_ICMPV6 {
        return Err(Error::UnsupportedNextHeader(ip[6]));
    }
    let icmp = &frame[header_end..];
    if icmp[0] != ICMPV6_ROUTER_ADVERTISEMENT {
        return Err(Error::NotRouterAdvertisement(icmp[0]));
    }
    if icmp[1] != 0 {
        return Err(Error::InvalidCode(icmp[1]));
    }
    if ip[7] != NDISC_HOP_LIMIT {
        return Err(Error::InvalidHopLimit(ip[7]));
    }
    let source = copy16(ip, 8);
    let destination = copy16(ip, 24);
    if !is_link_local_unicast(&source) {
        return Err(Error::SourceNotLinkLocal);
    }
    let destination_mac = copy6(frame, 0);
    if destination == ALL_NODES {
        if destination_mac != multicast_mac(&destination) {
            return Err(Error::DestinationMacMismatch);
        }
    } else if !is_link_local_unicast(&destination) {
        return Err(Error::InvalidDestination);
    } else if destination_mac[0] & 1 != 0 {
        return Err(Error::DestinationMacMismatch);
    }
    // A correct checksum field makes the folded sum over the message zero.
    if icmpv6_checksum(&source, &destination, icmp) != 0 {
        return Err(Error::InvalidChecksum);
    }

    let mut advertisement = RouterAdvertisement {
        source_mac: copy6(frame, 6),
        destination_mac,
        source,
        destination,
        current_hop_limit: icmp[4],
        managed: icmp[5] & 0x80 != 0,
        other_configuration: icmp[5] & 0x40 != 0,
        router_lifetime: u16_at(icmp, 6),
        reachable_time_ms: u32_at(icmp, 8),
        retransmit_timer_ms: u32_at(icmp, 12),
        source_link_layer: None,
        mtu: None,
        prefixes: [PrefixInformation::EMPTY; MAX_PREFIXES],
        prefix_count: 0,
        ignored_prefixes: 0,
        dns_servers: [DnsServer::EMPTY; MAX_DNS_SERVERS],
        dns_count: 0,
        ignored_dns_servers: 0,
    };

    let mut offset = ROUTER_ADVERTISEMENT_BYTES;
    while offset < icmp.len() {
        if icmp.len() - offset < 2 {
            return Err(Error::OptionOverrun);
        }
        let kind = icmp[offset];
        let units = usize::from(icmp[offset + 1]);
        if units == 0 {
            return Err(Error::ZeroLengthOption);
        }
        let length = units * 8;
        if length > icmp.len() - offset {
            return Err(Error::OptionOverrun);
        }
        let option = &icmp[offset..offset + length];
        match kind {
            OPTION_SOURCE_LINK_LAYER => {
                // Ethernet link-layer address option is exactly 8 octets.
                if units != 1 || advertisement.source_link_layer.is_some() {
                    return Err(Error::MalformedOption(kind));
                }
                advertisement.source_link_layer = Some(copy6(option, 2));
            }
            OPTION_MTU => {
                if units != 1 || advertisement.mtu.is_some() {
                    return Err(Error::MalformedOption(kind));
                }
                advertisement.mtu = Some(u32_at(option, 4));
            }
            OPTION_PREFIX_INFORMATION => {
                if units != 4 || option[2] > 128 {
                    return Err(Error::MalformedOption(kind));
                }
                let prefix = PrefixInformation {
                    prefix_len: option[2],
                    on_link: option[3] & PREFIX_FLAG_ON_LINK != 0,
                    autonomous: option[3] & PREFIX_FLAG_AUTONOMOUS != 0,
                    valid_lifetime: u32_at(option, 4),
                    preferred_lifetime: u32_at(option, 8),
                    prefix: copy16(option, 16),
                };
                if advertisement.prefix_count < MAX_PREFIXES {
                    advertisement.prefixes[advertisement.prefix_count] = prefix;
                    advertisement.prefix_count += 1;
                } else {
                    advertisement.ignored_prefixes =
                        advertisement.ignored_prefixes.saturating_add(1);
                }
            }
            OPTION_RDNSS => {
                // RFC 8106 section 5.1: at least one address, so length >= 3,
                // and (length - 1) / 2 addresses means the length is odd.
                if units < 3 || units % 2 == 0 {
                    return Err(Error::MalformedOption(kind));
                }
                let lifetime = u32_at(option, 4);
                let mut address_offset = 8;
                while address_offset < length {
                    let address = copy16(option, address_offset);
                    address_offset += 16;
                    if is_unusable_unicast(&address) || advertisement.dns_count == MAX_DNS_SERVERS {
                        advertisement.ignored_dns_servers =
                            advertisement.ignored_dns_servers.saturating_add(1);
                        continue;
                    }
                    advertisement.dns_servers[advertisement.dns_count] =
                        DnsServer { address, lifetime };
                    advertisement.dns_count += 1;
                }
            }
            // RFC 4861 section 4.6: unrecognised options are silently skipped.
            _ => {}
        }
        offset += length;
    }
    Ok(advertisement)
}
