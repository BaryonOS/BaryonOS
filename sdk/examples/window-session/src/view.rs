//! The shell on the screen for assistive technology: SEM1 messages between the screen
//! and the process that reads it (docs/implementation/U04-ACCESSIBILITY-BROKER.md,
//! section 6). The reader asks for each piece, so a slow one never holds up a frame.
//!
//! What a message says never counts as a right. The screen asks the kernel about the
//! sender at every request (ADR-U04-ASSIST-RIGHTS-20261209, item 4), and a sender without
//! the right, or with a session other than at the first piece, gets no answer.
use ui_core::semantics::{Assembler, Error, CHUNK};

pub const TAG: u64 = u64::from_le_bytes(*b"SEM1VIEW");
/// Room for one view on both sides, some five times the largest one measured in the tests
/// of the desktop (72 nodes, 3,201 bytes). A larger one is not sent.
pub const ROOM: usize = 16 * 1024;
const HEADER: usize = 48;
pub const MESSAGE: usize = HEADER + CHUNK;
const ASK: u16 = 1;
const PIECE: u16 = 2;
/// `ASSIST_READ` and `SESSION_ACTIVE` of the kernel (`capability_core`).
const ASSIST_READ: u64 = 1 << 22;
const ACTIVE: u64 = 1;

/// The piece at `offset` of a view of `bytes` bytes. All zero asks for a new view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    generation: u64,
    offset: u32,
    bytes: u32,
}
impl Place {
    fn encode(self, operation: u16) -> [u8; HEADER] {
        let mut out = [0; HEADER];
        out[..4].copy_from_slice(b"SEM1");
        out[4..6].copy_from_slice(&1u16.to_le_bytes());
        out[6..8].copy_from_slice(&operation.to_le_bytes());
        out[24..32].copy_from_slice(&self.generation.to_le_bytes());
        out[40..44].copy_from_slice(&self.offset.to_le_bytes());
        out[44..].copy_from_slice(&self.bytes.to_le_bytes());
        out
    }
    /// The place and what follows it. Every byte of the header has one valid value.
    fn decode(operation: u16, message: &[u8]) -> Option<(Self, &[u8])> {
        let (header, body) = message.split_first_chunk::<HEADER>()?;
        let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| header[at + i]));
        let place = Self {
            generation: u64::from(word(24)) | u64::from(word(28)) << 32,
            offset: word(40),
            bytes: word(44),
        };
        (place.encode(operation) == *header).then_some((place, body))
    }
}

/// The side of the screen: at most one view, for one reader in one opening of a session.
pub struct Views {
    view: [u8; ROOM],
    length: usize,
    generation: u64,
    /// The reader, its session, and the unlock and switch epochs at the first piece.
    reader: [u64; 4],
}
impl Views {
    pub const fn new() -> Self {
        Self {
            view: [0; ROOM],
            length: 0,
            generation: 0,
            reader: [0; 4],
        }
    }
    /// At a lock, and when the reader has everything.
    pub fn clear(&mut self) {
        if self.length == 0 {
            return;
        }
        self.view.fill(0);
        self.length = 0;
        self.reader = [0; 4];
    }
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.length == 0 && self.reader == [0; 4] && self.view.iter().all(|b| *b == 0)
    }
    /// `sender` is the process that the kernel names. `asked` is what `0xD5 assist_of` says
    /// of it now, or nothing when the session is not open on the screen. `draw` writes the
    /// view and returns its length. The answer is a message and its length.
    pub fn answer(
        &mut self,
        sender: u64,
        message: &[u8],
        asked: Option<[u64; 5]>,
        draw: impl FnOnce(&mut [u8]) -> Option<usize>,
    ) -> Option<([u8; MESSAGE], usize)> {
        let reader = asked
            .filter(|[mask, _, state, _, _]| mask & ASSIST_READ != 0 && *state == ACTIVE)
            .map(|[_, key, _, unlock, switch]| [sender, key, unlock, switch]);
        if self.length != 0 && self.reader[0] == sender && reader != Some(self.reader) {
            self.clear();
        }
        let reader = reader?;
        let (mut place, rest) = Place::decode(ASK, message)?;
        if !rest.is_empty() {
            return None;
        }
        if place == Place::default() {
            self.clear();
            // Also after a failure: what was drawn until then is not kept.
            self.length = ROOM;
            let length = draw(&mut self.view).filter(|length| (1..=ROOM).contains(length));
            let Some(length) = length else {
                self.clear();
                return None;
            };
            self.length = length;
            self.generation += 1;
            self.reader = reader;
            place = Place {
                generation: self.generation,
                offset: 0,
                bytes: length as u32,
            };
        }
        let offset = place.offset as usize;
        if self.length == 0
            || self.reader != reader
            || place.generation != self.generation
            || place.bytes as usize != self.length
            || offset >= self.length
            || !offset.is_multiple_of(CHUNK)
        {
            return None;
        }
        let end = self.length.min(offset + CHUNK);
        let mut out = [0; MESSAGE];
        out[..HEADER].copy_from_slice(&place.encode(PIECE));
        let length = HEADER + end - offset;
        out[HEADER..length].copy_from_slice(&self.view[offset..end]);
        if end == self.length {
            self.clear();
        }
        Some((out, length))
    }
}
impl Default for Views {
    fn default() -> Self {
        Self::new()
    }
}

/// The side of the reader.
pub struct Reading<'b> {
    pieces: Assembler<'b>,
    next: Place,
}
impl<'b> Reading<'b> {
    pub fn new(room: &'b mut [u8]) -> Self {
        Self {
            pieces: Assembler::new(room),
            next: Place::default(),
        }
    }
    /// After a time without an answer, and after a refused one.
    pub fn again(&mut self) {
        self.next = Place::default();
    }
    pub fn request(&self) -> [u8; HEADER] {
        self.next.encode(ASK)
    }
    /// The whole view after its last piece. An answer to another request is refused.
    pub fn take(&mut self, message: &[u8]) -> Result<Option<&[u8]>, Error> {
        let (place, piece) = Place::decode(PIECE, message).ok_or(Error::Sequence)?;
        if self.next == Place::default() {
            self.pieces.begin(place.generation, place.bytes)?;
        } else if place != self.next {
            return Err(Error::Sequence);
        }
        self.pieces.chunk(place.generation, place.offset, piece)?;
        self.next = Place {
            offset: place.offset + piece.len() as u32,
            ..place
        };
        if self.next.offset < place.bytes {
            return Ok(None);
        }
        self.next = Place::default();
        self.pieces.commit(place.generation).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    const READER: u64 = 40;
    const OPEN: [u64; 5] = [ASSIST_READ, 7, ACTIVE, 3, 5];

    fn draw(length: usize) -> impl FnOnce(&mut [u8]) -> Option<usize> {
        move |out| {
            for (at, byte) in out.get_mut(..length)?.iter_mut().enumerate() {
                *byte = at as u8 | 1;
            }
            Some(length)
        }
    }
    fn never(_: &mut [u8]) -> Option<usize> {
        panic!("a view was drawn")
    }
    /// The screen after the first piece of a view of three, and the request for the next.
    fn begun() -> (Views, [u8; HEADER]) {
        let mut views = Views::new();
        let mut room = vec![0; ROOM];
        let mut reading = Reading::new(&mut room);
        let (piece, length) =
            (views.answer(READER, &reading.request(), Some(OPEN), draw(2 * CHUNK + 1))).unwrap();
        assert_eq!(reading.take(&piece[..length]), Ok(None));
        (views, reading.request())
    }

    #[test]
    fn a_view_of_any_length_arrives_whole_and_leaves_nothing_on_the_screen_side() {
        for length in [1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, ROOM] {
            let mut views = Views::new();
            let mut room = vec![0; ROOM];
            let mut reading = Reading::new(&mut room);
            // The second is a newer view for the same reader.
            for _ in 0..2 {
                let mut asked = 0;
                let view: Vec<u8> = loop {
                    asked += 1;
                    let request = reading.request();
                    let (piece, size) = views
                        .answer(READER, &request, Some(OPEN), draw(length))
                        .unwrap();
                    if let Some(view) = reading.take(&piece[..size]).unwrap() {
                        break view.to_vec();
                    }
                };
                assert_eq!(asked, length.div_ceil(CHUNK));
                assert!(
                    view.len() == length
                        && (view.iter().enumerate()).all(|(i, b)| *b == i as u8 | 1)
                );
                assert!(views.is_empty());
            }
        }
    }

    #[test]
    fn nobody_gets_a_view_without_the_right_in_an_open_session() {
        let ask = Place::default().encode(ASK);
        let [mask, key, state, unlock, switch] = OPEN;
        for asked in [
            // The session is not open on the screen, or the kernel refuses the question.
            None,
            // ASSIST_ACT alone, and no right at all (N-A5, N-A15).
            Some([1 << 23, key, state, unlock, switch]),
            Some([0, key, state, unlock, switch]),
            // Locked and retiring.
            Some([mask, key, 2, unlock, switch]),
            Some([mask, key, 3, unlock, switch]),
        ] {
            let mut views = Views::new();
            assert_eq!(views.answer(READER, &ask, asked, never), None);
            assert!(views.is_empty());
        }
    }

    #[test]
    fn a_lock_or_another_opening_between_two_pieces_ends_the_view() {
        let [mask, key, state, unlock, switch] = OPEN;
        for asked in [
            None,
            Some([0, key, state, unlock, switch]),
            Some([mask, key, 2, unlock, switch]),
            Some([mask, key + 1, state, unlock, switch]),
            Some([mask, key, state, unlock + 1, switch]),
            Some([mask, key, state, unlock, switch + 1]),
        ] {
            let (mut views, next) = begun();
            assert_eq!(views.answer(READER, &next, asked, never), None);
            assert!(views.is_empty(), "{asked:?}");
            // It stays away when the old values come back.
            assert_eq!(views.answer(READER, &next, Some(OPEN), never), None);
        }
        let (mut views, next) = begun();
        views.clear();
        assert!(views.is_empty());
        assert_eq!(views.answer(READER, &next, Some(OPEN), never), None);
    }

    #[test]
    fn another_process_neither_gets_nor_stops_the_view_of_the_reader() {
        let (mut views, next) = begun();
        for (sender, asked) in [(READER + 1, None), (READER + 1, Some(OPEN)), (0, None)] {
            assert_eq!(views.answer(sender, &next, asked, never), None);
        }
        assert!(views.answer(READER, &next, Some(OPEN), never).is_some());
    }

    #[test]
    fn a_wrong_request_or_a_view_that_does_not_fit_gets_no_answer() {
        let (mut views, next) = begun();
        // Every byte of the header counts, also those without a meaning yet.
        for at in 0..HEADER {
            let mut wrong = next;
            wrong[at] ^= 0x40;
            assert_eq!(
                views.answer(READER, &wrong, Some(OPEN), never),
                None,
                "{at}"
            );
        }
        for size in [0, HEADER - 1] {
            assert_eq!(views.answer(READER, &next[..size], Some(OPEN), never), None);
        }
        let long = [next.as_slice(), &[0]].concat();
        assert_eq!(views.answer(READER, &long, Some(OPEN), never), None);
        assert!(views.answer(READER, &next, Some(OPEN), never).is_some());
        let ask = Place::default().encode(ASK);
        for length in [0, ROOM + 1] {
            assert_eq!(
                views.answer(READER, &ask, Some(OPEN), |_| Some(length)),
                None
            );
        }
        let half = |out: &mut [u8]| {
            out[..9].fill(1);
            None
        };
        assert_eq!(views.answer(READER, &ask, Some(OPEN), half), None);
        assert!(views.is_empty());
    }

    #[test]
    fn the_reader_drops_an_old_answer_and_starts_again() {
        let mut views = Views::new();
        let mut room = vec![0; ROOM];
        let mut reading = Reading::new(&mut room);
        let ask = reading.request();
        let mut first = || {
            views
                .answer(READER, &ask, Some(OPEN), draw(CHUNK + 1))
                .unwrap()
        };
        let (old, new) = (first(), first());
        assert_eq!(reading.take(&old.0[..old.1]), Ok(None));
        assert_eq!(reading.take(&new.0[..new.1]), Err(Error::Sequence));
        reading.again();
        assert_eq!(reading.request(), ask);
        assert_eq!(reading.take(&old.0[..old.1]), Err(Error::Stale));
        assert_eq!(reading.take(&new.0[..new.1]), Ok(None));
        let (last, size) = (views.answer(READER, &reading.request(), Some(OPEN), never)).unwrap();
        assert_eq!(
            reading.take(&last[..size]).unwrap().map(<[u8]>::len),
            Some(CHUNK + 1)
        );
        assert!(reading.take(&ask).is_err());
    }
}
