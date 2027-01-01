//! The driver process's half: descriptors and buffers.
use crate::{
    Error, Pool, BUFFER_BYTES, MAX_FRAME_BYTES, MIN_FRAME_BYTES, RECEIVE_ENTRIES, TRANSMIT_ENTRIES,
    TRANSMIT_RING,
};

/// Which ring tail to move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ring {
    /// Buffers for the card to fill.
    Receive,
    /// Frames for the card to send.
    Transmit,
}

/// The ring page, the transmit buffer and the kernel calls of the driver process.
pub trait Card {
    /// One 32-bit read of the ring page, in a single access, at a multiple of 4. Untrusted.
    fn load(&self, offset: usize) -> u32;
    /// One 32-bit write of the ring page, at a multiple of 4.
    fn store(&mut self, offset: usize, value: u32);
    /// Writes zero to bytes of the transmit buffer.
    fn clear(&mut self, bytes: core::ops::Range<usize>);
    /// Orders all earlier memory accesses before all later ones.
    fn barrier(&self);
    /// Asks the kernel to move a ring tail.
    fn tail(&mut self, ring: Ring, index: u32) -> Result<(), Error>;
}

// Command bits of a transmit descriptor (7.2.10.1.4): whole frame, add the checksum, report.
const COMMAND: u32 = (1 | 1 << 1 | 1 << 3) << 24;
/// Shortest frame on the wire without its checksum. Shorter ones are filled up with zeros here:
/// the card does that only from 17 bytes (TCTL).
const WIRE_BYTES: usize = 60;
/// Status bits of both descriptors: done, and for a received frame also its end.
const DONE: u32 = 1;
const END: u32 = 1 << 1;

/// A frame in the receive pages, for the kernel to copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    /// Buffer number.
    pub slot: u32,
    /// Bytes of the frame.
    pub length: usize,
}

/// Both rings of a card that the kernel has just started.
pub struct Rings<C> {
    card: C,
    pool: Pool,
    receive: u32,
    held: Option<Received>,
    transmit: u32,
    /// shortcut: one frame is under way at a time, as the client has one; use the other seven
    /// entries when a measurement asks for it.
    until: Option<u64>,
    dropped: u64,
    closed: Option<Error>,
}
impl<C: Card> Rings<C> {
    /// Fills the receive ring and gives all but one of its buffers to the card.
    pub fn start(card: C, pool: Pool) -> Result<Self, Error> {
        let mut rings = Self {
            card,
            pool: pool.checked()?,
            receive: 0,
            held: None,
            transmit: 0,
            until: None,
            dropped: 0,
            closed: None,
        };
        for entry in 0..TRANSMIT_ENTRIES {
            rings.describe(TRANSMIT_RING, entry, 0, 0);
        }
        for slot in 0..RECEIVE_ENTRIES {
            rings.describe_buffer(slot);
        }
        rings.card.barrier();
        // A tail equal to the head means an empty ring, so one entry stays ours.
        rings.card.tail(Ring::Receive, RECEIVE_ENTRIES - 1)?;
        Ok(rings)
    }

    /// The next frame, which stays the same one until [`Self::release`]. Frames that the card
    /// marks as bad are dropped and counted, at most one ring full in one call.
    pub fn received(&mut self) -> Result<Option<Received>, Error> {
        self.open()?;
        for _ in 0..RECEIVE_ENTRIES {
            if self.held.is_some() {
                break;
            }
            let slot = self.receive;
            let at = slot as usize * 16;
            let word = self.card.load(at + 12);
            if word & DONE == 0 {
                break;
            }
            // The length counts only with the status, so it is read after it.
            self.card.barrier();
            let length = (self.card.load(at + 8) & 0xffff) as usize;
            // Long frames are off, so each frame ends in its first buffer.
            if word & END == 0 || length > BUFFER_BYTES {
                return Err(self.close(Error::Protocol));
            }
            let errors = word >> 8 & 0xff;
            if errors == 0 && (MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&length) {
                self.held = Some(Received { slot, length });
            } else {
                self.dropped += 1;
                self.give_back(slot)?;
            }
        }
        Ok(self.held)
    }

    /// Gives the buffer of the frame from [`Self::received`] back to the card, after the copy.
    pub fn release(&mut self) -> Result<(), Error> {
        self.open()?;
        let frame = self.held.take().ok_or(Error::Invalid)?;
        self.give_back(frame.slot)
    }

    /// Sends the first `length` bytes of the transmit buffer. Until [`Self::sent`] is true that
    /// buffer belongs to the card. `now` and `timeout` are in the caller's own unit.
    pub fn send(&mut self, length: usize, now: u64, timeout: u64) -> Result<(), Error> {
        self.open()?;
        if self.until.is_some() {
            return Err(Error::Busy);
        }
        if !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&length) {
            return Err(Error::Range);
        }
        let until = now.checked_add(timeout).ok_or(Error::Range)?;
        if length < WIRE_BYTES {
            self.card.clear(length..WIRE_BYTES);
        }
        let word = COMMAND | length.max(WIRE_BYTES) as u32;
        self.describe(TRANSMIT_RING, self.transmit, self.pool.transmit, word);
        self.card.barrier();
        let next = (self.transmit + 1) % TRANSMIT_ENTRIES;
        if let Err(error) = self.card.tail(Ring::Transmit, next) {
            return Err(self.close(error));
        }
        self.until = Some(until);
        Ok(())
    }

    /// Whether the card has taken the frame of [`Self::send`]. That says nothing about the cable
    /// or the other side. A card that is too late is closed, because it may still read the buffer.
    pub fn sent(&mut self, now: u64) -> Result<bool, Error> {
        self.open()?;
        let until = self.until.ok_or(Error::Invalid)?;
        let at = TRANSMIT_RING + self.transmit as usize * 16;
        if self.card.load(at + 12) & DONE != 0 {
            self.card.barrier();
            self.transmit = (self.transmit + 1) % TRANSMIT_ENTRIES;
            self.until = None;
            Ok(true)
        } else if now >= until {
            Err(self.close(Error::Timeout))
        } else {
            Ok(false)
        }
    }

    /// Received frames that were dropped because the card marked them or their length is wrong.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    fn give_back(&mut self, slot: u32) -> Result<(), Error> {
        self.describe_buffer(slot);
        self.card.barrier();
        self.receive = (slot + 1) % RECEIVE_ENTRIES;
        // The entry just cleared becomes the one that stays ours, and the one before it goes.
        self.card
            .tail(Ring::Receive, slot)
            .map_err(|error| self.close(error))
    }
    fn describe_buffer(&mut self, slot: u32) {
        let address = self.pool.receive + u64::from(slot) * BUFFER_BYTES as u64;
        self.describe(0, slot, address, 0);
    }
    /// Writes a whole descriptor, its status as zero.
    fn describe(&mut self, ring: usize, entry: u32, address: u64, word: u32) {
        let at = ring + entry as usize * 16;
        for (i, value) in [address as u32, (address >> 32) as u32, word, 0]
            .into_iter()
            .enumerate()
        {
            self.card.store(at + i * 4, value);
        }
    }
    fn open(&self) -> Result<(), Error> {
        self.closed.map_or(Ok(()), Err)
    }
    fn close(&mut self, error: Error) -> Error {
        self.closed = Some(error);
        error
    }
}
