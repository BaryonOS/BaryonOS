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
/// The same for the window of an application, the one with the keyboard focus (TEST only).
const ASK_WINDOW: u16 = 3;
const PIECE_WINDOW: u16 = 4;
/// The reader has used what it read, and names the tree that it has in `generation`. It gets
/// one empty [`WAKE`] when the screen has another one (TEST only).
const WAIT: u16 = 5;
const WAKE: u16 = 6;
/// `ASSIST_READ` and `SESSION_ACTIVE` of the kernel (`capability_core`).
const ASSIST_READ: u64 = 1 << 22;
const ACTIVE: u64 = 1;

/// The piece at `offset` of a view of `bytes` bytes. All zero asks for a new view, and as an
/// answer about a window it says that there is none: the reader erases what it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    generation: u64,
    /// The number of the window from 1; 0 for the desktop itself.
    window: u64,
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
        out[32..40].copy_from_slice(&self.window.to_le_bytes());
        out[40..44].copy_from_slice(&self.offset.to_le_bytes());
        out[44..].copy_from_slice(&self.bytes.to_le_bytes());
        out
    }
    /// The place and what follows it. Every byte of the header has one valid value.
    fn decode(operation: u16, message: &[u8]) -> Option<(Self, &[u8])> {
        let (header, body) = message.split_first_chunk::<HEADER>()?;
        let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| header[at + i]));
        let long = |at: usize| u64::from(word(at)) | u64::from(word(at + 4)) << 32;
        let place = Self {
            generation: long(24),
            window: long(32),
            offset: word(40),
            bytes: word(44),
        };
        (place.encode(operation) == *header).then_some((place, body))
    }
}

/// Who asks, its session, and the unlock and switch epochs; `None` without the right to read
/// an open session.
fn reader(sender: u64, asked: Option<[u64; 5]>) -> Option<[u64; 4]> {
    asked
        .filter(|[mask, _, state, _, _]| mask & ASSIST_READ != 0 && *state == ACTIVE)
        .map(|[_, key, _, unlock, switch]| [sender, key, unlock, switch])
}
/// The message with the piece of `view` at `place`, and its length.
fn piece(operation: u16, place: Place, view: &[u8]) -> ([u8; MESSAGE], usize) {
    let offset = place.offset as usize;
    let body = &view[offset..view.len().min(offset + CHUNK)];
    let mut out = [0; MESSAGE];
    out[..HEADER].copy_from_slice(&place.encode(operation));
    out[HEADER..HEADER + body.len()].copy_from_slice(body);
    (out, HEADER + body.len())
}

/// A tree that the screen has of the window of an application.
#[derive(Clone, Copy)]
pub struct Window<'a> {
    /// From 1. Another process in the same place has the same number.
    pub number: u64,
    /// Another one for each window, process and size, and when the bytes change.
    pub generation: u64,
    pub tree: &'a [u8],
}
/// Is this a request for the window of an application?
pub fn asks_window(message: &[u8]) -> bool {
    matches!(Place::decode(ASK_WINDOW, message), Some((_, [])))
}
/// The window and the generation that an answer names.
pub fn place(answer: &[u8]) -> [u64; 2] {
    Place::decode(PIECE_WINDOW, answer).map_or([0; 2], |(at, _)| [at.window, at.generation])
}
/// As [`Views::answer`], for `window`. Nothing is copied or kept for the next piece: a piece of
/// a tree that is gone, or replaced, gets the answer that there is none.
pub fn answer_window(
    sender: u64,
    message: &[u8],
    asked: Option<[u64; 5]>,
    window: Option<Window>,
) -> Option<([u8; MESSAGE], usize)> {
    reader(sender, asked)?;
    let (mut place, rest) = Place::decode(ASK_WINDOW, message)?;
    if !rest.is_empty() {
        return None;
    }
    let none = Some(piece(PIECE_WINDOW, Place::default(), &[]));
    let Some(window) = window.filter(|window| !window.tree.is_empty()) else {
        return none;
    };
    let first = Place {
        generation: window.generation,
        window: window.number,
        offset: 0,
        bytes: window.tree.len() as u32,
    };
    if place == Place::default() {
        place = first;
    }
    let offset = place.offset as usize;
    if (Place { offset: 0, ..place }) != first {
        return none;
    }
    (offset < window.tree.len() && offset.is_multiple_of(CHUNK))
        .then(|| piece(PIECE_WINDOW, place, window.tree))
}

/// Is this the message of a reader that waits for a change?
pub fn waits(message: &[u8]) -> bool {
    matches!(Place::decode(WAIT, message), Some((_, [])))
}
/// What a reader sends that has the tree with this number, or 0 for none.
pub fn wait(holds: u64) -> [u8; HEADER] {
    let place = Place {
        generation: holds,
        ..Place::default()
    };
    place.encode(WAIT)
}
/// Is this answer only the hint to read again?
pub fn is_wake(answer: &[u8]) -> bool {
    Place::decode(WAKE, answer) == Some((Place::default(), &[]))
}

/// Counts the readings in a row that ended before their last piece. That is not silence: speech
/// will say that this window changes too fast to read.
#[derive(Default)]
pub struct Pace(u8);
impl Pace {
    pub fn whole(&mut self) {
        self.0 = 0;
    }
    /// A reading ended; `begun` when it had a piece. An answer that there is nothing to read at
    /// all says nothing of the pace.
    pub fn ended(&mut self, begun: bool) {
        self.0 = self.0.saturating_add(u8::from(begun));
    }
    pub fn too_fast(&self) -> bool {
        self.0 >= 3
    }
}

/// The side of the screen: one reader that waits, and the number that it has. Each question
/// gets at most one wake, so wakes never outnumber questions.
#[derive(Default)]
pub struct Waiting(Option<([u64; 4], u64)>);
impl Waiting {
    /// `sender` and `asked` are as for [`Views::answer`]. A new question replaces the one before.
    pub fn keep(&mut self, sender: u64, message: &[u8], asked: Option<[u64; 5]>) {
        if let (Some(reader), Some((place, []))) =
            (reader(sender, asked), Place::decode(WAIT, message))
        {
            if message == wait(place.generation) {
                self.0 = Some((reader, place.generation));
            }
        }
    }
    /// The wake to send now, if any. `now` is the number that the reader can get, 0 for none,
    /// `None` while that is not decided. `ask` is asked again about the reader: after a lock, or
    /// without the right, the question ends without a wake. Call [`Self::clear`] when it is sent.
    pub fn due(
        &mut self,
        now: Option<u64>,
        ask: impl FnOnce(u64) -> Option<[u64; 5]>,
    ) -> Option<[u8; HEADER]> {
        let (who, holds) = self.0?;
        if now? == holds {
            return None;
        }
        if reader(who[0], ask(who[0])) != Some(who) {
            self.clear();
            return None;
        }
        Some(Place::default().encode(WAKE))
    }
    /// At a lock, and after the wake.
    pub fn clear(&mut self) {
        self.0 = None;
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
        let reader = reader(sender, asked);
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
                window: 0,
                offset: 0,
                bytes: length as u32,
            };
        }
        let offset = place.offset as usize;
        if self.length == 0
            || self.reader != reader
            || (place.generation, place.window) != (self.generation, 0)
            || place.bytes as usize != self.length
            || offset >= self.length
            || !offset.is_multiple_of(CHUNK)
        {
            return None;
        }
        let out = piece(PIECE, place, &self.view[..self.length]);
        if offset + CHUNK >= self.length {
            self.clear();
        }
        Some(out)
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
    ask: u16,
}
impl<'b> Reading<'b> {
    pub fn new(room: &'b mut [u8]) -> Self {
        Self {
            pieces: Assembler::new(room),
            next: Place::default(),
            ask: ASK,
        }
    }
    /// Of the window of an application.
    pub fn of_window(room: &'b mut [u8]) -> Self {
        Self {
            ask: ASK_WINDOW,
            ..Self::new(room)
        }
    }
    /// After a time without an answer, after a refused one, and when the view was used. Nothing
    /// of it stays. The screen numbers each view of itself anew, so an older one is refused; the
    /// tree of a window keeps its number until it changes, so it may come again.
    pub fn again(&mut self) {
        self.next = Place::default();
        if self.ask == ASK_WINDOW {
            self.pieces.restart();
        } else {
            self.pieces.discard();
        }
    }
    pub fn request(&self) -> [u8; HEADER] {
        self.next.encode(self.ask)
    }
    /// The whole view after its last piece. An answer to another request is refused, and so is
    /// the answer that there is no window: then call [`Self::again`].
    pub fn take(&mut self, message: &[u8]) -> Result<Option<&[u8]>, Error> {
        let (place, piece) = Place::decode(self.ask + 1, message).ok_or(Error::Sequence)?;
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
    fn a_question_gets_one_empty_wake_when_there_is_something_else() {
        let mut waiting = Waiting::default();
        let ask = |who| (who == READER).then_some(OPEN);
        for holds in [0, 7] {
            waiting.keep(READER, &wait(holds), Some(OPEN));
            // The same one, and one on its way.
            assert!(waiting.due(Some(holds), |_| panic!("asked")).is_none());
            assert!(waiting.due(None, |_| panic!("asked")).is_none());
            let wake = waiting.due(Some(8), ask).unwrap();
            // It says nothing: not which window, number or length.
            assert!(is_wake(&wake) && wake == Place::default().encode(WAKE));
            // With a full queue it stays due.
            assert_eq!(waiting.due(Some(9), ask), Some(wake));
            waiting.clear();
            assert!(waiting.due(Some(9), |_| panic!("asked")).is_none());
        }
        // A newer question replaces the one before.
        waiting.keep(READER, &wait(1), Some(OPEN));
        waiting.keep(READER, &wait(2), Some(OPEN));
        assert!(waiting.due(Some(2), ask).is_none() && waiting.due(Some(1), ask).is_some());
    }

    #[test]
    fn three_readings_cut_short_in_a_row_are_too_fast_until_one_is_whole() {
        let mut pace = Pace::default();
        for begun in [true, false, true, false] {
            pace.ended(begun);
            assert!(!pace.too_fast());
        }
        pace.ended(true);
        assert!(pace.too_fast());
        (0..300).for_each(|_| pace.ended(true));
        assert!(pace.too_fast());
        pace.whole();
        assert!(!pace.too_fast());
    }

    #[test]
    fn a_question_without_the_right_or_from_before_a_lock_gets_no_wake() {
        let without = [0, 7, ACTIVE, 3, 5];
        let locked = [ASSIST_READ, 7, 2, 3, 5];
        let mut waiting = Waiting::default();
        for asked in [None, Some(without), Some(locked)] {
            waiting.keep(READER, &wait(0), asked);
            assert!(waiting.0.is_none());
        }
        // Another session, or one that was locked and opened in between.
        let later = [
            [ASSIST_READ, 8, ACTIVE, 3, 5],
            [ASSIST_READ, 7, ACTIVE, 4, 5],
            [ASSIST_READ, 7, ACTIVE, 3, 6],
        ];
        for now in [None, Some(without), Some(locked)]
            .into_iter()
            .chain(later.map(Some))
        {
            waiting.keep(READER, &wait(0), Some(OPEN));
            assert!(waiting.due(Some(1), |_| now).is_none() && waiting.0.is_none());
        }
        // Every byte but the number has one valid value.
        for at in (0..HEADER).filter(|at| !(24..32).contains(at)) {
            let mut message = wait(3);
            message[at] ^= 1;
            waiting.keep(READER, &message, Some(OPEN));
            assert!(waiting.0.is_none(), "{at}");
        }
        waiting.keep(READER, &[&wait(3)[..], &[0]].concat(), Some(OPEN));
        assert!(waiting.0.is_none());
    }

    #[test]
    fn a_reading_that_an_equal_tree_cuts_short_ends_well() {
        let tree = [5; 2 * CHUNK];
        let mut room = vec![0; ROOM];
        let mut reading = Reading::of_window(&mut room);
        let whole = Window {
            number: 1,
            generation: 4,
            tree: &tree,
        };
        let ask = |reading: &mut Reading, window| {
            let (answer, length) =
                answer_window(READER, &reading.request(), Some(OPEN), Some(window)).unwrap();
            reading
                .take(&answer[..length])
                .map(|tree| tree.map(<[u8]>::to_vec))
        };
        assert_eq!(ask(&mut reading, whole), Ok(None));
        // The next one is on its way, so there is none.
        assert!(ask(&mut reading, Window { tree: &[], ..whole }).is_err());
        reading.again();
        let mut waiting = Waiting::default();
        waiting.keep(READER, &wait(0), Some(OPEN));
        assert!(waiting.due(None, |_| Some(OPEN)).is_none());
        assert!(waiting.due(Some(4), |_| Some(OPEN)).is_some());
        // The same number, from its start.
        assert_eq!(ask(&mut reading, whole), Ok(None));
        assert_eq!(ask(&mut reading, whole), Ok(Some(tree.to_vec())));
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

    fn window(number: u64, generation: u64, tree: &[u8]) -> Option<Window<'_>> {
        Some(Window {
            number,
            generation,
            tree,
        })
    }

    #[test]
    fn the_tree_of_a_window_arrives_whole_with_its_window_and_generation() {
        let mut room = vec![0; ROOM];
        let mut reading = Reading::of_window(&mut room);
        for (generation, length) in [(3, 1), (4, CHUNK), (9, 3 * CHUNK + 1)] {
            let tree = vec![generation as u8; length];
            let mut asked = 0;
            loop {
                asked += 1;
                let request = reading.request();
                assert!(asks_window(&request));
                let shown = window(2, generation, &tree);
                let (piece, size) = answer_window(READER, &request, Some(OPEN), shown).unwrap();
                let (place, _) = Place::decode(PIECE_WINDOW, &piece[..size]).unwrap();
                assert_eq!((place.window, place.generation), (2, generation));
                if let Some(view) = reading.take(&piece[..size]).unwrap() {
                    assert_eq!(view, tree);
                    break;
                }
            }
            assert_eq!(asked, length.div_ceil(CHUNK));
            reading.again();
        }
        assert!(room.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_reading_that_was_cut_short_succeeds_in_the_same_generation() {
        let tree = [7; 2 * CHUNK];
        let mut room = vec![0; ROOM];
        let mut reading = Reading::of_window(&mut room);
        let ask = |request: &[u8]| {
            answer_window(READER, request, Some(OPEN), window(1, 5, &tree)).unwrap()
        };
        let (first, size) = ask(&reading.request());
        assert_eq!(reading.take(&first[..size]), Ok(None));
        let (last, end) = ask(&reading.request());
        // The answer to an older request, as after a flood.
        assert_eq!(reading.take(&first[..size]), Err(Error::Sequence));
        reading.again();
        assert!(reading.take(&last[..end]).is_err());
        reading.again();
        assert_eq!(reading.take(&first[..size]), Ok(None));
        assert_eq!(reading.take(&last[..end]), Ok(Some(tree.as_slice())));
        reading.again();
        // It has this one.
        assert_eq!(reading.take(&first[..size]), Err(Error::Stale));
    }

    #[test]
    fn a_window_that_changes_halfway_leaves_nothing_at_the_reader() {
        let tree = [7; 2 * CHUNK];
        // No window any more, no tree yet, a newer tree, another window with the same number,
        // another length.
        for now in [
            None,
            window(1, 5, &[]),
            window(1, 6, &tree),
            window(2, 5, &tree),
            window(1, 5, &tree[1..]),
        ] {
            let mut room = vec![0; ROOM];
            let mut reading = Reading::of_window(&mut room);
            let ask = reading.request();
            let (first, size) =
                answer_window(READER, &ask, Some(OPEN), window(1, 5, &tree)).unwrap();
            assert_eq!(reading.take(&first[..size]), Ok(None));
            let (none, size) = answer_window(READER, &reading.request(), Some(OPEN), now).unwrap();
            assert_eq!(none[..size], Place::default().encode(PIECE_WINDOW));
            assert!(reading.take(&none[..size]).is_err());
            reading.again();
            assert_eq!(reading.request(), ask);
            assert!(reading.take(&none[..size]).is_err());
            assert!(room.iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn nobody_hears_of_a_window_without_the_right_or_with_a_wrong_request() {
        let tree = [7; 2 * CHUNK];
        let shown = window(1, 5, &tree);
        let ask = Place::default().encode(ASK_WINDOW);
        let [mask, key, state, unlock, switch] = OPEN;
        for asked in [
            None,
            Some([1 << 23, key, state, unlock, switch]),
            Some([0, key, state, unlock, switch]),
            Some([mask, key, 2, unlock, switch]),
        ] {
            for shown in [shown, None] {
                assert!(answer_window(READER, &ask, asked, shown).is_none());
            }
        }
        let place = Place {
            generation: 5,
            window: 1,
            offset: 0,
            bytes: tree.len() as u32,
        };
        for offset in [1, CHUNK + 1, 2 * CHUNK, 3 * CHUNK, u32::MAX as usize] {
            let wrong = Place {
                offset: offset as u32,
                ..place
            };
            let wrong = wrong.encode(ASK_WINDOW);
            assert!(answer_window(READER, &wrong, Some(OPEN), shown).is_none());
        }
        // The two kinds of request do not mix, and no request has a body.
        let long = [ask.as_slice(), &[0]].concat();
        for wrong in [&long, &ask[..HEADER - 1], &Place::default().encode(ASK)] {
            assert!(!asks_window(wrong));
            assert!(answer_window(READER, wrong, Some(OPEN), shown).is_none());
        }
        assert!((Views::new().answer(READER, &ask, Some(OPEN), never)).is_none());
    }
}
