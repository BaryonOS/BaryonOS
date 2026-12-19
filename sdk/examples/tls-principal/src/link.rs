//! Rustls client over one NET1 session with the unbuffered discipline of
//! services/net-tls/tests/loopback.rs: `discard` is applied only after the
//! state released the input, the incomplete ciphertext suffix is kept, and
//! `TransmitTlsData` is retired only after NET1 accepted every byte. No TLS
//! record is ever sent twice; an uncertain NET1 outcome ends the link.

use alloc::{rc::Rc, sync::Arc, vec, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    num::NonZeroU64,
};
use nieuw_os_net_client::{
    Connection, ConnectionState as Net1State, Error as Net1Error, Read, Session,
    Status as Net1Status, DATA,
};
use nieuw_os_net_tls::{
    b1::Provider,
    profile::{
        p3::{self, PeerGate, PeerPin},
        Refusal,
    },
    tls1::{Authorised, Connector, Link, LinkEnd, Received},
};
use nieuw_os_sdk_runtime::Transport;
use rustls::{
    client::UnbufferedClientConnection,
    pki_types::{CertificateDer, DnsName, ServerName},
    sign::{CertifiedKey, SingleCertAndKey},
    time_provider::TimeProvider,
    unbuffered::{
        ConnectionState, EncodeError, EncryptError, InsufficientSizeError, UnbufferedStatus,
    },
    Error,
};
use zeroize::Zeroize;

/// Largest TLS record including header and expansion (RFC 8446 5.2).
const MAX_RECORD: usize = 5 + 16_384 + 256;
const MAX_INCOMING: usize = MAX_RECORD + DATA;
const MAX_OUTGOING: usize = 4 * MAX_RECORD;
/// Decrypted plaintext held until the consumer reads it; reserved up front so
/// it is never reallocated and copied.
const MAX_PLAIN: usize = 2 * 16_384;

/// The terminal end of a NET1 failure, or `None` when nothing was accepted
/// and asking again is safe.
pub fn net1_end(error: Net1Error) -> Option<LinkEnd> {
    match error {
        Net1Error::Service(Net1Status::Again | Net1Status::Busy) => None,
        Net1Error::Service(Net1Status::Access) => Some(LinkEnd::Revoked),
        Net1Error::Uncertain | Net1Error::Service(Net1Status::Uncertain) => {
            Some(LinkEnd::Uncertain)
        }
        _ => Some(LinkEnd::Closed),
    }
}

/// The TLS principal's own identity for one peer record. The resolver exists
/// only after `keys_match() == Ok(())`; unknown consistency is a refusal.
pub struct Identity {
    record: NonZeroU64,
    alpn: Vec<u8>,
    test_ca: CertificateDer<'static>,
    name: DnsName<'static>,
    leaf: Arc<SingleCertAndKey>,
}

impl Identity {
    pub fn new(
        record: NonZeroU64,
        alpn: &[u8],
        test_ca: CertificateDer<'static>,
        name: DnsName<'static>,
        leaf: CertifiedKey,
    ) -> Result<Self, Error> {
        leaf.keys_match()?;
        Ok(Self {
            record,
            alpn: alpn.to_vec(),
            test_ca,
            name,
            leaf: Arc::new(SingleCertAndKey::from(leaf)),
        })
    }
}

/// Bounds shared by every NET1 wait.
#[derive(Clone, Copy)]
pub struct Limits {
    pub open_timeout_ticks: u32,
    /// Idle polls before a wait fails closed.
    pub polls: usize,
    pub pause: fn(),
}

/// Why the last `connect` refused, for the startup-page diagnostics only.
#[repr(u64)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refused {
    None = 0,
    Identity = 1,
    Time = 2,
    Config = 3,
    Random = 4,
    Net1Open = 5,
    Net1State = 6,
    Handshake = 7,
    UnknownIssuer = 8,
    WrongName = 9,
    WrongPin = 10,
}

pub struct NetConnector<T> {
    session: Rc<RefCell<Session<T>>>,
    destination: ([u8; 4], u16),
    limits: Limits,
    provider: &'static Provider,
    clock: Arc<dyn TimeProvider>,
    identity: Option<Identity>,
    refused: Rc<Cell<Refused>>,
}

impl<T: Transport> NetConnector<T> {
    /// `provider` draws only from its Key Service RANDOM lease and `clock`
    /// is the certificate clock (`CertificateClock`, or the verified TEST
    /// fixture time in the TEST profile); neither has a fallback.
    pub fn new(
        session: Session<T>,
        destination: ([u8; 4], u16),
        limits: Limits,
        provider: &'static Provider,
        clock: Arc<dyn TimeProvider>,
        identity: Option<Identity>,
    ) -> Self {
        Self {
            session: Rc::new(RefCell::new(session)),
            destination,
            limits,
            provider,
            clock,
            identity,
            refused: Rc::new(Cell::new(Refused::None)),
        }
    }

    /// The reason of the last refused `connect`, shared for diagnostics.
    pub fn refused(&self) -> Rc<Cell<Refused>> {
        self.refused.clone()
    }

    fn refuse<V>(&self, reason: Refused) -> Option<V> {
        self.refused.set(reason);
        None
    }
}

// A refused NET1 open accepts nothing. Time can disappear during the
// subsequent wait, so each new attempt needs a fresh check.
fn open_net1(
    limits: Limits,
    clock: &dyn TimeProvider,
    mut open: impl FnMut() -> Result<Connection, Net1Error>,
) -> Result<Connection, Refused> {
    for _ in 0..limits.polls {
        clock.current_time().ok_or(Refused::Time)?;
        match open() {
            Ok(connection) => return Ok(connection),
            Err(error) if net1_end(error).is_none() => (limits.pause)(),
            Err(_) => break,
        }
    }
    Err(Refused::Net1Open)
}

fn timed_handshake(
    clock: &dyn TimeProvider,
    handshake: impl FnOnce() -> Result<(), Refused>,
) -> Result<(), Refused> {
    clock.current_time().ok_or(Refused::Time)?;
    handshake()?;
    // Rustls checks certificate validity. Also refuse handoff if the clock
    // became unavailable while completing the exchange.
    clock.current_time().ok_or(Refused::Time)?;
    Ok(())
}

impl<T: Transport> Connector for NetConnector<T> {
    type Link = NetLink<T>;

    fn connect(&mut self, record: NonZeroU64, peer: &Authorised) -> Option<NetLink<T>> {
        self.refused.set(Refused::None);
        let Some(identity) = self.identity.as_ref().filter(|id| id.record == record) else {
            return self.refuse(Refused::Identity);
        };
        // Untrusted or missing time refuses before any network effect.
        if self.clock.current_time().is_none() {
            return self.refuse(Refused::Time);
        }
        let Ok((config, gate)) = p3::client_config(
            self.provider,
            self.clock.clone(),
            &identity.alpn,
            identity.test_ca.clone(),
            identity.name.clone(),
            peer.pin,
            identity.leaf.clone(),
        ) else {
            return self.refuse(Refused::Config);
        };
        // Fresh config without resumption or early data; the ClientHello key
        // share draws RANDOM here, so a RANDOM failure refuses before NET1.
        let Ok(tls) = UnbufferedClientConnection::new(
            Arc::new(config),
            ServerName::DnsName(identity.name.clone()),
        ) else {
            return self.refuse(Refused::Random);
        };
        let (address, port) = self.destination;
        let connection = match open_net1(self.limits, self.clock.as_ref(), || {
            self.session
                .borrow_mut()
                .open(address, port, self.limits.open_timeout_ticks)
        }) {
            Ok(connection) => connection,
            Err(reason) => return self.refuse(reason),
        };
        // From here `Drop` closes the NET1 connection on every refusal.
        let mut link = NetLink {
            session: self.session.clone(),
            connection,
            limits: self.limits,
            tls,
            gate,
            incoming: Vec::new(),
            outgoing: Vec::new(),
            plain: Vec::with_capacity(MAX_PLAIN),
            peer_closed: false,
            handshake_refusal: Refused::Handshake,
        };
        if link.established().is_none() {
            return self.refuse(Refused::Net1State);
        }
        if let Err(reason) = timed_handshake(self.clock.as_ref(), || {
            link.handshake().map_err(|_| link.handshake_refusal)
        }) {
            return self.refuse(reason);
        }
        Some(link)
    }
}

enum Step {
    Again,
    NeedInput,
    Idle,
    Sent,
}

/// One completed TLS 1.3 client connection over one NET1 connection.
pub struct NetLink<T: Transport> {
    session: Rc<RefCell<Session<T>>>,
    connection: Connection,
    limits: Limits,
    tls: UnbufferedClientConnection,
    gate: PeerGate,
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    plain: Vec<u8>,
    peer_closed: bool,
    handshake_refusal: Refused,
}

/// Sends every byte in NET1 `DATA`-sized fragments. A refused fragment is
/// retried only when NET1 reported that it accepted nothing.
fn send_all<T: Transport>(
    session: &RefCell<Session<T>>,
    connection: Connection,
    bytes: &[u8],
    limits: Limits,
) -> Result<(), LinkEnd> {
    let mut session = session.try_borrow_mut().map_err(|_| LinkEnd::Closed)?;
    send_fragments(bytes, limits, |part| session.send(connection, part))
}

fn send_fragments(
    mut bytes: &[u8],
    limits: Limits,
    mut send: impl FnMut(&[u8]) -> Result<usize, Net1Error>,
) -> Result<(), LinkEnd> {
    let total = bytes.len();
    let mut idle = 0;
    while !bytes.is_empty() {
        let fragment = &bytes[..bytes.len().min(DATA)];
        match send(fragment) {
            Ok(n) if n != 0 && n <= fragment.len() => {
                bytes = &bytes[n..];
                idle = 0;
            }
            Ok(_) => return Err(LinkEnd::Uncertain),
            Err(error) => {
                if let Some(end) = net1_end(error) {
                    return Err(end);
                }
                idle += 1;
                if idle >= limits.polls {
                    // Exhaustion ends the link. Only a previously accepted
                    // prefix makes the record's delivery uncertain.
                    return Err(if bytes.len() == total {
                        LinkEnd::Closed
                    } else {
                        LinkEnd::Uncertain
                    });
                }
                (limits.pause)();
            }
        }
    }
    Ok(())
}

/// Calls `write` with a buffer of at least `size` bytes, growing it once to
/// the size Rustls asks for, and appends what was written to `out`.
fn write_with(
    out: &mut Vec<u8>,
    mut size: usize,
    mut write: impl FnMut(&mut [u8]) -> Result<usize, Option<InsufficientSizeError>>,
) -> Result<(), LinkEnd> {
    for _ in 0..2 {
        let start = out.len();
        if start + size > MAX_OUTGOING {
            return Err(LinkEnd::Alert);
        }
        out.resize(start + size, 0);
        match write(&mut out[start..]) {
            Ok(n) => {
                out.truncate(start + n);
                return Ok(());
            }
            Err(Some(InsufficientSizeError { required_size })) if required_size > size => {
                out.truncate(start);
                size = required_size;
            }
            Err(_) => {
                out.truncate(start);
                break;
            }
        }
    }
    Err(LinkEnd::Alert)
}

impl<T: Transport> NetLink<T> {
    fn established(&mut self) -> Option<()> {
        for _ in 0..self.limits.polls {
            match self.session.borrow_mut().state(self.connection) {
                Ok(Net1State::Established) => return Some(()),
                Ok(Net1State::Connecting) => {}
                Err(error) if net1_end(error).is_none() => {}
                _ => return None,
            }
            (self.limits.pause)();
        }
        None
    }

    /// Appends one NET1 fragment; `false` when none is available yet.
    fn read_input(&mut self) -> Result<bool, LinkEnd> {
        if self.incoming.len() + DATA > MAX_INCOMING {
            return Err(LinkEnd::Alert);
        }
        let mut fragment = [0; DATA];
        let read = self
            .session
            .try_borrow_mut()
            .map_err(|_| LinkEnd::Closed)?
            .receive(self.connection, &mut fragment);
        match read {
            Ok(Read::Data(n)) => {
                self.incoming.extend_from_slice(&fragment[..n]);
                Ok(n != 0)
            }
            // Transport end without a TLS close_notify is a truncation.
            Ok(Read::End) => Err(LinkEnd::Closed),
            Err(error) => net1_end(error).map_or(Ok(false), Err),
        }
    }

    /// One `process_tls_records` state, handled completely.
    fn advance(&mut self, data: Option<&[u8]>) -> Result<Step, LinkEnd> {
        let UnbufferedStatus { mut discard, state } =
            self.tls.process_tls_records(&mut self.incoming);
        let step = match state.map_err(|error| {
            use rustls::CertificateError as Cert;
            self.handshake_refusal = match error {
                Error::InvalidCertificate(Cert::UnknownIssuer) => Refused::UnknownIssuer,
                Error::InvalidCertificate(
                    Cert::NotValidForName | Cert::NotValidForNameContext { .. },
                ) => Refused::WrongName,
                // The P3 verifier emits this only for an SPKI pin mismatch.
                Error::InvalidCertificate(Cert::ApplicationVerificationFailure) => {
                    Refused::WrongPin
                }
                _ => Refused::Handshake,
            };
            LinkEnd::Alert
        })? {
            ConnectionState::ReadTraffic(mut read) => {
                while let Some(record) = read.next_record() {
                    let record = record.map_err(|_| LinkEnd::Alert)?;
                    discard += record.discard;
                    if self.plain.len() + record.payload.len() > MAX_PLAIN {
                        return Err(LinkEnd::Alert);
                    }
                    self.plain.extend_from_slice(record.payload);
                }
                Step::Again
            }
            ConnectionState::EncodeTlsData(mut encode) => {
                write_with(&mut self.outgoing, 4096, |buf| {
                    encode.encode(buf).map_err(|error| match error {
                        EncodeError::InsufficientSize(size) => Some(size),
                        _ => None,
                    })
                })?;
                Step::Again
            }
            ConnectionState::TransmitTlsData(transmit) => {
                send_all(&self.session, self.connection, &self.outgoing, self.limits)?;
                self.outgoing.clear();
                transmit.done();
                Step::Again
            }
            ConnectionState::BlockedHandshake => Step::NeedInput,
            ConnectionState::WriteTraffic(mut write) => match data {
                None => Step::Idle,
                Some(plaintext) => {
                    let mut record = Vec::new();
                    write_with(&mut record, plaintext.len() + 64, |buf| {
                        write.encrypt(plaintext, buf).map_err(|error| match error {
                            EncryptError::InsufficientSize(size) => Some(size),
                            _ => None,
                        })
                    })?;
                    send_all(&self.session, self.connection, &record, self.limits)?;
                    Step::Sent
                }
            },
            ConnectionState::PeerClosed => {
                self.peer_closed = true;
                Step::Again
            }
            ConnectionState::Closed => return Err(LinkEnd::Closed),
            _ => return Err(LinkEnd::Alert),
        };
        // The state has released `incoming`; keep the incomplete suffix.
        self.incoming.drain(..discard);
        Ok(step)
    }

    fn handshake(&mut self) -> Result<(), LinkEnd> {
        for _ in 0..self.limits.polls {
            match self.advance(None)? {
                Step::Again => {}
                Step::Idle if !self.tls.is_handshaking() => return Ok(()),
                Step::Idle | Step::NeedInput => {
                    if !self.read_input()? {
                        (self.limits.pause)();
                    }
                }
                Step::Sent => return Err(LinkEnd::Alert),
            }
        }
        Err(LinkEnd::Closed)
    }
}

impl<T: Transport> Link for NetLink<T> {
    fn gate(&self, current: PeerPin) -> Result<(), Refusal> {
        self.gate.accept(&self.tls, current)
    }

    fn send(&mut self, plaintext: &[u8]) -> Result<usize, LinkEnd> {
        for _ in 0..self.limits.polls {
            match self.advance(Some(plaintext))? {
                Step::Sent => return Ok(plaintext.len()),
                Step::Again => {}
                Step::NeedInput | Step::Idle => return Err(LinkEnd::Alert),
            }
        }
        Err(LinkEnd::Closed)
    }

    /// `Data(0)` when no plaintext has arrived yet; never blocks the service.
    fn receive(&mut self, out: &mut [u8]) -> Result<Received, LinkEnd> {
        for _ in 0..self.limits.polls {
            if !self.plain.is_empty() {
                let n = out.len().min(self.plain.len());
                out[..n].copy_from_slice(&self.plain[..n]);
                let rest = self.plain.len() - n;
                self.plain.copy_within(n.., 0);
                self.plain[rest..].zeroize();
                self.plain.truncate(rest);
                return Ok(Received::Data(n));
            }
            if self.peer_closed {
                return Ok(Received::End);
            }
            match self.advance(None)? {
                Step::Again => {}
                Step::Idle | Step::NeedInput => {
                    if !self.read_input()? {
                        return Ok(Received::Data(0));
                    }
                }
                Step::Sent => return Err(LinkEnd::Alert),
            }
        }
        Ok(Received::Data(0))
    }

    /// Best effort: undelivered plaintext is dropped, then close_notify is sent.
    fn close_notify(&mut self) {
        for _ in 0..4 {
            let UnbufferedStatus { mut discard, state } =
                self.tls.process_tls_records(&mut self.incoming);
            match state {
                Ok(ConnectionState::ReadTraffic(mut read)) => {
                    while let Some(Ok(record)) = read.next_record() {
                        discard += record.discard;
                    }
                }
                Ok(ConnectionState::WriteTraffic(mut write)) => {
                    let mut alert = vec![0; 64];
                    if let Ok(n) = write.queue_close_notify(&mut alert) {
                        let _ = send_all(&self.session, self.connection, &alert[..n], self.limits);
                    }
                    return;
                }
                _ => return,
            }
            self.incoming.drain(..discard);
        }
    }
}

impl<T: Transport> Drop for NetLink<T> {
    fn drop(&mut self) {
        self.plain.zeroize();
        if let Ok(mut session) = self.session.try_borrow_mut() {
            let _ = session.close(self.connection);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use core::sync::atomic::{AtomicBool, Ordering};
    use rustls::pki_types::UnixTime;

    #[derive(Debug)]
    struct LosingClock(AtomicBool);

    impl TimeProvider for LosingClock {
        fn current_time(&self) -> Option<UnixTime> {
            self.0
                .swap(false, Ordering::Relaxed)
                .then(|| UnixTime::since_unix_epoch(core::time::Duration::from_secs(1)))
        }
    }

    #[test]
    fn lost_time_prevents_open_retry() {
        let limits = Limits {
            open_timeout_ticks: 1,
            polls: 2,
            pause: || {},
        };
        for status in [Net1Status::Again, Net1Status::Busy] {
            let clock = LosingClock(AtomicBool::new(true));
            let mut attempts = 0;
            let result = open_net1(limits, &clock, || {
                attempts += 1;
                Err(Net1Error::Service(status))
            });
            assert_eq!(result, Err(Refused::Time));
            assert_eq!(attempts, 1);
        }
    }

    #[test]
    fn lost_time_prevents_handshake_or_handoff() {
        let clock = LosingClock(AtomicBool::new(true));
        assert_eq!(timed_handshake(&clock, || Ok(())), Err(Refused::Time));
        assert_eq!(
            timed_handshake(&clock, || panic!("no handshake without time")),
            Err(Refused::Time)
        );
    }

    #[test]
    fn only_a_refusal_that_accepted_nothing_may_be_asked_again() {
        for status in [Net1Status::Again, Net1Status::Busy] {
            assert_eq!(net1_end(Net1Error::Service(status)), None);
        }
        assert_eq!(
            net1_end(Net1Error::Service(Net1Status::Access)),
            Some(LinkEnd::Revoked)
        );
        for error in [
            Net1Error::Uncertain,
            Net1Error::Service(Net1Status::Uncertain),
        ] {
            assert_eq!(net1_end(error), Some(LinkEnd::Uncertain));
        }
        for error in [
            Net1Error::Closed,
            Net1Error::Protocol,
            Net1Error::Service(Net1Status::Closed),
            Net1Error::Service(Net1Status::Stale),
            Net1Error::Service(Net1Status::Timeout),
        ] {
            assert_eq!(net1_end(error), Some(LinkEnd::Closed));
        }
    }

    #[test]
    fn refused_fragments_distinguish_zero_and_partial_delivery() {
        let limits = Limits {
            open_timeout_ticks: 1,
            polls: 2,
            pause: || {},
        };
        for status in [Net1Status::Again, Net1Status::Busy] {
            for prefix in [false, true] {
                let mut attempts = 0;
                let result = send_fragments(b"abc", limits, |part| {
                    attempts += 1;
                    if prefix && attempts == 1 {
                        assert_eq!(part, b"abc");
                        return Ok(1);
                    }
                    assert_eq!(part, if prefix { &b"bc"[..] } else { &b"abc"[..] });
                    Err(Net1Error::Service(status))
                });
                assert_eq!(attempts, if prefix { 3 } else { 2 });
                assert_eq!(
                    result,
                    Err(if prefix {
                        LinkEnd::Uncertain
                    } else {
                        LinkEnd::Closed
                    })
                );
            }
        }
    }

    #[test]
    fn write_with_grows_once_to_the_requested_size() {
        let mut out = vec![1];
        let mut calls = 0;
        write_with(&mut out, 4, |buf| {
            calls += 1;
            if buf.len() < 10 {
                return Err(Some(InsufficientSizeError { required_size: 10 }));
            }
            buf[..3].copy_from_slice(b"abc");
            Ok(3)
        })
        .unwrap();
        assert_eq!((calls, out.as_slice()), (2, &b"\x01abc"[..]));
        assert_eq!(write_with(&mut out, 4, |_| Err(None)), Err(LinkEnd::Alert));
        assert_eq!(out.as_slice(), b"\x01abc");
    }
}
