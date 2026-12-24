//! Init's part of the document apps (ADR-OPEN-DOCUMENT-20261222): it tells the
//! volume service which of them ended, and whether Files did, and closes the
//! volume before the power goes off. Files gives the rights; init cannot give one.
use volume_core::{
    client::{Client, Transport},
    notice::Notice,
    wire::FILES,
    DOCUMENT_APPS, PER_DOMAIN,
};

/// Bound of one exchange with the volume service, in 100 Hz ticks.
pub const EXCHANGE_TICKS: u64 = crate::app_exit::CONTROL_TICKS;
/// Pause after a request that got no answer.
const RETRY_TICKS: u64 = 10 * EXCHANGE_TICKS;
/// First object of volume domain 1, which only init may use.
const OWN: u64 = PER_DOMAIN as u64;

pub struct Documents<T: Transport> {
    store: Client<T>,
    /// For each document app, and then Files, its bit in init's list of apps; 0:
    /// no such app.
    apps: [u8; DOCUMENT_APPS + 1],
    ended: u8,
    retry: u64,
    /// The notices for each document app, oldest first, until the app has them. One for
    /// each document, so none can be lost: the app must know every right that it holds.
    notices: [[Option<Notice>; PER_DOMAIN]; DOCUMENT_APPS],
}
impl<T: Transport> Documents<T> {
    pub fn new(store: Client<T>, apps: [u8; DOCUMENT_APPS]) -> Self {
        // Files is the first in init's list.
        let mut places = [1; DOCUMENT_APPS + 1];
        places[..FILES].copy_from_slice(&apps);
        Self {
            store,
            apps: places,
            ended: 0,
            retry: 0,
            notices: [[None; PER_DOMAIN]; DOCUMENT_APPS],
        }
    }
    /// Take a notice that Files sent. False for one that names no living app.
    pub fn opened(&mut self, bytes: &[u8], gone: u8) -> bool {
        let Some(notice) = Notice::decode(bytes) else {
            return false;
        };
        let app = usize::from(notice.app);
        if app >= DOCUMENT_APPS || self.apps[app] & !gone == 0 {
            return false;
        }
        let notices = &mut self.notices[app];
        // A newer right on the same document replaced the older one.
        if let Some(old) = notices
            .iter()
            .position(|n| n.is_some_and(|n| n.object == notice.object))
        {
            notices[old..].rotate_left(1);
            notices[PER_DOMAIN - 1] = None;
        }
        let free = notices.iter_mut().find(|n| n.is_none());
        // The notice names a document of domain 0, so there is a place for each.
        free.is_some_and(|free| {
            *free = Some(notice);
            true
        })
    }
    /// The document apps, one bit for each in init's list of apps.
    pub fn apps(&self) -> u8 {
        self.apps[..FILES].iter().fold(0, |all, app| all | app)
    }
    /// Pass the notices on. `send` gets the place in the list of apps, and says whether
    /// the app has the message. If not, the next call tries again.
    pub fn pass_on(&mut self, gone: u8, mut send: impl FnMut(usize, &[u8]) -> bool) {
        for (notices, bit) in self.notices.iter_mut().zip(self.apps) {
            while let Some(found) = notices[0] {
                if bit & !gone != 0 && !send(bit.trailing_zeros() as usize, &found.encode()) {
                    break;
                }
                notices[0] = None;
                notices.rotate_left(1);
            }
        }
    }
    /// Report every app in `gone`: the service ends its right, drops its
    /// unfinished save and gives it no right again. A failure is tried again
    /// later, so a silent service cannot hold up init. Until then requests that
    /// the app left in the queue still count, and its unfinished save can keep
    /// another app waiting.
    pub fn end_rights(&mut self, gone: u8, now: u64) {
        for (app, bit) in self.apps.into_iter().enumerate() {
            if gone & !self.ended & bit == 0 || now < self.retry {
                continue;
            }
            match self.store.end_grant(OWN, app) {
                Ok(()) => self.ended |= bit,
                Err(_) => self.retry = now + RETRY_TICKS,
            }
        }
    }
    /// The apps whose right init has ended, as bits in its list of apps.
    pub fn ended(&self) -> u8 {
        self.ended
    }
    /// The last flush; the volume accepts no change after it. Every save that
    /// was confirmed is already on the disk, so a failure stops nothing.
    pub fn close(&mut self) -> bool {
        self.store.shutdown(OWN).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc, vec::Vec};
    use volume_core::{wire, Status};

    #[derive(Default)]
    struct Service {
        silent: bool,
        seen: Vec<(u16, u64, u64)>,
    }
    struct Link(Rc<RefCell<Service>>);
    impl Transport for Link {
        fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
            let h = wire::validate_request(request, 7, 1).unwrap();
            let mut service = self.0.borrow_mut();
            service.seen.push((h.operation, h.object, h.aux));
            if service.silent {
                return Err(Status::Unknown);
            }
            Ok(wire::error_reply(&h, 7, Status::Ok, 0))
        }
    }

    #[test]
    fn an_ended_app_loses_its_right_once_and_a_silent_service_delays_nothing() {
        let service = Rc::new(RefCell::new(Service::default()));
        // App 0 of the service is init's app 3, app 1 is init's app 2.
        let store = Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 1 << 2]);
        // The Calculator and an app without documents have no right.
        d.end_rights(0b1_0010, 10);
        assert!(service.borrow().seen.is_empty());
        service.borrow_mut().silent = true;
        d.end_rights(0b1100, 10);
        for now in 11..10 + RETRY_TICKS {
            d.end_rights(0b1100, now);
        }
        let end = |app| (wire::END_GRANT, 8, app);
        assert_eq!((d.ended(), &service.borrow().seen[..]), (0, &[end(0)][..]));
        assert!(!d.close());
        service.borrow_mut().silent = false;
        service.borrow_mut().seen.clear();
        for now in 10 + RETRY_TICKS..20 + RETRY_TICKS {
            d.end_rights(0b1100, now);
        }
        assert!(d.close());
        assert_eq!(d.ended(), 0b1100);
        assert_eq!(
            service.borrow().seen,
            [end(0), end(1), (wire::SHUTDOWN, 8, 0)]
        );
    }

    #[test]
    fn an_app_gets_every_notice_once_and_an_ended_app_gets_none() {
        let store = Client::new(Link(Rc::default()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        let notice = |app, object| {
            let revision = 5;
            Notice {
                app,
                object,
                revision,
            }
            .encode()
        };
        // No app has these numbers in this image, and Sheets ended in the third case.
        assert!(!d.opened(&notice(1, 2), 0));
        assert!(!d.opened(&notice(2, 2), 0));
        assert!(!d.opened(&notice(0, 2), 1 << 3));
        assert!(!d.opened(&[1], 0));
        assert_eq!(d.apps(), 1 << 3);
        d.pass_on(0, |_, _| panic!("nothing to send"));
        // A full queue keeps the notices, one for each document and in their order.
        // Another right on the same document takes the place of its older notice.
        let newer = |object| {
            let mut bytes = notice(0, object);
            bytes[10] = 6;
            bytes
        };
        for object in [2, 4, 0, 1, 3, 5, 6, 7] {
            assert!(d.opened(&notice(0, object), 0));
        }
        assert!(d.opened(&newer(2), 0));
        d.pass_on(0, |_, _| false);
        let mut sent = Vec::new();
        for _ in 0..3 {
            let before = sent.len();
            d.pass_on(0, |place, bytes| {
                let room = sent.len() < before + 5;
                if room {
                    sent.push((place, bytes.to_vec()));
                }
                room
            });
        }
        let mut expected: Vec<_> = [4, 0, 1, 3, 5, 6, 7]
            .map(|object| (3, notice(0, object).to_vec()))
            .into();
        expected.push((3, newer(2).to_vec()));
        assert_eq!(sent, expected);
        // The app ended before it read the notice.
        assert!(d.opened(&notice(0, 2), 0));
        d.pass_on(1 << 3, |_, _| panic!("an ended app reads nothing"));
        d.pass_on(0, |_, _| panic!("the notice is gone"));
    }

    #[test]
    fn the_end_of_files_is_reported_once() {
        let service = Rc::new(RefCell::new(Service::default()));
        let store = Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        for now in 0..3 {
            d.end_rights(1, now);
        }
        let files = (wire::END_GRANT, 8, FILES as u64);
        assert_eq!((d.ended(), &service.borrow().seen[..]), (1, &[files][..]));
    }
}
