//! One key, from the moment that it is found until it leaves.

use crate::ask::{Ask, MAX};
use crate::wire::{self, Fault, Frame, State, View};
use ctap_core::hid::{self, Channel, Progress, Receiver, PACKET};
use ctap_core::message::{self, Info};

/// The clock has 100 ticks in a second. A key that works or waits says so ten times in a second.
pub const SILENCE: u64 = 200;
/// The longest question, with the touch. After it the question is cancelled.
pub const TOUCH: u64 = 2000;
/// A touch that an earlier process asked for can keep a key busy for half a minute.
pub const OPENING: u64 = 4000;
/// The key works for another channel (CTAP 2.3, 11.2.9.1.6).
const CHANNEL_BUSY: u8 = 0x06;

/// The key left. Kernel numbers never return.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gone;

/// What the kernel offers this process.
pub trait Port {
    /// Claims the first key with a number above `after`.
    fn open(&mut self, after: u64) -> Option<u64>;
    /// False while the last packet is still under way.
    fn send(&mut self, key: u64, packet: &[u8; PACKET]) -> Result<bool, Gone>;
    fn receive(&mut self, key: u64) -> Result<Option<[u8; PACKET]>, Gone>;
}

/// This process ends, and a new one looks for a key with a number above `after`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct End {
    pub after: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    Empty,
    Opening([u8; 8]),
    Info(Channel),
    Ready(Channel),
    Working(Channel),
    Done(Channel),
    Refused(Channel, u8),
    Broken(Fault),
}

/// One message to the key and its answer.
struct Exchange {
    /// Packets that the kernel took.
    sent: usize,
    whole: bool,
    receiver: Receiver,
    started: u64,
    /// When the key last did something that belongs to this exchange.
    heard: u64,
    touch: bool,
    cancel: bool,
    cancelled: bool,
}

impl Exchange {
    fn new(receiver: Receiver, now: u64) -> Self {
        Self {
            sent: 0,
            whole: false,
            receiver,
            started: now,
            heard: now,
            touch: false,
            cancel: false,
            cancelled: false,
        }
    }
}

pub struct Service {
    after: u64,
    /// For the next opening. Each has its own, one higher than the last.
    nonce: Option<u64>,
    key: u64,
    stage: Stage,
    info: Info,
    found: u64,
    exchange: Exchange,
    question: [u8; MAX],
    /// Bytes of the question that came, and its whole length.
    part: (usize, usize),
    result: [u8; MAX],
    total: usize,
    next: bool,
}

fn fault(error: hid::Error) -> Fault {
    match error {
        hid::Error::NoCbor => Fault::Old,
        _ => Fault::Nonsense,
    }
}

impl Service {
    /// Looks only at keys with a number above `after`.
    pub fn new(after: u64) -> Self {
        Self {
            after,
            nonce: None,
            key: 0,
            stage: Stage::Empty,
            info: Info::default(),
            found: 0,
            exchange: Exchange::new(Receiver::opening(), 0),
            question: [0; MAX],
            part: (0, 0),
            result: [0; MAX],
            total: 0,
            next: false,
        }
    }

    /// Moves at most one packet each way. Call it once in each tick.
    pub fn step(&mut self, now: u64, port: &mut impl Port) -> Result<(), End> {
        if self.next {
            return Err(End { after: self.key });
        }
        self.advance(now, port).map_err(|Gone| End { after: 0 })
    }

    fn advance(&mut self, now: u64, port: &mut impl Port) -> Result<(), Gone> {
        if self.stage == Stage::Empty {
            let Some(nonce) = self.nonce else {
                return Ok(());
            };
            if let Some(key) = port.open(self.after) {
                self.key = key;
                self.found = now;
                self.open(nonce, now);
            }
            return Ok(());
        }
        // Also when nothing was asked: this is how a key that left is noticed.
        let packet = port.receive(self.key)?;
        if !self.busy() {
            return Ok(());
        }
        if let Some(packet) = packet {
            if let Err(error) = self.packet(&packet, now) {
                self.stage = Stage::Broken(error);
            }
            if !self.busy() {
                return Ok(());
            }
        }
        self.send(now, port)?;
        if now.saturating_sub(self.exchange.heard) > SILENCE {
            self.stage = Stage::Broken(Fault::Silent);
        } else if now.saturating_sub(self.exchange.started) > TOUCH {
            self.exchange.cancel = true;
            if now - self.exchange.started > TOUCH + SILENCE {
                self.stage = Stage::Broken(Fault::Silent);
            }
        }
        Ok(())
    }

    fn busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Opening(_) | Stage::Info(_) | Stage::Working(_)
        )
    }

    fn open(&mut self, nonce: u64, now: u64) {
        self.nonce = Some(nonce.wrapping_add(1));
        self.stage = Stage::Opening(nonce.to_le_bytes());
        self.exchange = Exchange::new(Receiver::opening(), now);
    }

    fn packet(&mut self, packet: &[u8; PACKET], now: u64) -> Result<(), Fault> {
        let exchange = &mut self.exchange;
        match exchange.receiver.push(packet) {
            Ok(Progress::Other) => return Ok(()),
            Ok(Progress::More | Progress::Processing) => exchange.touch = false,
            Ok(Progress::Touch) => exchange.touch = true,
            // An answer to an earlier process can come before this one asked anything.
            Ok(Progress::Complete) if exchange.whole || matches!(self.stage, Stage::Opening(_)) => {
                return self.complete(now)
            }
            Ok(Progress::Complete) => return Err(Fault::Nonsense),
            Err(hid::Error::Key(CHANNEL_BUSY))
                if matches!(self.stage, Stage::Opening(_) | Stage::Info(_))
                    && now.saturating_sub(self.found) < OPENING =>
            {
                let nonce = self.nonce.ok_or(Fault::Silent)?;
                self.open(nonce, now);
                return Ok(());
            }
            Err(error) => return Err(fault(error)),
        }
        exchange.heard = now;
        Ok(())
    }

    /// The next packet for the key, and whether it is the last of its message.
    fn outgoing(&self) -> Result<Option<([u8; PACKET], bool)>, Fault> {
        let nth = self.exchange.sent;
        let pick = |packets: Result<hid::Packets<'_>, hid::Error>| {
            let mut packets = packets.map_err(fault)?.skip(nth);
            Ok(packets
                .next()
                .map(|packet| (packet, packets.next().is_none())))
        };
        match self.stage {
            Stage::Working(channel) if self.exchange.whole => {
                if self.exchange.cancel && !self.exchange.cancelled {
                    let packet = hid::cancel(channel).map_err(fault)?.next();
                    return Ok(packet.map(|packet| (packet, true)));
                }
                Ok(None)
            }
            _ if self.exchange.whole => Ok(None),
            Stage::Opening(nonce) => pick(hid::open(&nonce)),
            Stage::Info(channel) => {
                let request = message::get_info().map_err(|_| Fault::Nonsense)?;
                pick(hid::request(channel, request.as_bytes()))
            }
            Stage::Working(channel) => {
                let ask = Ask::read(&self.question[..self.part.1]).ok_or(Fault::Nonsense)?;
                let request = ask.command(&self.info).map_err(|_| Fault::Nonsense)?;
                pick(hid::request(channel, request.as_bytes()))
            }
            _ => Ok(None),
        }
    }

    fn send(&mut self, now: u64, port: &mut impl Port) -> Result<(), Gone> {
        match self.outgoing() {
            Err(error) => self.stage = Stage::Broken(error),
            Ok(Some((packet, last))) if port.send(self.key, &packet)? => {
                let exchange = &mut self.exchange;
                exchange.heard = now;
                exchange.sent += 1;
                exchange.cancelled = exchange.whole;
                exchange.whole = last;
            }
            Ok(_) => {}
        }
        Ok(())
    }

    fn complete(&mut self, now: u64) -> Result<(), Fault> {
        let receiver = &self.exchange.receiver;
        match self.stage {
            Stage::Opening(nonce) => match receiver.channel(&nonce).map_err(fault)? {
                Some(channel) => {
                    self.stage = Stage::Info(channel);
                    self.exchange = Exchange::new(Receiver::answer(channel), now);
                }
                // The answer to an earlier process.
                None => self.exchange.receiver = Receiver::opening(),
            },
            Stage::Info(channel) => {
                let answer = receiver.message().ok_or(Fault::Nonsense)?;
                self.info = Info::read(answer).map_err(|_| Fault::Nonsense)?;
                self.stage = Stage::Ready(channel);
            }
            Stage::Working(channel) => {
                let answer = receiver.message().ok_or(Fault::Nonsense)?;
                let ask = Ask::read(&self.question[..self.part.1]).ok_or(Fault::Nonsense)?;
                self.stage = match ask.answer(answer) {
                    Ok(answer) => {
                        self.total = answer.write(&mut self.result).ok_or(Fault::Nonsense)?;
                        Stage::Done(channel)
                    }
                    Err(message::Error::Status(code)) => Stage::Refused(channel, code),
                    Err(_) => return Err(Fault::Nonsense),
                };
            }
            _ => {}
        }
        Ok(())
    }

    fn view(&self) -> View {
        let (state, code) = match self.stage {
            Stage::Empty => (State::Empty, 0),
            Stage::Opening(_) | Stage::Info(_) => (State::Opening, 0),
            Stage::Ready(_) => (State::Ready, 0),
            Stage::Working(_) if self.exchange.touch => (State::Touch, 0),
            Stage::Working(_) => (State::Working, 0),
            Stage::Done(_) => (State::Done, 0),
            Stage::Refused(_, code) => (State::Refused, code),
            Stage::Broken(fault) => (State::Broken, fault as u8),
        };
        View {
            state,
            code,
            key: self.key,
            info: self.info,
            total: if state == State::Done { self.total } else { 0 },
        }
    }

    /// Answers one message of sign-in. Nothing for a message that is not of this version.
    pub fn handle(&mut self, frame: &Frame, now: u64) -> Option<Frame> {
        let message = wire::read(frame)?;
        let reply = |status, parts: &[&[u8]]| {
            wire::write(message.op | wire::REPLY, message.request, status, parts)
        };
        if message.status != 0 {
            return reply(wire::INVALID, &[]);
        }
        if message.op == wire::POLL {
            let view = self.view();
            let result = &self.result[..view.total];
            let page = <[u8; 2]>::try_from(message.body)
                .ok()
                .and_then(|offset| result.get(usize::from(u16::from_le_bytes(offset))..));
            return match page {
                Some(rest) => {
                    let page = &rest[..rest.len().min(wire::PAGE)];
                    reply(wire::OK, &[&view.write(), page])
                }
                None => reply(wire::INVALID, &[]),
            };
        }
        if message.op == wire::SEED {
            let status = match <[u8; 8]>::try_from(message.body) {
                Ok(_) if self.nonce.is_some() => wire::BUSY,
                Ok(seed) => {
                    self.nonce = Some(u64::from_le_bytes(seed));
                    wire::OK
                }
                Err(_) => wire::INVALID,
            };
            return reply(status, &[]);
        }
        let status = match message.body.split_first_chunk::<8>() {
            // A question for a key that left never goes to another one.
            Some((key, _)) if u64::from_le_bytes(*key) != self.key || self.key == 0 => {
                wire::UNAVAILABLE
            }
            Some((_, rest)) => match message.op {
                wire::PUT => self.put(rest, now),
                wire::CANCEL if rest.is_empty() => {
                    if let Stage::Working(_) = self.stage {
                        self.exchange.cancel = true;
                    }
                    wire::OK
                }
                wire::NEXT if rest.is_empty() => {
                    if let Stage::Working(_) = self.stage {
                        wire::BUSY
                    } else {
                        self.next = true;
                        wire::OK
                    }
                }
                _ => wire::INVALID,
            },
            None => wire::INVALID,
        };
        reply(status, &[])
    }

    fn put(&mut self, body: &[u8], now: u64) -> i32 {
        let channel = match self.stage {
            Stage::Working(_) => return wire::BUSY,
            Stage::Ready(channel) | Stage::Done(channel) | Stage::Refused(channel, _) => channel,
            _ => return wire::UNAVAILABLE,
        };
        let Some((head, bytes)) = body.split_first_chunk::<4>() else {
            return wire::INVALID;
        };
        let offset = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let total = usize::from(u16::from_le_bytes([head[2], head[3]]));
        if offset == 0 {
            self.part = (0, total);
            self.stage = Stage::Ready(channel);
        }
        let end = offset + bytes.len();
        if bytes.is_empty() || total > MAX || end > total || self.part != (offset, total) {
            self.part = (0, 0);
            return wire::INVALID;
        }
        self.question[offset..end].copy_from_slice(bytes);
        self.part.0 = end;
        if end < total {
            return wire::OK;
        }
        let ask = Ask::read(&self.question[..total]);
        if !matches!(ask.map(|ask| ask.command(&self.info)), Some(Ok(_))) {
            self.part = (0, 0);
            return wire::INVALID;
        }
        self.exchange = Exchange::new(Receiver::answer(channel), now);
        self.stage = Stage::Working(channel);
        wire::OK
    }
}
