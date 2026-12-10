//! TLS1 consumer service state machine (docs/implementation/N03-NATIVE-TRANSPORT.md).
//!
//! Host slice: the machine is generic over the authenticated link, so host
//! tests drive every refusal row; the native binding later supplies Rustls over
//! one NET1 session. A token value grants nothing: every use is checked against
//! the kernel-authenticated owner, the service epoch and a per-open sequence.
//! Client role only; `accept` waits for a NET1 inbound listen.

use crate::profile::{p3::PeerPin, Refusal};
use alloc::vec::Vec;
use core::num::NonZeroU64;

/// One TLS1 message, as NET1.
pub const SIZE: usize = 256;
pub const HEADER: usize = 32;
pub const MAX_PLAINTEXT: usize = SIZE - HEADER;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Malformed = 1,
    Unregistered = 2,
    InvalidToken = 3,
    Busy = 4,
    Refused = 5,
    Revoked = 6,
    Reauthenticate = 7,
    Closed = 8,
    Uncertain = 9,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Token {
    epoch: u64,
    id: u64,
}

impl Token {
    pub const fn from_parts(epoch: u64, id: u64) -> Self {
        Self { epoch, id }
    }
    pub const fn epoch(self) -> u64 {
        self.epoch
    }
    pub const fn id(self) -> u64 {
        self.id
    }
}

/// Operation codes: Open 1, Send 2, Receive 3, State 4, Close 5.
/// Request layout (little-endian): op, 7 zero bytes, u64 peer record (Open)
/// or token epoch, u64 token id (zero for Open), u16 length, 6 zero bytes,
/// then exactly `length` plaintext bytes for Send. Receive carries its
/// maximum in `length`; every other operation carries none.
#[derive(Debug, Eq, PartialEq)]
pub enum Request<'a> {
    Open { record: NonZeroU64 },
    Send { token: Token, data: &'a [u8] },
    Receive { token: Token, max: usize },
    State { token: Token },
    Close { token: Token },
}

impl<'a> Request<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self, Status> {
        if bytes.len() < HEADER
            || bytes.len() > SIZE
            || bytes[1..8]
                .iter()
                .chain(&bytes[26..HEADER])
                .any(|&b| b != 0)
        {
            return Err(Status::Malformed);
        }
        let word = |at: usize| {
            let mut raw = [0; 8];
            raw.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(raw)
        };
        let (first, id) = (word(8), word(16));
        let len = usize::from(u16::from_le_bytes([bytes[24], bytes[25]]));
        let rest = &bytes[HEADER..];
        let token = Token { epoch: first, id };
        let bare = len == 0 && rest.is_empty();
        match bytes[0] {
            1 if bare && id == 0 => NonZeroU64::new(first)
                .map(|record| Self::Open { record })
                .ok_or(Status::Malformed),
            2 if len != 0 && rest.len() == len => Ok(Self::Send { token, data: rest }),
            3 if rest.is_empty() && (1..=MAX_PLAINTEXT).contains(&len) => {
                Ok(Self::Receive { token, max: len })
            }
            4 if bare => Ok(Self::State { token }),
            5 if bare => Ok(Self::Close { token }),
            _ => Err(Status::Malformed),
        }
    }
}

/// The latest authorised record for one peer, from trusted policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Authorised {
    pub role: u8,
    pub pin: PeerPin,
}

/// Names the remote peer; never the local ingress principal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Principal {
    pub peer_record: NonZeroU64,
    pub role: u8,
    pub generation: NonZeroU64,
    pub leaf_spki_sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnState {
    Open,
    Closed,
    Reauthenticate,
}

/// Terminal outcomes of the underlying TLS-over-NET1 link.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkEnd {
    Alert,
    Closed,
    Revoked,
    Uncertain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Received {
    Data(usize),
    End,
}

/// One completed TLS 1.3 connection over one NET1 connection.
pub trait Link {
    /// `PeerGate::accept` against `current` on the connection state.
    fn gate(&self, current: PeerPin) -> Result<(), Refusal>;
    fn send(&mut self, plaintext: &[u8]) -> Result<usize, LinkEnd>;
    fn receive(&mut self, out: &mut [u8]) -> Result<Received, LinkEnd>;
    fn close_notify(&mut self);
}

pub trait Connector {
    type Link: Link;
    /// A full handshake, never resumed. `None` for any handshake, RANDOM,
    /// time, NET1 grant or resolver (`keys_match`) refusal.
    fn connect(&mut self, record: NonZeroU64, peer: &Authorised) -> Option<Self::Link>;
}

pub trait Policy {
    /// `None` when the record is revoked or unknown.
    fn current(&self, record: NonZeroU64) -> Option<Authorised>;
}

struct Slot<L> {
    owner: u64,
    sequence: u32,
    record: NonZeroU64,
    pin: PeerPin,
    link: Option<L>,
    state: ConnState,
}

impl<L> Slot<L> {
    fn end(&mut self, status: Status) -> Status {
        self.link = None;
        self.state = if status == Status::Reauthenticate {
            ConnState::Reauthenticate
        } else {
            ConnState::Closed
        };
        status
    }
}

fn link_status(end: LinkEnd) -> Status {
    match end {
        LinkEnd::Alert => Status::Refused,
        LinkEnd::Closed => Status::Closed,
        LinkEnd::Revoked => Status::Revoked,
        LinkEnd::Uncertain => Status::Uncertain,
    }
}

/// One instance per service epoch: a cold restart builds a new `Service` with
/// a new epoch, so no earlier token or TLS state survives it.
pub struct Service<C: Connector, P> {
    epoch: NonZeroU64,
    owners: Vec<u64>,
    slots: Vec<Option<Slot<C::Link>>>,
    sequence: u32,
    connector: C,
    policy: P,
}

impl<C: Connector, P: Policy> Service<C, P> {
    pub fn new(
        epoch: NonZeroU64,
        owners: &[u64],
        capacity: usize,
        connector: C,
        policy: P,
    ) -> Self {
        let mut slots = Vec::new();
        slots.resize_with(capacity, || None);
        Self {
            epoch,
            owners: owners.to_vec(),
            slots,
            sequence: 0,
            connector,
            policy,
        }
    }

    /// Admits a new consumer instance. Only the supervisor that started it
    /// calls this; owner words are per-instance, so a restart registers anew.
    /// An identity that is still registered is refused, so a reused identity
    /// can never inherit live tokens.
    pub fn register(&mut self, owner: u64) -> Result<(), Status> {
        if owner == 0 {
            return Err(Status::Unregistered);
        }
        if self.owners.contains(&owner) {
            return Err(Status::Refused);
        }
        self.owners.push(owner);
        Ok(())
    }

    /// The supervisor's exit notice for one instance: sends `close_notify` on
    /// its open links and retires every token it held before any successor
    /// instance is served.
    pub fn unregister(&mut self, owner: u64) {
        self.owners.retain(|&o| o != owner);
        for entry in &mut self.slots {
            if entry.as_ref().is_some_and(|slot| slot.owner == owner) {
                if let Some(link) = entry.as_mut().and_then(|slot| slot.link.as_mut()) {
                    link.close_notify();
                }
                *entry = None;
            }
        }
    }

    fn registered(&self, owner: u64) -> Result<(), Status> {
        if owner != 0 && self.owners.contains(&owner) {
            Ok(())
        } else {
            Err(Status::Unregistered)
        }
    }

    fn slot(&mut self, owner: u64, token: Token) -> Result<&mut Slot<C::Link>, Status> {
        self.registered(owner)?;
        if token.epoch != self.epoch.get() {
            return Err(Status::InvalidToken);
        }
        let index = usize::try_from(token.id >> 32).map_err(|_| Status::InvalidToken)?;
        self.slots
            .get_mut(index)
            .and_then(Option::as_mut)
            .filter(|slot| {
                slot.owner == owner && u64::from(slot.sequence) == token.id & 0xffff_ffff
            })
            .ok_or(Status::InvalidToken)
    }

    /// The token's slot after the peer gate passed against the latest record.
    fn live(&mut self, owner: u64, token: Token) -> Result<&mut Slot<C::Link>, Status> {
        let record = self.slot(owner, token)?.record;
        let current = self.policy.current(record);
        let slot = self.slot(owner, token)?;
        match slot.state {
            ConnState::Open => {}
            ConnState::Closed => return Err(Status::Closed),
            ConnState::Reauthenticate => return Err(Status::Reauthenticate),
        }
        let refused = match (current, slot.link.as_ref()) {
            (None, _) => Some(Status::Revoked),
            (Some(peer), _) if peer.pin != slot.pin => Some(Status::Reauthenticate),
            (Some(peer), Some(link)) => link.gate(peer.pin).err().map(|_| Status::Refused),
            (Some(_), None) => Some(Status::Closed),
        };
        match refused {
            Some(status) => Err(slot.end(status)),
            None => Ok(slot),
        }
    }

    /// The sequence is never reused within an epoch: after `u32::MAX` opens
    /// every further `open` is `Busy` until a cold restart starts a new epoch.
    pub fn open(&mut self, owner: u64, record: NonZeroU64) -> Result<(Token, Principal), Status> {
        self.registered(owner)?;
        let peer = self.policy.current(record).ok_or(Status::Revoked)?;
        let index = self
            .slots
            .iter()
            .position(Option::is_none)
            .ok_or(Status::Busy)?;
        let sequence = self.sequence.checked_add(1).ok_or(Status::Busy)?;
        let link = self
            .connector
            .connect(record, &peer)
            .ok_or(Status::Refused)?;
        // The record may change during the handshake: gate on the current
        // policy, as `live` does. A refusal drops the link; nothing was
        // written or read on it.
        match self.policy.current(record) {
            None => return Err(Status::Revoked),
            Some(now) if now != peer => return Err(Status::Reauthenticate),
            Some(_) => {}
        }
        link.gate(peer.pin).map_err(|_| Status::Refused)?;
        self.sequence = sequence;
        self.slots[index] = Some(Slot {
            owner,
            sequence,
            record,
            pin: peer.pin,
            link: Some(link),
            state: ConnState::Open,
        });
        let token = Token {
            epoch: self.epoch.get(),
            id: (index as u64) << 32 | u64::from(sequence),
        };
        let principal = Principal {
            peer_record: record,
            role: peer.role,
            generation: peer.pin.generation(),
            leaf_spki_sha256: peer.pin.sha256(),
        };
        Ok((token, principal))
    }

    pub fn send(&mut self, owner: u64, token: Token, plaintext: &[u8]) -> Result<usize, Status> {
        self.registered(owner)?;
        if plaintext.is_empty() || plaintext.len() > MAX_PLAINTEXT {
            return Err(Status::Malformed);
        }
        let slot = self.live(owner, token)?;
        let link = slot.link.as_mut().ok_or(Status::Closed)?;
        match link.send(plaintext) {
            // A link that reports no progress or more than it was given is broken.
            Ok(sent) if sent == 0 || sent > plaintext.len() => Err(slot.end(Status::Refused)),
            Ok(sent) => Ok(sent),
            Err(end) => Err(slot.end(link_status(end))),
        }
    }

    pub fn receive(
        &mut self,
        owner: u64,
        token: Token,
        out: &mut [u8],
    ) -> Result<Received, Status> {
        self.registered(owner)?;
        if out.is_empty() {
            return Err(Status::Malformed);
        }
        let bound = out.len().min(MAX_PLAINTEXT);
        let slot = self.live(owner, token)?;
        let link = slot.link.as_mut().ok_or(Status::Closed)?;
        match link.receive(&mut out[..bound]) {
            Ok(Received::End) => {
                slot.end(Status::Closed);
                Ok(Received::End)
            }
            // A link that reports more than the bound it was given is broken.
            Ok(Received::Data(n)) if n > bound => Err(slot.end(Status::Refused)),
            Ok(data) => Ok(data),
            Err(end) => Err(slot.end(link_status(end))),
        }
    }

    pub fn state(&mut self, owner: u64, token: Token) -> Result<ConnState, Status> {
        self.slot(owner, token).map(|slot| slot.state)
    }

    /// Sends `close_notify` when the connection is still open; retires the token.
    pub fn close(&mut self, owner: u64, token: Token) -> Result<(), Status> {
        let slot = self.slot(owner, token)?;
        if let Some(link) = slot.link.as_mut() {
            link.close_notify();
        }
        let index = (token.id >> 32) as usize;
        self.slots[index] = None;
        Ok(())
    }
}
