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
    /// Started again, but the service has not confirmed its new process yet.
    unknown: u8,
    retry: u64,
    /// The notices for each document app, oldest first, until the app has them. It
    /// can hold a right on two documents, and gives back what it does not use.
    notices: [[Option<Notice>; 2]; DOCUMENT_APPS],
    held: Option<(u8, u64)>,
    /// Rights to end while their app goes on, until the service has heard it.
    ending: [Option<Notice>; 2],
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
            unknown: 0,
            retry: 0,
            notices: [[None; 2]; DOCUMENT_APPS],
            held: None,
            ending: [None; 2],
        }
    }
    /// The kernel replaced the volume service. The new one knows no right and no end.
    pub fn rebind(&mut self, store: Client<T>) {
        // The new manifest already names every live process. Replaying a lost
        // STARTED for a process that has since ended would block its END_GRANT.
        self.unknown = 0;
        (self.store, self.ended, self.retry) = (store, 0, 0);
        self.ending = [None; 2];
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
        // A new grant from Files already replaced the old binding. A delayed
        // END_GRANT cannot distinguish them even if the revision stayed the same.
        if !notice.again {
            for ending in &mut self.ending {
                ending.take_if(|old| old.app == notice.app && old.object == notice.object);
            }
        }
        // A newer right on the same document replaced the older one.
        // shortcut: a third notice drops the first, whose right then lasts until the app
        // ends; possible only when a document is deleted before the app hears of it.
        let [first, second] = &mut self.notices[app];
        let same = |held: &Option<Notice>| held.is_some_and(|held| held.object == notice.object);
        if same(first) || second.is_some() && !same(second) {
            *first = second.take();
        }
        *if first.is_none() { first } else { second } = Some(notice);
        true
    }
    /// A question must not grant a replacement while a named end can still run.
    pub fn can_ask(&self) -> bool {
        self.ending.iter().all(Option::is_none)
    }
    /// Nobody waits for this right any more: end it with the next `end_rights`. The app
    /// does not hear of it, also when its notice was waiting.
    pub fn end_right(&mut self, right: Notice) {
        for notice in self.notices.iter_mut().flatten() {
            notice.take_if(|n| {
                (n.app, n.object, n.revision) == (right.app, right.object, right.revision)
            });
        }
        for notices in &mut self.notices {
            notices.sort_unstable_by_key(Option::is_none);
        }
        // shortcut: a third one before the service answers waits for the end of the app;
        // init has one question at a time.
        if let Some(free) = self.ending.iter_mut().find(|e| e.is_none()) {
            *free = Some(right);
        }
    }
    /// The document apps, one bit for each in init's list of apps.
    pub fn apps(&self) -> u8 {
        self.apps[..FILES].iter().fold(0, |all, app| all | app)
    }
    /// The number of the document app at this place in init's list of apps.
    pub fn app(&self, place: usize) -> Option<u8> {
        let app = self.apps[..FILES]
            .iter()
            .position(|bit| u32::from(*bit).checked_shr(place as u32) == Some(1))?;
        Some(app as u8)
    }
    /// Only the registered Sheets process may confirm its current object to Files.
    pub fn confirm(&mut self, sender: Option<usize>, bytes: &[u8], gone: u8) -> bool {
        let sheets = self.apps[0];
        if sheets == 0
            || sender != Some(sheets.trailing_zeros() as usize)
            || gone & (sheets | 1) != 0
        {
            return false;
        }
        let Some(held) = volume_core::notice::confirmation(bytes) else {
            return false;
        };
        self.held = Some(held);
        true
    }
    /// Pass the notices on. `send` gets the place in the list of apps, and says whether
    /// the app has the message. If not, the next call tries again.
    pub fn pass_on(&mut self, gone: u8, mut send: impl FnMut(usize, &[u8]) -> bool) {
        if let Some((object, epoch)) = self.held {
            if gone & (self.apps[0] | 1) != 0 || send(0, &volume_core::notice::held(object, epoch))
            {
                self.held = None;
            }
        }
        for (notices, bit) in self.notices.iter_mut().zip(self.apps) {
            while let Some(found) = notices[0] {
                if bit & !gone != 0 && !send(bit.trailing_zeros() as usize, &found.encode()) {
                    break;
                }
                *notices = [notices[1], None];
            }
        }
    }
    /// Report every app in `gone`: the service ends its right, drops its
    /// unfinished save and gives it no right again. A failure is tried again
    /// later, so a silent service cannot hold up init. Until then requests that
    /// the app left in the queue still count, and its unfinished save can keep
    /// another app waiting.
    pub fn end_rights(&mut self, gone: u8, now: u64) {
        for ending in &mut self.ending {
            let Some(right) = ending.filter(|_| now >= self.retry) else {
                continue;
            };
            let app = usize::from(right.app);
            match self.store.end_right(OWN, app, right.object, right.revision) {
                Ok(()) => *ending = None,
                Err(_) => self.retry = now + RETRY_TICKS,
            }
        }
        for (app, bit) in self.apps.into_iter().enumerate() {
            if now < self.retry {
                continue;
            }
            // First, because an end that is reported before it would count for nobody.
            if self.unknown & bit != 0 {
                if self.store.started(OWN, app).is_err() {
                    self.retry = now + RETRY_TICKS;
                    continue;
                }
                self.unknown &= !bit;
            }
            if gone & !self.ended & bit == 0 {
                continue;
            }
            match self.store.end_grant(OWN, app) {
                Ok(()) => self.ended |= bit,
                Err(_) => self.retry = now + RETRY_TICKS,
            }
        }
    }
    /// The kernel started a new process for the app with this bit. Tell the service before
    /// the app begins. A silent service hears it later from `end_rights`; until then it
    /// answers nothing that the app asks.
    pub fn started(&mut self, bit: u8, now: u64) {
        if self.apps.contains(&bit) {
            self.ended &= !bit;
            self.unknown |= bit;
            self.retry = now;
            self.end_rights(0, now);
        }
    }
    /// The apps whose right init has ended, as bits in its list of apps.
    pub fn ended(&self) -> u8 {
        self.ended
    }
    /// Whether the right of the old process of this app has ended, or it never had one.
    pub fn is_free(&self, bit: u8) -> bool {
        !self.apps.contains(&bit) || self.ended & bit != 0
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

    #[test]
    fn a_new_process_waits_for_the_end_of_the_old_right() {
        let service = Rc::new(RefCell::new(Service::default()));
        let mut documents = Documents::new(
            Client::new(Link(service.clone()), 7, 1),
            core::array::from_fn(|app| if app == 0 { 2 } else { 0 }),
        );
        // Bit 4 is an app without a document.
        assert!(!documents.is_free(2) && documents.is_free(4));
        documents.end_rights(2, 0);
        assert!(documents.is_free(2));
        documents.started(2, 1);
        assert!(!documents.is_free(2));
        documents.end_rights(2, 1);
        assert_eq!(service.borrow().seen.len(), 3);
    }

    #[test]
    fn a_new_volume_service_hears_every_end_again() {
        let old = Rc::new(RefCell::new(Service::default()));
        let link = |service: &Rc<RefCell<Service>>| Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(link(&old), [2, 0]);
        d.end_rights(2, 0);
        old.borrow_mut().silent = true;
        d.end_rights(3, 1);
        let new = Rc::new(RefCell::new(Service::default()));
        d.rebind(link(&new));
        assert!(!d.is_free(2));
        // At once, although the old service was silent.
        d.end_rights(3, 2);
        assert_eq!((d.ended(), new.borrow().seen.len()), (3, 2));
    }

    #[test]
    fn a_replacement_does_not_wait_for_a_process_absent_from_its_manifest() {
        let old = Rc::new(RefCell::new(Service::default()));
        let link = |service: &Rc<RefCell<Service>>| Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(link(&old), [2, 0]);
        d.end_rights(2, 0);
        old.borrow_mut().silent = true;
        d.started(2, 1);
        // Both the app and the old service ended before the acknowledgement.
        let new = Rc::new(RefCell::new(Service::default()));
        d.rebind(link(&new));
        d.end_rights(2, 2);
        assert_eq!(new.borrow().seen, [(wire::END_GRANT, 8, 0)]);
        assert!(d.is_free(2));
    }

    #[derive(Default)]
    struct Service {
        silent: bool,
        seen: Vec<(u16, u64, u64)>,
        /// The document and the revision of the last request.
        named: Option<(u32, u64)>,
    }
    struct Link(Rc<RefCell<Service>>);
    impl Transport for Link {
        fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
            let h = wire::validate_request(request, 7, 1).unwrap();
            let mut service = self.0.borrow_mut();
            service.seen.push((h.operation, h.object, h.aux));
            service.named = Some((h.count, h.revision));
            if service.silent {
                return Err(Status::Unknown);
            }
            let mut reply = wire::Header::new(h.operation, h.request_id, 7, h.object);
            reply.revision = h.revision;
            Ok(wire::encode(&reply, &[]))
        }
    }

    #[test]
    fn an_ended_app_loses_its_right_once_and_a_silent_service_delays_nothing() {
        let service = Rc::new(RefCell::new(Service::default()));
        // App 0 of the service is init's app 3, app 1 is init's app 2.
        let store = Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 1 << 2]);
        let app = |place| d.app(place);
        assert_eq!([2, 3].map(app), [Some(1), Some(0)]);
        assert_eq!([0, 1, 4, 8, 99].map(app), [None; 5]);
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
    fn only_sheets_can_confirm_an_open_table_to_files() {
        let store = Client::new(Link(Rc::default()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        let held = volume_core::notice::held(1, 7);
        assert!(!d.confirm(Some(2), &held, 0));
        assert!(!d.confirm(Some(3), &held, 8));
        assert!(!d.confirm(Some(3), &held, 1));
        assert!(!d.confirm(Some(3), &volume_core::notice::held(PER_DOMAIN as u8, 7), 0));
        assert!(!d.confirm(Some(3), &volume_core::notice::held(1, 0), 0));
        assert!(!d.confirm(Some(3), &[5], 0));
        assert!(d.confirm(Some(3), &held, 0));
        d.pass_on(0, |_, _| false);
        let mut seen = Vec::new();
        d.pass_on(0, |to, body| {
            seen.push((to, body.to_vec()));
            true
        });
        assert_eq!(seen, [(0, held.to_vec())]);
        d.pass_on(0, |_, _| panic!());
    }

    #[test]
    fn only_the_current_table_reaches_files_after_backpressure() {
        let store = Client::new(Link(Rc::default()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        assert!(d.confirm(Some(3), &volume_core::notice::held(1, 7), 0));
        d.pass_on(0, |_, _| false);
        let latest = volume_core::notice::held(2, 8);
        assert!(d.confirm(Some(3), &latest, 0));
        let mut seen = Vec::new();
        d.pass_on(0, |to, body| {
            seen.push((to, body.to_vec()));
            true
        });
        assert_eq!(seen, [(0, latest.to_vec())]);
        d.pass_on(0, |_, _| panic!());
    }

    #[test]
    fn an_app_gets_each_notice_once_and_an_ended_app_gets_none() {
        let store = Client::new(Link(Rc::default()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        let notice = |app, object| {
            let revision = 5;
            Notice {
                app,
                object,
                revision,
                again: false,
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
        // A full queue keeps the notices of both documents; the last one opened is last.
        for object in [2, 4, 4, 2] {
            assert!(d.opened(&notice(0, object), 0));
            d.pass_on(0, |_, _| false);
        }
        let mut sent = Vec::new();
        for _ in 0..2 {
            d.pass_on(0, |place, bytes| {
                sent.push((place, bytes.to_vec()));
                true
            });
        }
        assert_eq!(sent, [4, 2].map(|object| (3, notice(0, object).to_vec())));
        // The app ended before it read the notice.
        assert!(d.opened(&notice(0, 2), 0));
        d.pass_on(1 << 3, |_, _| panic!("an ended app reads nothing"));
        d.pass_on(0, |_, _| panic!("the notice is gone"));
    }

    #[test]
    fn a_replacement_does_not_inherit_the_cancelled_rights_retry() {
        let service = Rc::new(RefCell::new(Service::default()));
        let mut d = Documents::new(Client::new(Link(service.clone()), 7, 1), [1 << 3, 0]);
        let right = Notice {
            app: 0,
            object: 2,
            revision: 5,
            again: false,
        };
        d.end_right(right);
        service.borrow_mut().silent = true;
        d.end_rights(0, 10);
        assert_eq!(service.borrow().seen.len(), 1);
        assert!(!d.can_ask());
        service.borrow_mut().silent = false;
        assert!(d.opened(&right.encode(), 0));
        assert!(d.can_ask());
        d.end_rights(0, 10 + RETRY_TICKS);
        assert_eq!(service.borrow().seen.len(), 1);
    }

    #[test]
    fn one_right_ends_while_its_app_goes_on() {
        let service = Rc::new(RefCell::new(Service::default()));
        let mut d = Documents::new(Client::new(Link(service.clone()), 7, 1), [1 << 3, 0]);
        let right = |object| Notice {
            app: 0,
            object,
            revision: 5,
            again: false,
        };
        for object in [2, 4] {
            assert!(d.opened(&right(object).encode(), 0));
        }
        d.end_right(right(2));
        // The app does not hear of it, and the other document is next.
        let mut sent = Vec::new();
        d.pass_on(0, |_, bytes| {
            sent.push(bytes.to_vec());
            true
        });
        assert_eq!(sent, [right(4).encode().to_vec()]);
        // A silent service hears it later, once.
        service.borrow_mut().silent = true;
        d.end_rights(0, 10);
        service.borrow_mut().silent = false;
        service.borrow_mut().seen.clear();
        for now in 11..11 + 2 * RETRY_TICKS {
            d.end_rights(0, now);
        }
        assert_eq!(service.borrow().seen, [(wire::END_GRANT, 8, 0)]);
        assert_eq!(service.borrow().named, Some((3, 5)));
        assert_eq!(d.ended(), 0);
        // A new service has no rights.
        d.end_right(right(2));
        let new = Rc::new(RefCell::new(Service::default()));
        d.rebind(Client::new(Link(new.clone()), 7, 1));
        d.end_rights(0, 100);
        assert!(new.borrow().seen.is_empty());
    }

    #[test]
    fn the_end_of_each_files_process_is_reported_once() {
        let service = Rc::new(RefCell::new(Service::default()));
        let store = Client::new(Link(service.clone()), 7, 1);
        let mut d = Documents::new(store, [1 << 3, 0]);
        for now in 0..3 {
            d.end_rights(1, now);
        }
        let files = (wire::END_GRANT, 8, FILES as u64);
        assert_eq!((d.ended(), &service.borrow().seen[..]), (1, &[files][..]));
        // It starts again while the service is silent, and ends at once. The service hears
        // of the start first, and of each end once.
        service.borrow_mut().silent = true;
        d.started(1, 3);
        assert!(d.ended() == 0 && !d.is_free(1));
        service.borrow_mut().silent = false;
        service.borrow_mut().seen.clear();
        for now in 4..4 + 2 * RETRY_TICKS {
            d.end_rights(1, now);
        }
        let started = (wire::STARTED, 8, FILES as u64);
        assert_eq!(service.borrow().seen, [started, files]);
        assert!(d.is_free(1));
        // The Calculator has nothing at the volume service.
        d.started(1 << 1, 0);
        assert_eq!(service.borrow().seen.len(), 2);
    }
}
