//! CTAPHID packets (CTAP 2.3, section 11.2) of 64 bytes.

pub const PACKET: usize = 64;
/// The protocol allows 7,609 bytes. No answer that sign-in needs comes near this limit.
pub const MAX_RECEIVE: usize = 2048;
/// What every key accepts (section 8). A larger message needs `maxMsgSize`, which nothing here uses.
pub const MAX_SEND: usize = 1024;

const BROADCAST: u32 = 0xffff_ffff;
const FIRST: usize = PACKET - 7;
const NEXT: usize = PACKET - 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Command {
    Init = 0x06,
    Cbor = 0x10,
    Cancel = 0x11,
}

const KEEPALIVE: u8 = 0x3b;
const ERROR: u8 = 0x3f;

/// A channel that the key gave to this computer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel(u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The message is longer than the limit of this side.
    TooLong,
    /// A packet out of order, or a new message inside another one.
    Sequence,
    /// An answer to something that was not asked.
    Command,
    /// A control message of the wrong form.
    Malformed,
    /// The key reports an error of the transport.
    Key(u8),
    /// The key speaks only the older protocol.
    NoCbor,
}

/// The packets of one message.
pub struct Packets<'a> {
    channel: u32,
    command: u8,
    payload: &'a [u8],
    sent: usize,
    next: Option<u8>,
    done: bool,
}

impl Iterator for Packets<'_> {
    type Item = [u8; PACKET];

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let mut packet = [0; PACKET];
        packet[..4].copy_from_slice(&self.channel.to_be_bytes());
        let (start, room, sequence) = match self.next {
            None => {
                packet[4] = 0x80 | self.command;
                packet[5..7].copy_from_slice(&(self.payload.len() as u16).to_be_bytes());
                (7, FIRST, 0)
            }
            Some(sequence) => {
                packet[4] = sequence;
                (5, NEXT, sequence + 1)
            }
        };
        let rest = &self.payload[self.sent..];
        let length = rest.len().min(room);
        packet[start..start + length].copy_from_slice(&rest[..length]);
        self.sent += length;
        self.next = Some(sequence);
        self.done = self.sent == self.payload.len();
        Some(packet)
    }
}

fn packets(channel: u32, command: Command, payload: &[u8]) -> Result<Packets<'_>, Error> {
    if payload.len() > MAX_SEND {
        return Err(Error::TooLong);
    }
    Ok(Packets {
        channel,
        command: command as u8,
        payload,
        sent: 0,
        next: None,
        done: false,
    })
}

/// A CTAP2 command for the key.
pub fn request(channel: Channel, payload: &[u8]) -> Result<Packets<'_>, Error> {
    packets(channel.0, Command::Cbor, payload)
}

/// Ends the command that waits for a touch. The key answers the command, not this packet.
pub fn cancel(channel: Channel) -> Result<Packets<'static>, Error> {
    packets(channel.0, Command::Cancel, &[])
}

/// Asks for a channel. `nonce` is new for each question.
pub fn open(nonce: &[u8; 8]) -> Result<Packets<'_>, Error> {
    packets(BROADCAST, Command::Init, nonce)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Progress {
    /// A packet for another channel. It changes nothing.
    Other,
    /// The message is not complete yet.
    More,
    /// The key is busy.
    Processing,
    /// The key waits for a touch.
    Touch,
    /// The message is complete; [`Receiver::message`] has it.
    Complete,
}

/// Puts the answer to one question together. A new question needs a new receiver.
///
/// It never ends by itself: the caller counts the time.
pub struct Receiver {
    channel: u32,
    command: Command,
    buffer: [u8; MAX_RECEIVE],
    length: usize,
    received: usize,
    /// The next sequence number. `None` until the first packet came.
    next: Option<u8>,
    failed: Option<Error>,
}

impl Receiver {
    fn new(channel: u32, command: Command) -> Self {
        Self {
            channel,
            command,
            buffer: [0; MAX_RECEIVE],
            length: 0,
            received: 0,
            next: None,
            failed: None,
        }
    }

    /// For the answer to [`request`].
    pub fn answer(channel: Channel) -> Self {
        Self::new(channel.0, Command::Cbor)
    }

    /// For the answer to [`open`].
    pub fn opening() -> Self {
        Self::new(BROADCAST, Command::Init)
    }

    /// After an error the message is lost: every later packet gives the same error.
    pub fn push(&mut self, packet: &[u8; PACKET]) -> Result<Progress, Error> {
        if let Some(error) = self.failed {
            return Err(error);
        }
        self.take(packet)
            .inspect_err(|error| self.failed = Some(*error))
    }

    fn take(&mut self, packet: &[u8; PACKET]) -> Result<Progress, Error> {
        if packet[..4] != self.channel.to_be_bytes() {
            return Ok(Progress::Other);
        }
        let data = if packet[4] & 0x80 != 0 {
            let command = packet[4] & 0x7f;
            let length = usize::from(u16::from_be_bytes([packet[5], packet[6]]));
            // First: a key may end a message halfway with the reason.
            if command == ERROR && length == 1 {
                return Err(Error::Key(packet[7]));
            }
            if self.next.is_some() {
                return Err(Error::Sequence);
            }
            match command {
                KEEPALIVE if self.command == Command::Cbor => {
                    return match (length, packet[7]) {
                        (1, 1) => Ok(Progress::Processing),
                        (1, 2) => Ok(Progress::Touch),
                        _ => Err(Error::Malformed),
                    };
                }
                _ if command != self.command as u8 => return Err(Error::Command),
                _ if length > MAX_RECEIVE => return Err(Error::TooLong),
                _ => {}
            }
            self.length = length;
            self.next = Some(0);
            &packet[7..]
        } else {
            match self.next {
                // Left over from an earlier message: "will be ignored" (11.2.5.4).
                None => return Ok(Progress::Other),
                Some(sequence) if sequence == packet[4] && self.received < self.length => {
                    self.next = Some(sequence + 1);
                }
                _ => return Err(Error::Sequence),
            }
            &packet[5..]
        };
        let end = self.length.min(self.received + data.len());
        self.buffer[self.received..end].copy_from_slice(&data[..end - self.received]);
        self.received = end;
        Ok(if end == self.length {
            Progress::Complete
        } else {
            Progress::More
        })
    }

    /// The complete message.
    pub fn message(&self) -> Option<&[u8]> {
        (self.failed.is_none() && self.next.is_some() && self.received == self.length)
            .then(|| &self.buffer[..self.length])
    }

    /// The channel in the answer to [`open`]. Nothing when the answer is for another nonce.
    pub fn channel(&self, nonce: &[u8; 8]) -> Result<Option<Channel>, Error> {
        let message = match self.message() {
            Some(message) if self.command == Command::Init => message,
            _ => return Err(Error::Command),
        };
        // A later version may add fields at the end.
        let message: &[u8; 17] = message.first_chunk().ok_or(Error::Malformed)?;
        if &message[..8] != nonce {
            return Ok(None);
        }
        let channel = u32::from_be_bytes([message[8], message[9], message[10], message[11]]);
        if channel == 0 || channel == BROADCAST {
            return Err(Error::Malformed);
        }
        if message[16] & 0x04 == 0 {
            return Err(Error::NoCbor);
        }
        Ok(Some(Channel(channel)))
    }
}
