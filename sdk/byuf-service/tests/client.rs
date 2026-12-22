//! The client of Files against the real service.
#[path = "../../byuf-project/tests/common/mod.rs"]
mod common;

use byuf_client::{wire, wire::Status, Client, Error};
use byuf_service::Service;
use common::{broker, document_in, random, Host, Memory, Noise, Port, Shared};
use keyring_core::Service as Keys;
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint, Transport,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use volume_core::{
    service::Service as VolumeService,
    table::{self, Table},
    MAX_LENGTH, PROJECT_DOMAIN, SECTOR, VOLUME_SECTORS_V5,
};

const FILES: u64 = 7;
const SHELL: u64 = 8;
const SERVICE: u64 = 9;
const PNG: &[u8] = include_bytes!("../../byuf-project/tests/pixel.png");

/// How the service misbehaves after it handled a request.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    Healthy,
    /// It never answers.
    Silent,
    /// The kernel reports an ended process, on sending or on receiving.
    EndedOnSend,
    EndedOnReceive,
    /// Its queue stays full.
    Full,
    Sender,
    Tag,
    Request,
    Operation,
    Status,
    Short,
    /// READ announces less than it sends, or sends nothing.
    Total,
    /// READ announces less in a later frame than it already sent.
    Shrinks,
    /// Only the reply to the last request of a change is lost.
    LosesChange,
    Empty,
}
type Rng = Box<dyn FnMut(&mut [u8]) -> Result<(), baryon_format::Error>>;
struct Link<'a> {
    service: Service<'a, Port, Port>,
    rng: Rng,
    replies: VecDeque<Received>,
    fault: Fault,
    /// Replies of another process that arrive before the next reply.
    foreign: usize,
    /// Requests that reached the service.
    handled: usize,
}
#[derive(Clone)]
struct Wire<'a>(Rc<RefCell<Link<'a>>>);

fn frame(sender: u64, tag: u64, payload: &[u8]) -> Received {
    let mut m = capability_core::Message::new();
    m.sender_pid = sender;
    m.tag = tag;
    m.len = payload.len() as u32;
    m.data[..payload.len()].copy_from_slice(payload);
    Received::from_bytes(m.encode(), payload.len() as u64).unwrap()
}
fn payload(out: &Outgoing) -> Vec<u8> {
    let m = capability_core::Message::decode(out.as_bytes()).unwrap();
    m.data[..m.len as usize].to_vec()
}
impl Transport for Wire<'_> {
    fn send(&mut self, _: SendEndpoint, out: &Outgoing) -> Result<(), RuntimeError> {
        let l = &mut *self.0.borrow_mut();
        match l.fault {
            Fault::Full => return Err(RuntimeError::Kernel(-8)),
            Fault::EndedOnSend => return Err(RuntimeError::Kernel(-10)),
            _ => {}
        }
        l.handled += 1;
        let reply = l
            .service
            .handle(&frame(FILES, wire::TAG, &payload(out)), &mut l.rng)
            .unwrap();
        let mut b = payload(&reply);
        let (mut sender, mut tag) = (SERVICE, wire::TAG);
        match l.fault {
            Fault::Sender => sender = SHELL,
            Fault::Tag => tag ^= 1,
            Fault::Operation => b[0] ^= 1,
            Fault::Status => b[2] = 200,
            Fault::Request => b[4] ^= 1,
            Fault::Short => b.truncate(wire::HEADER - 1),
            Fault::Total => b[32..36].copy_from_slice(&1u32.to_le_bytes()),
            Fault::Empty => b.truncate(wire::HEADER),
            Fault::Shrinks if l.handled > 1 => b[32..36].copy_from_slice(&1u32.to_le_bytes()),
            _ => {}
        }
        for _ in 0..std::mem::take(&mut l.foreign) {
            l.replies.push_back(frame(SHELL, 1, b"late"));
        }
        let change = !matches!(b[0], wire::op::PUT | wire::op::LIST);
        if l.fault != Fault::Silent && !(l.fault == Fault::LosesChange && change) {
            l.replies.push_back(frame(sender, tag, &b));
        }
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let l = &mut *self.0.borrow_mut();
        if l.fault == Fault::EndedOnReceive {
            return Err(RuntimeError::Kernel(-9));
        }
        l.replies.pop_front().ok_or(RuntimeError::Kernel(-8))
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}

fn run(test: impl FnOnce(&mut Client<Wire>, &Wire)) {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS_V5 as usize]);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..3 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    let host: Shared = Rc::new(RefCell::new(Host {
        keys,
        volume: VolumeService::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        break_token: false,
        lose_commit_reply: false,
        ticks: 0,
        tick: 2,
    }));
    let mut mem: [Vec<u8>; 3] = std::array::from_fn(|_| vec![0; MAX_LENGTH]);
    let doc = document_in(&host, &mut mem, PROJECT_DOMAIN);
    let link = Wire(Rc::new(RefCell::new(Link {
        service: Service::new(FILES, SHELL, 1, true, broker(&host, Some(0), Some(2)), doc),
        rng: Box::new(random(&host)),
        replies: VecDeque::new(),
        fault: Fault::Healthy,
        foreign: 0,
        handled: 0,
    })));
    let mut client = Client::new(link.clone(), SERVICE, common::send(), common::receive(), 10);
    test(&mut client, &link);
}
fn approve(link: &Wire, object: u64, revision: u64, version: u64) {
    let h = wire::Header {
        op: wire::op::APPROVE_RESTORE,
        object,
        revision,
        version,
        ..Default::default()
    };
    let l = &mut *link.0.borrow_mut();
    let out = l
        .service
        .handle(&frame(SHELL, wire::TAG, &h.encode()), &mut l.rng);
    assert_eq!(payload(&out.unwrap())[2], 0);
}
fn refused<T>(s: Status) -> Result<T, Error> {
    Err(Error::Refused(s))
}

#[test]
fn files_can_do_everything_with_a_project() {
    run(|c, link| {
        let mut out = vec![0; 70_000];
        assert_eq!(c.list(24), Ok(None));
        assert_eq!(c.open(24), refused(Status::Missing));
        assert_eq!(c.save("x", None), refused(Status::Stale));
        assert_eq!(c.create(24, "Orchard"), Ok(0));
        assert_eq!(c.open_project(), Some((24, 0)));
        // More than one frame, exactly one frame, one more, and nothing.
        let long = "Größe ".repeat(5000);
        assert_eq!(c.save(&long, Some(PNG)), Ok(1));
        for (i, n) in [wire::DATA, wire::DATA + 1, 0].into_iter().enumerate() {
            let text = "a".repeat(n);
            assert_eq!(c.save(&text, None), Ok(i as u64 + 2));
            assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(n));
            assert_eq!(&out[..n], text.as_bytes());
        }
        let n = c.read(wire::part::PNG, &mut out).unwrap();
        assert_eq!(&out[..n], PNG);
        assert_eq!(
            c.read(wire::part::PNG, &mut out[..n - 1]),
            Err(Error::TooLarge)
        );
        assert_eq!(c.search("a"), Ok(false));
        let e = c.list(24).unwrap().unwrap();
        assert_eq!((e.object, e.revision, e.version), (24, 4, 4));
        assert_eq!(
            (e.name(), e.state),
            (&b"Orchard.byuf"[..], wire::state::OPEN)
        );
        assert_eq!(e.listed.retained, [3, 2]);
        assert!(e.stored > 2048);

        // An older version, after the user confirmed it.
        assert_eq!(c.restore(2), refused(Status::NotApproved));
        approve(link, 24, 4, 2);
        assert_eq!(c.restore(2), Ok(5));
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(wire::DATA));
        assert_eq!(c.search(&"a".repeat(wire::DATA)), Ok(true));
        c.close();
        assert_eq!(c.open_project(), None);

        assert_eq!(c.rename(24, 5, "Pears"), Ok(6));
        assert_eq!(c.trash(24, 5), refused(Status::Stale));
        assert_eq!(c.trash(24, 6), Ok(7));
        assert_eq!(c.untrash(24, 7), Ok(8));
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Ok(wire::DATA));
        c.close();
        assert_eq!(c.trash(24, 8), Ok(9));
        assert_eq!(c.purge(24, 9), Ok(10));
        assert_eq!(c.list(24), Ok(None));
        // Closing twice, or without a project, asks the service nothing.
        let before = link.0.borrow().handled;
        c.close();
        assert_eq!(link.0.borrow().handled, before);
    });
}

#[test]
fn a_service_that_fails_is_reported_once_and_never_asked_again() {
    use Fault::*;
    for fault in [
        Silent,
        EndedOnSend,
        EndedOnReceive,
        Sender,
        Tag,
        Request,
        Operation,
        Status,
        Short,
    ] {
        run(|c, link| {
            c.create(24, "Orchard").unwrap();
            c.save("one", None).unwrap();
            link.0.borrow_mut().fault = fault;
            assert_eq!(c.list(25), Err(Error::Gone));
            assert_eq!(c.open_project(), None);
            // Also when it seems to work again: its state is unknown.
            link.0.borrow_mut().fault = Healthy;
            let handled = link.0.borrow().handled;
            assert_eq!(c.list(24), Err(Error::Gone));
            assert_eq!(c.open(24), Err(Error::Gone));
            c.close();
            assert_eq!(link.0.borrow().handled, handled);
        });
    }
    // Nothing was sent, so the project stays open and a retry is safe.
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        c.save("one", None).unwrap();
        link.0.borrow_mut().fault = Full;
        assert_eq!(c.list(24), refused(wire::Status::Busy));
        link.0.borrow_mut().fault = Healthy;
        assert_eq!(c.save("two", None), Ok(2));
    });
    // A read never writes past what was announced, and never loops.
    for fault in [Total, Empty] {
        run(|c, link| {
            c.create(24, "Orchard").unwrap();
            c.save("three", None).unwrap();
            link.0.borrow_mut().fault = fault;
            let mut out = [0; 64];
            assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Err(Error::Gone));
            assert_eq!(out, [0; 64]);
        });
    }
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        c.save(&"a".repeat(3 * wire::DATA), None).unwrap();
        let mut l = link.0.borrow_mut();
        (l.fault, l.handled) = (Shrinks, 0);
        drop(l);
        let mut out = vec![0; 3 * wire::DATA];
        assert_eq!(c.read(wire::part::MARKDOWN, &mut out), Err(Error::Gone));
    });
}

#[test]
fn a_change_without_a_reply_is_uncertain() {
    type Change = fn(&mut Client<Wire>) -> Result<u64, Error>;
    let changes: [Change; 7] = [
        |c| c.rename(25, 1, "Pears"),
        |c| c.trash(25, 1),
        |c| c.purge(26, 2),
        |c| c.restore(1),
        |c| c.save("two", None),
        |c| c.untrash(26, 2),
        |c| c.recover(25, 1, 1),
    ];
    for change in changes {
        run(|c, link| {
            for object in [25, 26, 24] {
                c.create(object, "Orchard").unwrap();
                c.save("one", None).unwrap();
                if object != 24 {
                    c.close();
                }
            }
            c.trash(26, 1).unwrap();
            link.0.borrow_mut().fault = Fault::LosesChange;
            assert_eq!(change(c), refused(Status::Uncertain));
            assert_eq!(c.list(24), Err(Error::Gone));
        });
    }
    // A save fails before its last request when the service ends earlier.
    run(|c, link| {
        c.create(24, "Orchard").unwrap();
        link.0.borrow_mut().fault = Fault::Silent;
        assert_eq!(c.save("one", None), Err(Error::Gone));
    });
}

/// Files owns one endpoint for the replies of two services.
#[test]
fn a_late_reply_of_another_process_is_dropped() {
    run(|c, link| {
        for foreign in [1, 3] {
            link.0.borrow_mut().foreign = foreign;
            assert_eq!(c.list(24), Ok(None));
        }
        // Not without end: the budget of this client is ten polls.
        link.0.borrow_mut().foreign = 10;
        assert_eq!(c.list(24), Err(Error::Gone));
    });
}

#[test]
fn every_status_has_its_own_code() {
    let known = (0..=u8::MAX).filter_map(|code| Some((code, Status::from_code(code)?)));
    let mut count = 0;
    for (code, status) in known {
        assert_eq!(status as u8, code);
        count += 1;
    }
    assert_eq!(count, Status::Occupied as usize + 1);
}

#[test]
fn without_a_service_nothing_is_sent() {
    run(|_, link| {
        let mut c = Client::new(link.clone(), 0, common::send(), common::receive(), 10);
        assert_eq!(c.list(24), Err(Error::Gone));
        assert_eq!(link.0.borrow().handled, 0);
    });
}
