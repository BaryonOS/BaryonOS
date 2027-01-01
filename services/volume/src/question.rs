//! The messages of one question to the person (ADR-APP-QUESTIONS-20261224): what an app may
//! have. None of them gives a right: only the volume service does, when Files asks for it.
//! Every message has the same size, and a field that its kind does not use is zero.
use crate::{DOCUMENT_APPS, PER_DOMAIN};

/// The longest name of a document.
pub const NAME: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    /// An app to init: the person is to choose a document. It carries no text.
    Ask = 28,
    /// Init to the app: no document. `value` 1: its own question is still open.
    None,
    /// Init to the display service: may this app ask now? It knows the window in front, the
    /// last press and the lock, and lets one press count for one question.
    Check,
    /// Its answer: `value` 1 is yes.
    Checked,
    /// Init to Files: name one document for this app.
    Propose,
    /// Its answer. Revision 0: there is none.
    Proposed,
    /// Init to the display service: show this. Revision 0: without a proposal.
    Show,
    /// Its answer, with the document that was shown. `value` is a choice below.
    Choice,
    /// Init to Files: give this document (`THIS`), or show the list (`OTHER`).
    Give,
    /// Its answer. `value` is a result below; `save` is the right that was given.
    Given,
    /// Init to Files and the display service: the question is over. `value` 1, for the
    /// display service only: the chosen document cannot be opened now.
    Stop,
    /// The display service to init: the person opened the reminder of this app.
    Remind,
}
/// Choices of the person.
pub const THIS: u8 = 1;
pub const OTHER: u8 = 2;
pub const NOTHING: u8 = 3;
pub const LATER: u8 = 4;
/// The question closed by itself, such as at a lock.
pub const CLOSED: u8 = 5;
/// Results of Files.
pub const BACK: u8 = 0;
pub const GIVEN: u8 = 1;
pub const CHANGED: u8 = 2;
pub const REFUSED: u8 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub value: u8,
    /// The number of the document app, as in a notice.
    pub app: u8,
    /// To read and save, not only to read.
    pub save: bool,
    /// Init counts up for each request; an answer repeats its number.
    pub number: u32,
    pub object: u64,
    pub revision: u64,
    /// Of the name; 0: it is unknown.
    pub length: u8,
    pub name: [u8; NAME],
}
impl Message {
    pub const SIZE: usize = 57;

    pub const fn new(kind: Kind, number: u32) -> Self {
        Self {
            kind,
            value: 0,
            app: 0,
            save: false,
            number,
            object: 0,
            revision: 0,
            length: 0,
            name: [0; NAME],
        }
    }
    /// A name that is too long is left out.
    pub fn named(mut self, name: &[u8]) -> Self {
        (self.length, self.name) = (0, [0; NAME]);
        if let Some(to) = self.name.get_mut(..name.len()) {
            to.copy_from_slice(name);
            self.length = name.len() as u8;
        }
        self
    }
    /// Data from outside.
    pub fn name(&self) -> &[u8] {
        self.name.get(..usize::from(self.length)).unwrap_or(&[])
    }
    pub fn encode(&self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[..4].copy_from_slice(&[self.kind as u8, self.value, self.app, self.save as u8]);
        bytes[4..8].copy_from_slice(&self.number.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.object.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.revision.to_le_bytes());
        bytes[24] = self.length;
        bytes[25..].copy_from_slice(&self.name);
        bytes
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        use Kind::*;
        let bytes: &[u8; Self::SIZE] = bytes.try_into().ok()?;
        // The highest `value`, and whether the kind has a number, an app, a right to save,
        // a document and a name.
        let (kind, most, number, app, save, document, name) = match bytes[0] {
            28 => (Ask, 0, false, false, true, false, false),
            29 => (None, 1, false, false, false, false, false),
            30 => (Check, 0, true, true, false, false, false),
            31 => (Checked, 1, true, false, false, false, false),
            32 => (Propose, 0, true, true, false, false, false),
            33 => (Proposed, 0, true, false, false, true, true),
            34 => (Show, 0, true, true, true, true, true),
            35 => (Choice, CLOSED, true, false, true, true, false),
            36 => (Give, OTHER, true, true, true, true, false),
            // Only a right that was given is to read or to save.
            37 => (Given, REFUSED, true, true, bytes[1] == GIVEN, true, false),
            38 => (Stop, 1, true, false, false, false, false),
            39 => (Remind, 0, false, true, false, false, false),
            _ => return Option::None,
        };
        let word = |at: usize| Some(u64::from_le_bytes(bytes[at..at + 8].try_into().ok()?));
        let message = Self {
            kind,
            value: bytes[1],
            app: bytes[2],
            save: bytes[3] == 1,
            number: u32::from_le_bytes(bytes[4..8].try_into().ok()?),
            object: word(8)?,
            revision: word(16)?,
            length: bytes[24],
            name: bytes[25..].try_into().ok()?,
        };
        let length = usize::from(message.length);
        (message.value <= most
            && usize::from(message.app) < if app { DOCUMENT_APPS } else { 1 }
            && bytes[3] <= u8::from(save)
            && (message.number != 0) == number
            && (document || message.revision == 0)
            // Without a document there is no object and no name.
            && message.object < if message.revision == 0 { 1 } else { PER_DOMAIN as u64 }
            && length <= if name && message.revision != 0 { NAME } else { 0 }
            && message.name.get(length..)?.iter().all(|&byte| byte == 0))
        .then_some(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_carries_only_what_its_kind_has() {
        let show = Message {
            app: 1,
            save: true,
            object: 7,
            revision: 9,
            ..Message::new(Kind::Show, 3)
        }
        .named(b"Budget.csv");
        let bytes = show.encode();
        assert_eq!(Message::decode(&bytes), Some(show));
        assert_eq!(show.name(), b"Budget.csv");
        for length in 0..bytes.len() {
            assert_eq!(Message::decode(&bytes[..length]), None);
        }
        // Text, a document or a number in the request of an app is no request.
        let ask = Message::new(Kind::Ask, 0).encode();
        assert!(Message::decode(&ask).is_some());
        for at in (0..Message::SIZE).filter(|&at| at != 3) {
            let mut wrong = ask;
            wrong[at] = 0xff;
            assert_eq!(Message::decode(&wrong), None, "{at}");
        }
        // Too large an object, app, name or choice; a name behind its length.
        for (at, value) in [(2, 2), (3, 2), (8, 8), (16, 0), (24, 33), (24, 3), (1, 1)] {
            let mut wrong = bytes;
            wrong[at] = value;
            assert_eq!(Message::decode(&wrong), None, "{at}");
        }
        assert_eq!(show.named(&[b'x'; NAME + 1]).name(), b"");
        let again = show.named(b"Short");
        assert_eq!(Message::decode(&again.encode()), Some(again));
        for value in BACK..=REFUSED {
            let given = Message {
                value,
                save: true,
                ..Message::new(Kind::Given, 3)
            };
            let decoded = Message::decode(&given.encode());
            assert_eq!(decoded, (value == GIVEN).then_some(given));
        }
    }
}
