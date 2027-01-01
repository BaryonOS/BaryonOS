//! Descriptors and frames.
use crate::control::{State, RDT, TDT};
use crate::{
    Card, Error, Hardware, BUFFER_BYTES, MAX_FRAME_BYTES, MIN_FRAME_BYTES, RECEIVE_ENTRIES,
    TRANSMIT_ENTRIES, TRANSMIT_RING,
};
use core::ops::Range;

// Command bits of a transmit descriptor (7.2.10.1.4): whole frame, add the checksum, report.
const COMMAND: u32 = (1 | 1 << 1 | 1 << 3) << 24;
/// Shortest frame on the wire without its checksum. Shorter ones are filled up with zeros here:
/// the card does that only from 17 bytes (TCTL).
const WIRE_BYTES: usize = 60;
/// Status bits of both descriptors: done, and for a received frame also its end.
const DONE: u32 = 1;
const END: u32 = 1 << 1;

impl<H: Hardware> Card<H> {
    /// Where the next frame lies in the receive pages. It stays the same one until
    /// [`Self::release`]. Each call looks at one descriptor: a frame that the card marks as bad is
    /// dropped and counted, and the answer is then `None` as well. The link is not looked at:
    /// after a short loss this can be a frame of another network until [`Self::link`] is called.
    pub fn received(&mut self) -> Result<Option<Range<usize>>, Error> {
        self.running()?;
        if self.held.is_none() {
            let at = self.receive as usize * 16;
            let word = self.hardware.load(at + 12);
            if word & DONE == 0 {
                return Ok(None);
            }
            // The length counts only with the status, so it is read after it.
            self.hardware.barrier();
            let length = (self.hardware.load(at + 8) & 0xffff) as usize;
            // Long frames are off, so each frame ends in its first buffer.
            if word & END == 0 || length > BUFFER_BYTES {
                return Err(self.stop(Error::Protocol));
            }
            let errors = word >> 8 & 0xff;
            if errors != 0 || !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&length) {
                self.dropped = self.dropped.saturating_add(1);
                self.give_back();
                return Ok(None);
            }
            self.held = Some(length);
        }
        let start = self.receive as usize * BUFFER_BYTES;
        Ok(self.held.map(|length| start..start + length))
    }

    /// Gives the buffer of the frame from [`Self::received`] back to the card, after the copy.
    pub fn release(&mut self) -> Result<(), Error> {
        self.running()?;
        self.held.take().ok_or(Error::Invalid)?;
        self.give_back();
        Ok(())
    }

    /// Whether a frame may be copied into the transmit page: no other one is under way.
    pub fn can_send(&self) -> bool {
        self.state == State::Running && self.until.is_none()
    }

    /// Sends the first `length` bytes of the transmit page. Until [`Self::sent`] is true that
    /// page belongs to the card. `now` and `timeout` are in the caller's own unit. Without a link
    /// the answer is [`Error::Offline`]; whether a reset is needed, [`Self::link`] tells.
    pub fn send(&mut self, length: usize, now: u64, timeout: u64) -> Result<(), Error> {
        self.running()?;
        if self.until.is_some() {
            return Err(Error::Busy);
        }
        if !(MIN_FRAME_BYTES..=MAX_FRAME_BYTES).contains(&length) {
            return Err(Error::Range);
        }
        let until = now.checked_add(timeout).ok_or(Error::Range)?;
        if !self.link()?.up {
            return Err(Error::Offline);
        }
        if length < WIRE_BYTES {
            self.hardware.clear(length..WIRE_BYTES);
        }
        let word = COMMAND | length.max(WIRE_BYTES) as u32;
        self.describe(TRANSMIT_RING, self.transmit, self.pool.transmit, word);
        self.hardware.barrier();
        let next = (self.transmit + 1) % TRANSMIT_ENTRIES;
        self.hardware.write(TDT, next);
        self.until = Some(until);
        Ok(())
    }

    /// Whether the card has taken the frame of [`Self::send`]. That says nothing about the cable
    /// or the other side. A card that is too late is closed, because it may still read the page.
    pub fn sent(&mut self, now: u64) -> Result<bool, Error> {
        self.running()?;
        let until = self.until.ok_or(Error::Invalid)?;
        self.link()?;
        let at = TRANSMIT_RING + self.transmit as usize * 16;
        if self.hardware.load(at + 12) & DONE != 0 {
            self.hardware.barrier();
            self.transmit = (self.transmit + 1) % TRANSMIT_ENTRIES;
            self.until = None;
            Ok(true)
        } else if now >= until {
            Err(self.stop(Error::Timeout))
        } else {
            Ok(false)
        }
    }

    /// Received frames that were dropped because the card marked them or their length is wrong.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Writes every descriptor of both rings.
    pub(crate) fn fill_rings(&mut self) {
        (self.receive, self.transmit) = (0, 0);
        for entry in 0..TRANSMIT_ENTRIES {
            self.describe(TRANSMIT_RING, entry, 0, 0);
        }
        for slot in 0..RECEIVE_ENTRIES {
            self.describe_buffer(slot);
        }
    }
    /// Whether the card has written the entry that is looked at next.
    pub(crate) fn arrived(&self) -> bool {
        self.hardware.load(self.receive as usize * 16 + 12) & DONE != 0
    }
    fn give_back(&mut self) {
        let slot = self.receive;
        self.describe_buffer(slot);
        self.hardware.barrier();
        self.receive = (slot + 1) % RECEIVE_ENTRIES;
        // The entry just cleared becomes the one that stays ours, and the one before it goes.
        self.hardware.write(RDT, slot);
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
            self.hardware.store(at + i * 4, value);
        }
    }
}
