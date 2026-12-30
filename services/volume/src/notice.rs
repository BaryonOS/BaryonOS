//! How an app hears which document it may use (ADR-OPEN-DOCUMENT-20261222).
use crate::PER_DOMAIN;

/// Files to init, and init to the app: the app may use this document from now on.
pub const OPEN: u8 = 22;

/// Sheets confirms an existing selection via init, scoped to one storage service.
pub fn held(object: u8, epoch: u64) -> [u8; 10] {
    let mut bytes = [object; 10];
    bytes[0] = 23;
    bytes[2..].copy_from_slice(&epoch.to_le_bytes());
    bytes
}

pub fn confirmation(bytes: &[u8]) -> Option<(u8, u64)> {
    let [23, object, rest @ ..] = bytes else {
        return None;
    };
    let object = *object;
    let epoch = u64::from_le_bytes(rest.try_into().ok()?);
    (usize::from(object) < PER_DOMAIN && epoch != 0).then_some((object, epoch))
}

/// What Files says after the volume service gave the right. Only that service decides
/// what an app may do, so a wrong notice gives no access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Notice {
    pub app: u8,
    pub object: u64,
    pub revision: u64,
    /// The right is given again after the volume service was replaced: the app takes it
    /// only for the document that it has open, and stays where it is on the screen.
    pub again: bool,
}
/// In the byte of the app.
const AGAIN: u8 = 0x80;
impl Notice {
    pub const SIZE: usize = 18;

    pub fn encode(self) -> [u8; Self::SIZE] {
        let mut bytes = [0; Self::SIZE];
        bytes[0] = OPEN;
        bytes[1] = self.app | if self.again { AGAIN } else { 0 };
        bytes[2..10].copy_from_slice(&self.object.to_le_bytes());
        bytes[10..].copy_from_slice(&self.revision.to_le_bytes());
        bytes
    }
    /// The app is not checked here: its number means something to init only.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; Self::SIZE] = bytes.try_into().ok()?;
        let number = |at: usize| Some(u64::from_le_bytes(bytes[at..at + 8].try_into().ok()?));
        let (object, revision) = (number(2)?, number(10)?);
        // Only the documents of the person can be opened in an app.
        (bytes[0] == OPEN && object < PER_DOMAIN as u64 && revision != 0).then_some(Self {
            app: bytes[1] & !AGAIN,
            object,
            revision,
            again: bytes[1] & AGAIN != 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_comes_back_as_it_was_sent_and_every_other_shape_is_refused() {
        let notice = Notice {
            app: 1,
            object: 7,
            revision: u64::MAX,
            again: false,
        };
        let again = Notice {
            again: true,
            ..notice
        };
        assert_eq!(Notice::decode(&again.encode()), Some(again));
        let bytes = notice.encode();
        assert_eq!(Notice::decode(&bytes), Some(notice));
        assert_eq!(Notice::decode(&bytes[..17]), None);
        assert_eq!(Notice::decode(&[OPEN; 19]), None);
        let changed = |at: usize, value: u8| {
            let mut bytes = bytes;
            bytes[at] = value;
            Notice::decode(&bytes)
        };
        assert_eq!(changed(0, OPEN + 1), None);
        // The first object that is not a document of the person.
        assert_eq!(changed(2, PER_DOMAIN as u8), None);
        assert_eq!(changed(9, 1), None);
        let never_saved = Notice {
            revision: 0,
            ..notice
        };
        assert_eq!(Notice::decode(&never_saved.encode()), None);
    }
}
