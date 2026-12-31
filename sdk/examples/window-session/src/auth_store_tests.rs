//! The client of the record store against a small server that keeps the order of its
//! queue. The real server has its own tests with the same messages.
use super::*;
use nieuw_os_settings_volume_example::{
    proto::REPLY,
    records::{parse_request, REJECTED, STALE},
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, vec, vec::Vec};

#[derive(Default)]
struct Disk {
    sides: [(u64, Vec<u8>); 2],
    partial: Vec<u8>,
    requests: VecDeque<[u8; SIZE]>,
    replies: VecDeque<[u8; SIZE]>,
    /// This status instead of an answer to the next last part of a write.
    lost: Option<u64>,
    /// And to the next read.
    unread: Option<u64>,
    ended: bool,
    full: bool,
}
impl Disk {
    /// Carries out at most `count` requests.
    fn work(&mut self, count: usize) {
        for _ in 0..count {
            let Some(bytes) = self.requests.pop_front() else {
                return;
            };
            let request = parse_request(&bytes).expect("a valid request");
            let mut reply = Message {
                op: request.op | REPLY,
                data: &[],
                ..request
            };
            // The real server takes a write only with data.
            assert_eq!(request.op == OP_WRITE, !request.data.is_empty());
            let side = &mut self.sides[request.side];
            if request.op == OP_READ {
                if let Some(status) = self.unread.take() {
                    reply.status = status;
                } else {
                    let end = side.1.len().min(request.offset + DATA);
                    (reply.revision, reply.total) = (side.0, side.1.len());
                    reply.data = &side.1[request.offset..end];
                }
            } else {
                if request.offset == 0 {
                    self.partial.clear();
                }
                self.partial.extend(request.data);
                if self.partial.len() < request.total {
                    reply.status = TAKEN;
                } else if side.0 != request.revision {
                    reply.status = STALE;
                } else {
                    *side = (side.0 + 1, self.partial.clone());
                    match self.lost.take() {
                        Some(status) => reply.status = status,
                        None => reply.revision += 1,
                    }
                }
            }
            self.replies.push_back(reply.encode());
        }
    }
}
#[derive(Clone, Default)]
struct Link(Rc<RefCell<Disk>>);
impl Queue for Link {
    fn send(&mut self, message: &[u8; SIZE]) -> Result<bool, ()> {
        let mut disk = self.0.borrow_mut();
        if disk.ended {
            return Err(());
        }
        if !disk.full {
            disk.requests.push_back(*message);
        }
        Ok(!disk.full)
    }
    fn receive(&mut self) -> Option<[u8; SIZE]> {
        self.0.borrow_mut().replies.pop_front()
    }
}

fn places() -> [Place; 2] {
    [(); 2].map(|()| Place {
        presence: Presence::Damaged,
        revision: 99,
        bytes: [0; PLACE_MAX],
    })
}
fn load(store: &mut Store<Link>, link: &Link, places: &mut [Place; 2]) -> Result<(), StoreError> {
    for _ in 0..100 {
        if let Some(result) = store.load(places) {
            return result;
        }
        link.0.borrow_mut().work(1);
    }
    panic!("no answer");
}
fn saved(store: &mut Store<Link>, link: &Link) -> Result<(), StoreError> {
    for _ in 0..100 {
        if let Some(result) = store.saved() {
            return result;
        }
        link.0.borrow_mut().work(1);
    }
    panic!("no answer");
}

#[test]
fn an_empty_record_deletes_only_the_place_at_that_revision() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    for place in [0, 1] {
        store.save(place, 0, &[7; DATA]);
        assert_eq!(saved(&mut store, &link), Ok(()));
    }
    for (revision, answer, left) in [
        (0, Err(StoreError::Failed), Presence::Present(DATA)),
        (1, Ok(()), Presence::Absent),
    ] {
        store.save(1, revision, &[]);
        let sent = link.0.borrow().requests.is_empty();
        assert_eq!((sent, saved(&mut store, &link)), (true, answer));
        assert_eq!(load(&mut store, &link, &mut places), Ok(()));
        assert_eq!(
            (places[0].presence, places[1].presence),
            (Presence::Present(DATA), left)
        );
    }
    // The next record names the revision of the deletion.
    assert_eq!(places[1].revision, 2);
    store.save(1, 2, &[8]);
    assert_eq!(saved(&mut store, &link), Ok(()));
}

#[test]
fn a_record_of_every_length_comes_back() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    assert_eq!(load(&mut store, &link, &mut places), Ok(()));
    assert!(places
        .iter()
        .all(|place| (place.presence, place.revision) == (Presence::Absent, 0)));
    for (revision, length) in [1, DATA, DATA + 1, 2 * DATA, PLACE_MAX]
        .into_iter()
        .enumerate()
    {
        let record: Vec<u8> = (0..length).map(|at| (at * 7 + length) as u8).collect();
        store.save(1, revision as u64, &record);
        assert_eq!(saved(&mut store, &link), Ok(()));
        assert_eq!(load(&mut store, &link, &mut places), Ok(()));
        assert_eq!(places[1].presence, Presence::Present(length));
        assert_eq!(places[1].revision, revision as u64 + 1);
        assert!(places[1].bytes[..length] == record);
        assert_eq!(places[0].presence, Presence::Absent);
    }
}

#[test]
fn a_store_that_cannot_answer_is_never_absent() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    for (status, error) in [(FAILED, StoreError::Failed), (NEWER, StoreError::Newer)] {
        link.0.borrow_mut().unread = Some(status);
        assert_eq!(load(&mut store, &link, &mut places), Err(error));
    }
    link.0.borrow_mut().ended = true;
    assert_eq!(store.load(&mut places), Some(Err(StoreError::Failed)));
    assert!(places
        .iter()
        .all(|place| place.presence != Presence::Absent));
    // Without an answer the load waits.
    let mut store = Store::new(Link::default(), 1);
    assert!((0..100).all(|_| store.load(&mut places).is_none()));
}

#[test]
fn a_lost_answer_is_unknown_only_after_a_later_read() {
    for status in [FAILED, PENDING] {
        let link = Link::default();
        let mut store = Store::new(link.clone(), 1);
        link.0.borrow_mut().lost = Some(UNCERTAIN);
        store.save(0, 0, &[5; 10]);
        assert_eq!(store.saved(), None);
        link.0.borrow_mut().work(1);
        // The answer was that nobody knows: that is no answer yet. The read goes out in the
        // turn after it.
        assert_eq!(store.saved(), None);
        assert_eq!(store.saved(), None);
        link.0.borrow_mut().unread = Some(status);
        link.0.borrow_mut().work(1);
        assert_eq!(store.saved(), None);
        let mut places = places();
        assert!(store.load(&mut places).is_none());
        link.0.borrow_mut().work(1);
        assert_eq!(store.saved(), Some(Err(StoreError::Unknown)));
        assert_eq!(load(&mut store, &link, &mut places), Ok(()));
        assert_eq!(places[0].presence, Presence::Present(10));
    }
}

#[test]
fn a_save_whose_store_ended_has_no_answer_and_a_refused_one_stored_nothing() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    store.save(0, 3, &[5; 10]);
    assert_eq!(saved(&mut store, &link), Err(StoreError::Failed));

    // Sent as a whole: the volume can still carry it out.
    store.save(0, 0, &[5; 10]);
    assert_eq!(store.saved(), None);
    link.0.borrow_mut().ended = true;
    let mut places = places();
    assert!((0..100).all(|_| store.saved().is_none() && store.load(&mut places).is_none()));

    // Only a part was sent: nothing is stored.
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    store.save(0, 0, &[5; DATA + 1]);
    assert_eq!(store.saved(), None);
    link.0.borrow_mut().work(1);
    link.0.borrow_mut().ended = true;
    assert_eq!(store.saved(), None);
    assert_eq!(store.saved(), Some(Err(StoreError::Failed)));
}

#[test]
fn a_full_queue_and_an_old_answer_change_nothing() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    link.0.borrow_mut().full = true;
    assert!(store.load(&mut places).is_none());
    link.0.borrow_mut().full = false;
    let old = Message {
        op: OP_READ | REPLY,
        id: 1,
        epoch: 0,
        status: REJECTED,
        side: 0,
        revision: 0,
        total: 0,
        offset: 0,
        data: &[],
    };
    link.0.borrow_mut().replies.push_back(old.encode());
    assert_eq!(load(&mut store, &link, &mut places), Ok(()));
}

#[test]
fn a_pending_initial_read_restarts_both_sides_without_replacing_the_channel() {
    for existing in [false, true] {
        let link = Link::default();
        if existing {
            link.0.borrow_mut().sides[1] = (2, vec![7; DATA + 1]);
        }
        let mut store = Store::new(link.clone(), 1);
        let mut places = places();
        link.0.borrow_mut().unread = Some(PENDING);
        assert_eq!(
            load(&mut store, &link, &mut places),
            Err(StoreError::Pending)
        );
        assert!(places
            .iter()
            .all(|place| place.presence == Presence::Damaged));
        assert_eq!(load(&mut store, &link, &mut places), Ok(()));
        assert_eq!(places[0].presence, Presence::Absent);
        assert_eq!(
            places[1].presence,
            if existing {
                Presence::Present(DATA + 1)
            } else {
                Presence::Absent
            }
        );
    }
}

#[test]
fn pending_on_the_second_side_does_not_finish_a_partial_load() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    assert_eq!(store.load(&mut places), None);
    link.0.borrow_mut().work(1);
    assert_eq!(store.load(&mut places), None);
    link.0.borrow_mut().unread = Some(PENDING);
    link.0.borrow_mut().work(1);
    assert_eq!(store.load(&mut places), Some(Err(StoreError::Pending)));
    // The next attempt must read side zero again, including a newly stored record.
    link.0.borrow_mut().sides[0] = (1, vec![9]);
    assert_eq!(load(&mut store, &link, &mut places), Ok(()));
    assert_eq!(places[0].presence, Presence::Present(1));
    assert_eq!(places[0].bytes[0], 9);
}

#[test]
fn a_malformed_read_reply_does_not_supply_absence() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    assert_eq!(store.load(&mut places), None);
    link.0.borrow_mut().unread = Some(99);
    link.0.borrow_mut().work(1);
    assert_eq!(store.load(&mut places), Some(Err(StoreError::Failed)));
    assert!(places
        .iter()
        .all(|place| place.presence == Presence::Damaged));
}

#[test]
fn a_malformed_late_reply_does_not_fail_the_current_read() {
    let link = Link::default();
    let mut store = Store::new(link.clone(), 1);
    let mut places = places();
    assert_eq!(store.load(&mut places), None);
    let request = link.0.borrow().requests[0];
    let mut late = request;
    late[8..16].copy_from_slice(&0u64.to_le_bytes());
    link.0.borrow_mut().replies.push_back(late);
    assert_eq!(store.load(&mut places), None);
    assert_eq!(load(&mut store, &link, &mut places), Ok(()));
}
