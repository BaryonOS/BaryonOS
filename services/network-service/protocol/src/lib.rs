#![no_std]
#![forbid(unsafe_code)]
//! NET1: bounded IPC bytes, never authority or a network authentication claim.
pub const TAG: u64 = u64::from_le_bytes(*b"NETRPC01");
pub const VERSION: u16 = 1;
pub const SIZE: usize = 256;
pub const HEADER: usize = 48;
pub const DATA: usize = SIZE - HEADER;
/// Longest Resolve hostname: bounded by one request body, not the 253-byte
/// DNS maximum. shortcut: longer names need a multi-message request format.
pub const MAX_NAME: usize = DATA;
/// At most this many addresses (4 bytes, or 16 for family 6) in one Resolve reply.
pub const MAX_RESOLVED: usize = 8;
/// Header byte 46 (#925): 0 = IPv4 in bytes 40..44; 6 = IPv6, whose 16-byte
/// address leads the data area of OpenTcp and SendUdp.
pub const FAMILY_IPV4: u8 = 0;
pub const FAMILY_IPV6: u8 = 6;
pub const IPV6: usize = 16;
const REPLY: u16 = 0x8000;
#[repr(u16)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    OpenTcp = 1,
    SendTcp = 2,
    ReceiveTcp = 3,
    CloseTcp = 4,
    State = 5,
    SendUdp = 6,
    ReceiveUdp = 7,
    Retire = 8,
    /// A (family 0) or AAAA (family 6) lookup through the caller's granted,
    /// lease-provided DNS server.
    Resolve = 9,
}
impl Operation {
    fn decode(value: u16) -> Result<Self, Error> {
        Ok(match value {
            1 => Self::OpenTcp,
            2 => Self::SendTcp,
            3 => Self::ReceiveTcp,
            4 => Self::CloseTcp,
            5 => Self::State,
            6 => Self::SendUdp,
            7 => Self::ReceiveUdp,
            8 => Self::Retire,
            9 => Self::Resolve,
            _ => return Err(Error::Operation),
        })
    }
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Ok = 0,
    Again = 1,
    Malformed = 2,
    Access = 3,
    Stale = 4,
    Replay = 5,
    Busy = 6,
    Closed = 7,
    Timeout = 8,
    Uncertain = 9,
    Exhausted = 10,
    /// Authoritative NXDOMAIN or no address of the requested type.
    NotFound = 11,
    /// SERVFAIL, truncation (no TCP fallback) or another server refusal.
    ServerFailure = 12,
}
impl Status {
    fn decode(value: u32) -> Result<Self, Error> {
        Ok(match value {
            0 => Self::Ok,
            1 => Self::Again,
            2 => Self::Malformed,
            3 => Self::Access,
            4 => Self::Stale,
            5 => Self::Replay,
            6 => Self::Busy,
            7 => Self::Closed,
            8 => Self::Timeout,
            9 => Self::Uncertain,
            10 => Self::Exhausted,
            11 => Self::NotFound,
            12 => Self::ServerFailure,
            _ => return Err(Error::Status),
        })
    }
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionState {
    Closed = 0,
    Connecting = 1,
    Established = 2,
    PeerClosed = 3,
    Closing = 4,
    TimedOut = 5,
}
impl ConnectionState {
    pub fn decode(value: u32) -> Result<Self, Error> {
        Ok(match value {
            0 => Self::Closed,
            1 => Self::Connecting,
            2 => Self::Established,
            3 => Self::PeerClosed,
            4 => Self::Closing,
            5 => Self::TimedOut,
            _ => return Err(Error::Argument),
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Length,
    Magic,
    Version,
    Operation,
    Status,
    Argument,
    Reserved,
    Identity,
    Binding,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeaderFields {
    pub operation: Operation,
    pub request: u64,
    pub epoch: u64,
    pub connection: u64,
    pub argument: u32,
    pub address: [u8; 4],
    pub port: u16,
    pub family: u8,
}
#[derive(Clone, Copy)]
pub struct Packet {
    bytes: [u8; SIZE],
}
fn get16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn get32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn get64(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
/// E1 (#925): refuse IPv6 destinations that alias IPv4 (`::ffff:0:0/96`,
/// `::/96` except `::1`) or need a scope or multicast grant (`fe80::/10`,
/// `ff00::/8`). `::1` stays a grant-configuration question, as 127/8 does.
pub fn valid_ipv6_destination(a: &[u8; IPV6]) -> bool {
    let aliases =
        a[..10] == [0; 10] && (a[10..12] == [0xff, 0xff] || a[10..12] == [0, 0] && *a != LOOPBACK6);
    !aliases && a[0] != 0xff && !(a[0] == 0xfe && a[1] & 0xc0 == 0x80)
}
const LOOPBACK6: [u8; IPV6] = {
    let mut a = [0; IPV6];
    a[15] = 1;
    a
};
/// Bytes of IPv6 address before the payload in the data area.
fn address_length(h: &HeaderFields) -> usize {
    if h.family == FAMILY_IPV6 && matches!(h.operation, Operation::OpenTcp | Operation::SendUdp) {
        IPV6
    } else {
        0
    }
}
/// ASCII LDH hostname, optional trailing dot, labels of 1..=63 bytes that
/// start and end alphanumeric. Checked again by the service's DNS encoder.
pub fn valid_name(name: &[u8]) -> bool {
    let text = name.strip_suffix(b".").unwrap_or(name);
    !text.is_empty()
        && name.len() <= MAX_NAME
        && text.split(|b| *b == b'.').all(|label| {
            (1..=63).contains(&label.len())
                && label[0].is_ascii_alphanumeric()
                && label[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        })
}
fn resolved_size(family: u8) -> usize {
    if family == FAMILY_IPV6 {
        IPV6
    } else {
        4
    }
}
impl HeaderFields {
    fn encode(self, status: Status, reply: bool) -> [u8; SIZE] {
        let mut b = [0; SIZE];
        b[..4].copy_from_slice(b"NET1");
        b[4..6].copy_from_slice(&VERSION.to_le_bytes());
        b[6..8].copy_from_slice(
            &(self.operation as u16 | if reply { REPLY } else { 0 }).to_le_bytes(),
        );
        b[8..16].copy_from_slice(&self.request.to_le_bytes());
        b[16..24].copy_from_slice(&self.epoch.to_le_bytes());
        b[24..32].copy_from_slice(&self.connection.to_le_bytes());
        b[32..36].copy_from_slice(&(status as u32).to_le_bytes());
        b[36..40].copy_from_slice(&self.argument.to_le_bytes());
        b[40..44].copy_from_slice(&self.address);
        b[44..46].copy_from_slice(&self.port.to_le_bytes());
        b[46] = self.family;
        b
    }
}
impl Packet {
    pub fn request(header: HeaderFields, data: &[u8]) -> Result<Self, Error> {
        if header.request == 0 || header.epoch == 0 {
            return Err(Error::Identity);
        }
        let mut p = Self {
            bytes: header.encode(Status::Ok, false),
        };
        let length = match header.operation {
            Operation::SendTcp | Operation::SendUdp | Operation::Resolve => {
                header.argument as usize
            }
            _ => 0,
        };
        let length = length + address_length(&header);
        if data.len() != length || length > DATA {
            return Err(Error::Argument);
        }
        p.bytes[HEADER..HEADER + length].copy_from_slice(data);
        Self::decode_request(&p.bytes)
    }
    pub fn response(mut header: HeaderFields, status: Status, argument: u32, data: &[u8]) -> Self {
        header.argument = argument;
        let mut p = Self {
            bytes: header.encode(status, true),
        };
        if status == Status::Ok
            && matches!(
                header.operation,
                Operation::ReceiveTcp | Operation::ReceiveUdp | Operation::Resolve
            )
        {
            assert_eq!(data.len(), argument as usize);
            assert!(data.len() <= DATA);
            p.bytes[HEADER..HEADER + data.len()].copy_from_slice(data)
        } else {
            assert!(data.is_empty())
        }
        p
    }
    fn decode(bytes: &[u8], reply: bool) -> Result<Self, Error> {
        if bytes.len() != SIZE {
            return Err(Error::Length);
        }
        if &bytes[..4] != b"NET1" {
            return Err(Error::Magic);
        }
        if get16(bytes, 4) != VERSION {
            return Err(Error::Version);
        }
        let op = get16(bytes, 6);
        if (op & REPLY != 0) != reply {
            return Err(Error::Operation);
        }
        Operation::decode(op & !REPLY)?;
        Status::decode(get32(bytes, 32))?;
        if !matches!(bytes[46], FAMILY_IPV4 | FAMILY_IPV6) || bytes[47] != 0 {
            return Err(Error::Reserved);
        }
        let mut out = [0; SIZE];
        out.copy_from_slice(bytes);
        Ok(Self { bytes: out })
    }
    pub fn decode_request(bytes: &[u8]) -> Result<Self, Error> {
        let p = Self::decode(bytes, false)?;
        let h = p.header();
        if h.request == 0 || h.epoch == 0 || p.status() != Status::Ok {
            return Err(Error::Identity);
        }
        if h.family == FAMILY_IPV6
            && (!matches!(
                h.operation,
                Operation::OpenTcp | Operation::SendUdp | Operation::Resolve
            ) || h.address != [0; 4])
        {
            return Err(Error::Reserved);
        }
        let address = address_length(&h);
        if address != 0 && !valid_ipv6_destination(p.ipv6().as_ref().unwrap()) {
            return Err(Error::Argument);
        }
        let payload = match h.operation {
            Operation::SendTcp | Operation::SendUdp => {
                if h.argument as usize > DATA - address {
                    return Err(Error::Argument);
                }
                h.argument as usize
            }
            Operation::OpenTcp => {
                if !(1..=6000).contains(&h.argument) {
                    return Err(Error::Argument);
                }
                0
            }
            Operation::Resolve => {
                let length = h.argument as usize;
                if length > MAX_NAME || !valid_name(&p.bytes[HEADER..HEADER + length]) {
                    return Err(Error::Argument);
                }
                length
            }
            _ => {
                if h.argument != 0 {
                    return Err(Error::Argument);
                }
                0
            }
        };
        let data_length = address + payload;
        if !matches!(h.operation, Operation::OpenTcp | Operation::SendUdp)
            && (h.address != [0; 4] || h.port != 0)
        {
            return Err(Error::Reserved);
        }
        if matches!(
            h.operation,
            Operation::OpenTcp
                | Operation::SendUdp
                | Operation::ReceiveUdp
                | Operation::Retire
                | Operation::Resolve
        ) && h.connection != 0
        {
            return Err(Error::Reserved);
        }
        if p.bytes[HEADER + data_length..].iter().any(|b| *b != 0) {
            return Err(Error::Reserved);
        }
        Ok(p)
    }
    pub fn decode_response(bytes: &[u8], expected: HeaderFields) -> Result<Self, Error> {
        let p = Self::decode(bytes, true)?;
        let h = p.header();
        if h.operation != expected.operation
            || h.request != expected.request
            || h.epoch != expected.epoch
            || h.address != expected.address
            || h.port != expected.port
            || h.family != expected.family
            || h.operation != Operation::OpenTcp && h.connection != expected.connection
        {
            return Err(Error::Binding);
        }
        let length = if p.status() == Status::Ok
            && matches!(
                h.operation,
                Operation::ReceiveTcp | Operation::ReceiveUdp | Operation::Resolve
            ) {
            h.argument as usize
        } else {
            0
        };
        if length > DATA || p.bytes[HEADER + length..].iter().any(|b| *b != 0) {
            return Err(Error::Reserved);
        }
        if p.status() != Status::Ok && h.argument != 0 {
            return Err(Error::Argument);
        }
        if p.status() == Status::Ok {
            match h.operation {
                Operation::OpenTcp => {
                    if h.connection == 0 || h.argument != ConnectionState::Connecting as u32 {
                        return Err(Error::Argument);
                    }
                }
                Operation::SendTcp | Operation::SendUdp => {
                    if h.argument > expected.argument {
                        return Err(Error::Argument);
                    }
                }
                Operation::State => {
                    ConnectionState::decode(h.argument)?;
                }
                Operation::CloseTcp | Operation::Retire => {
                    if h.argument != 0 {
                        return Err(Error::Argument);
                    }
                }
                Operation::Resolve
                    if length == 0
                        || length % resolved_size(h.family) != 0
                        || length > resolved_size(h.family) * MAX_RESOLVED =>
                {
                    return Err(Error::Argument);
                }
                _ => {}
            }
        }
        Ok(p)
    }
    /// Correlation only, for a same-peer malformed-frame refusal. The native
    /// service still authenticates the actual sender and ingress beforehand.
    pub fn refusal_header(bytes: &[u8], epoch: u64) -> Option<HeaderFields> {
        if bytes.len() < HEADER || &bytes[..4] != b"NET1" || get16(bytes, 4) != VERSION {
            return None;
        }
        Some(HeaderFields {
            operation: Operation::decode(get16(bytes, 6)).ok()?,
            request: get64(bytes, 8),
            epoch,
            connection: get64(bytes, 24),
            argument: 0,
            address: bytes[40..44].try_into().unwrap(),
            port: get16(bytes, 44),
            // Echo only a defined family: a refused byte 46 replies as IPv4.
            family: if bytes[46] == FAMILY_IPV6 {
                FAMILY_IPV6
            } else {
                FAMILY_IPV4
            },
        })
    }
    pub fn header(&self) -> HeaderFields {
        HeaderFields {
            operation: Operation::decode(get16(&self.bytes, 6) & !REPLY).unwrap(),
            request: get64(&self.bytes, 8),
            epoch: get64(&self.bytes, 16),
            connection: get64(&self.bytes, 24),
            argument: get32(&self.bytes, 36),
            address: self.bytes[40..44].try_into().unwrap(),
            port: get16(&self.bytes, 44),
            family: self.bytes[46],
        }
    }
    /// The IPv6 destination of a family 6 OpenTcp or SendUdp.
    pub fn ipv6(&self) -> Option<[u8; IPV6]> {
        (address_length(&self.header()) != 0)
            .then(|| self.bytes[HEADER..HEADER + IPV6].try_into().unwrap())
    }
    pub fn status(&self) -> Status {
        Status::decode(get32(&self.bytes, 32)).unwrap()
    }
    pub fn bytes(&self) -> &[u8; SIZE] {
        &self.bytes
    }
    pub fn data(&self) -> &[u8] {
        let h = self.header();
        let length = if matches!(
            h.operation,
            Operation::SendTcp
                | Operation::SendUdp
                | Operation::ReceiveTcp
                | Operation::ReceiveUdp
                | Operation::Resolve
        ) {
            h.argument as usize
        } else {
            0
        };
        let start = HEADER + address_length(&h);
        &self.bytes[start..start + length.min(SIZE - start)]
    }
}
