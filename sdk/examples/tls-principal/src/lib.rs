#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! TLS principal skeleton (docs/implementation/N03-NATIVE-TRANSPORT.md).
//!
//! `serve` dispatches one TLS1 request for the kernel-authenticated sender;
//! `link` supplies Rustls over one NET1 session. Every missing input refuses.

extern crate alloc;

#[cfg(feature = "test-tls1-fixture")]
pub mod fixture;
pub mod link;

use core::num::NonZeroU64;
use nieuw_os_net_tls::tls1::{
    Authorised, ConnState, Connector, Policy, Received, Request, Service, Status, HEADER, SIZE,
};

/// One fixture peer record, or none.
pub struct FixturePolicy {
    record: Option<(NonZeroU64, Authorised)>,
}

impl FixturePolicy {
    // The TEST profile provisions the record from the embedded read-only
    // fixture (K decision on #1017); product builds have no record yet, so
    // this holds `None` and every `open` is refused.
    pub const fn new(record: Option<(NonZeroU64, Authorised)>) -> Self {
        Self { record }
    }
}

impl Policy for FixturePolicy {
    fn current(&self, record: NonZeroU64) -> Option<Authorised> {
        self.record
            .filter(|(id, _)| *id == record)
            .map(|(_, peer)| peer)
    }
}

/// Bytes after the header in an `Open` reply.
pub const PRINCIPAL: usize = 49;

/// Handles one request from `owner` (the kernel-authenticated sender) and
/// returns the reply length. The reply never names another owner's state.
///
/// shortcut: provisional reply layout until P and B review the TLS1 codes:
/// byte 0 echoes the operation, byte 1 is 0 or the `Status`, byte 2 is the
/// `ConnState` (State) or 1 for End (Receive); words at 8 and 16 carry the
/// token (Open) or the accepted count (Send at 8); u16 at 24 is the payload
/// length. An Open payload is peer record, generation (u64 LE), role, SPKI hash.
pub fn serve<C: Connector, P: Policy>(
    service: &mut Service<C, P>,
    owner: u64,
    request: &[u8],
    reply: &mut [u8; SIZE],
) -> usize {
    reply.fill(0);
    let outcome = Request::decode(request).and_then(|r| dispatch(service, owner, r, reply));
    reply[0] = request.first().copied().unwrap_or(0);
    match outcome {
        Ok(length) => {
            reply[24..26].copy_from_slice(&(length as u16).to_le_bytes());
            HEADER + length
        }
        Err(status) => {
            // Also clears plaintext a link wrote before it failed.
            reply[1..].fill(0);
            reply[1] = status as u8;
            HEADER
        }
    }
}

fn dispatch<C: Connector, P: Policy>(
    service: &mut Service<C, P>,
    owner: u64,
    request: Request<'_>,
    reply: &mut [u8; SIZE],
) -> Result<usize, Status> {
    let put = |reply: &mut [u8; SIZE], at: usize, value: u64| {
        reply[at..at + 8].copy_from_slice(&value.to_le_bytes())
    };
    match request {
        Request::Open { record } => {
            let (token, principal) = service.open(owner, record)?;
            put(reply, 8, token.epoch());
            put(reply, 16, token.id());
            put(reply, HEADER, principal.peer_record.get());
            put(reply, HEADER + 8, principal.generation.get());
            reply[HEADER + 16] = principal.role;
            reply[HEADER + 17..HEADER + PRINCIPAL].copy_from_slice(&principal.leaf_spki_sha256);
            Ok(PRINCIPAL)
        }
        Request::Send { token, data } => {
            let sent = service.send(owner, token, data)?;
            put(reply, 8, sent as u64);
            Ok(0)
        }
        Request::Receive { token, max } => {
            match service.receive(owner, token, &mut reply[HEADER..HEADER + max])? {
                Received::Data(n) => Ok(n),
                Received::End => {
                    reply[2] = 1;
                    Ok(0)
                }
            }
        }
        Request::State { token } => {
            reply[2] = match service.state(owner, token)? {
                ConnState::Open => 0,
                ConnState::Closed => 1,
                ConnState::Reauthenticate => 2,
            };
            Ok(0)
        }
        Request::Close { token } => service.close(owner, token).map(|()| 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nieuw_os_net_tls::profile::{p3::PeerPin, Refusal};
    use nieuw_os_net_tls::tls1::{Link, LinkEnd, Token, MAX_PLAINTEXT};

    const OWNER: u64 = 7;
    const RECORD: NonZeroU64 = NonZeroU64::new(9).unwrap();

    fn pin() -> PeerPin {
        PeerPin::new(NonZeroU64::MIN, [0x11; 32])
    }

    fn peer() -> Authorised {
        Authorised {
            role: 3,
            pin: pin(),
        }
    }

    struct FakeLink {
        fail_receive: bool,
    }

    impl Link for FakeLink {
        fn gate(&self, current: PeerPin) -> Result<(), Refusal> {
            (current == pin()).then_some(()).ok_or(Refusal::Peer)
        }
        fn send(&mut self, plaintext: &[u8]) -> Result<usize, LinkEnd> {
            Ok(plaintext.len())
        }
        fn receive(&mut self, out: &mut [u8]) -> Result<Received, LinkEnd> {
            out[..2].copy_from_slice(b"hi");
            if self.fail_receive {
                Err(LinkEnd::Closed)
            } else {
                Ok(Received::Data(2))
            }
        }
        fn close_notify(&mut self) {}
    }

    struct FakeConnector {
        fail_receive: bool,
    }

    impl Connector for FakeConnector {
        type Link = FakeLink;
        fn connect(&mut self, _: NonZeroU64, _: &Authorised) -> Option<FakeLink> {
            Some(FakeLink {
                fail_receive: self.fail_receive,
            })
        }
    }

    fn service(
        record: Option<(NonZeroU64, Authorised)>,
        fail_receive: bool,
    ) -> Service<FakeConnector, FixturePolicy> {
        Service::new(
            NonZeroU64::new(5).unwrap(),
            &[OWNER],
            1,
            FakeConnector { fail_receive },
            FixturePolicy::new(record),
        )
    }

    fn request(op: u8, first: u64, id: u64, length: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; HEADER];
        bytes[0] = op;
        bytes[8..16].copy_from_slice(&first.to_le_bytes());
        bytes[16..24].copy_from_slice(&id.to_le_bytes());
        bytes[24..26].copy_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    fn word(reply: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(reply[at..at + 8].try_into().unwrap())
    }

    fn open(s: &mut Service<FakeConnector, FixturePolicy>, reply: &mut [u8; SIZE]) -> Token {
        assert_eq!(
            serve(s, OWNER, &request(1, RECORD.get(), 0, 0, &[]), reply),
            HEADER + PRINCIPAL
        );
        assert_eq!(reply[1], 0);
        Token::from_parts(word(reply, 8), word(reply, 16))
    }

    #[test]
    fn malformed_and_unregistered_requests_are_refused_without_payload() {
        let mut s = service(Some((RECORD, peer())), false);
        let mut reply = [0xff; SIZE];
        assert_eq!(serve(&mut s, OWNER, &[1; 8], &mut reply), HEADER);
        assert_eq!((reply[0], reply[1]), (1, Status::Malformed as u8));
        assert!(reply[2..].iter().all(|&b| b == 0));
        let open = request(1, RECORD.get(), 0, 0, &[]);
        assert_eq!(serve(&mut s, 8, &open, &mut reply), HEADER);
        assert_eq!(reply[1], Status::Unregistered as u8);
    }

    #[test]
    fn every_open_is_refused_until_the_fixture_record_is_provisioned() {
        let mut s = service(None, false);
        let mut reply = [0; SIZE];
        let open = request(1, RECORD.get(), 0, 0, &[]);
        assert_eq!(serve(&mut s, OWNER, &open, &mut reply), HEADER);
        assert_eq!(reply[1], Status::Revoked as u8);
        let mut other = service(Some((RECORD, peer())), false);
        let unknown = request(1, RECORD.get() + 1, 0, 0, &[]);
        assert_eq!(serve(&mut other, OWNER, &unknown, &mut reply), HEADER);
        assert_eq!(reply[1], Status::Revoked as u8);
    }

    #[test]
    fn open_send_receive_state_close_round_trip() {
        let mut s = service(Some((RECORD, peer())), false);
        let mut reply = [0; SIZE];
        let token = open(&mut s, &mut reply);
        assert_eq!(token.epoch(), 5);
        assert_eq!(word(&reply, HEADER), RECORD.get());
        assert_eq!(word(&reply, HEADER + 8), 1);
        assert_eq!(reply[HEADER + 16], 3);
        assert_eq!(reply[HEADER + 17..HEADER + PRINCIPAL], [0x11; 32]);

        let (epoch, id) = (token.epoch(), token.id());
        let send = request(2, epoch, id, 3, b"abc");
        assert_eq!(serve(&mut s, OWNER, &send, &mut reply), HEADER);
        assert_eq!((reply[1], word(&reply, 8)), (0, 3));

        let receive = request(3, epoch, id, MAX_PLAINTEXT as u16, &[]);
        assert_eq!(serve(&mut s, OWNER, &receive, &mut reply), HEADER + 2);
        assert_eq!((reply[1], &reply[24..26]), (0, &[2, 0][..]));
        assert_eq!(&reply[HEADER..HEADER + 2], b"hi");

        // Another owner cannot use the token.
        assert_eq!(serve(&mut s, 8, &receive, &mut reply), HEADER);
        assert_eq!(reply[1], Status::Unregistered as u8);

        let state = request(4, epoch, id, 0, &[]);
        assert_eq!(serve(&mut s, OWNER, &state, &mut reply), HEADER);
        assert_eq!((reply[1], reply[2]), (0, 0));
        assert_eq!(
            serve(&mut s, OWNER, &request(5, epoch, id, 0, &[]), &mut reply),
            HEADER
        );
        assert_eq!(reply[1], 0);
        assert_eq!(serve(&mut s, OWNER, &state, &mut reply), HEADER);
        assert_eq!(reply[1], Status::InvalidToken as u8);
    }

    #[test]
    fn failed_receive_clears_plaintext_written_by_the_link() {
        let mut s = service(Some((RECORD, peer())), true);
        let mut reply = [0; SIZE];
        let token = open(&mut s, &mut reply);
        let receive = request(3, token.epoch(), token.id(), 8, &[]);
        assert_eq!(serve(&mut s, OWNER, &receive, &mut reply), HEADER);
        assert_eq!(reply[1], Status::Closed as u8);
        assert!(reply[2..].iter().all(|&b| b == 0));
    }
}
