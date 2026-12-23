//! Init's part of the document apps (ADR-OPEN-DOCUMENT-20261222): it ends the
//! right of an app that has ended, and closes the volume before the power goes
//! off. Files gives the rights; init cannot give one.
use volume_core::{
    client::{Client, Transport},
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
    /// For each document app its bit in init's list of apps; 0: no such app.
    apps: [u8; DOCUMENT_APPS],
    ended: u8,
    retry: u64,
}
impl<T: Transport> Documents<T> {
    pub fn new(store: Client<T>, apps: [u8; DOCUMENT_APPS]) -> Self {
        Self {
            store,
            apps,
            ended: 0,
            retry: 0,
        }
    }
    /// End the right of every app in `gone`. A failure is tried again later, so
    /// a silent service cannot hold up init. Until then the right helps nobody:
    /// it belongs to a process number that is never used again.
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
        // Files, the Calculator and an app without documents have no right.
        d.end_rights(0b1_0011, 10);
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
}
