#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TEST fixture of kernel feature test-window-session-documents
//! (tools/run_window_documents.py). It runs in the place of Files and of both
//! document apps, on the links that the product gets from window_documents.rs.
//! The first app is hostile: it tries everything outside its right, and then
//! fills the queue of the apps without reading an answer. The second app never
//! reports ready to init, and ends during a save. Files must keep working, and
//! init must end that right and close the volume. The kernel only shows each
//! process how far the others are.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("document-probe is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../window-session/src/init_link.rs"]
mod link;
mod support;

use link::{Link, Volume};
use nieuw_os_sdk_runtime::{
    native, Capability, Handle, Outgoing, ReceiveEndpoint, Rights, SendEndpoint,
};
use volume_core::{
    client::Client,
    wire::{self, Header, ListEntry},
    Status, PER_DOMAIN,
};

/// Tag of the messages between init and an app.
const CONTROL: u64 = 0x5359_5354_454d_0001;
/// Longest wait for one answer.
const TICKS: u64 = 3000;
const LENGTHS: [usize; 3] = [5000, 300, 700];
const NAME: &[u8] = b"document";
/// Own words: progress, the line of a failed check, and two numbers.
const PROGRESS: u64 = 480;
const FAILED: u64 = 488;
const FIRST_NUMBER: u64 = 496;
const SECOND_NUMBER: u64 = 504;
/// Kernel words: the progress of Files and of both apps, then init's result.
const OTHERS: u64 = 800;
const CLOSED: u64 = 824;

fn fail(line: u32) -> ! {
    support::put(FAILED, u64::from(line));
    loop {
        let _ = native::yield_now();
    }
}
macro_rules! check {
    ($condition:expr) => {
        if !$condition {
            fail(line!())
        }
    };
}
fn tick() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(line!()))
}
fn handle(at: u64) -> Handle {
    Handle::from_raw(support::word(at)).unwrap_or_else(|_| fail(line!()))
}
fn wait(at: u64, least: u64) {
    while support::word(at) < least {
        let _ = native::yield_now();
    }
}
/// Returns once the kernel has seen it, so an app that ends reports it too.
fn done(role: u64, step: u64) {
    support::put(PROGRESS, step);
    wait(OTHERS + 8 * role, step);
}

fn ready() {
    let ready = Outgoing::new(CONTROL, &[1]).unwrap_or_else(|_| fail(line!()));
    let init = SendEndpoint::from_handle(handle(88));
    check!(native::send(init, &ready).is_ok());
}

struct Documents {
    client: Client<Volume>,
    epoch: u64,
    request: u64,
}
impl Documents {
    fn new(link: Link, epoch: u64) -> Self {
        Self {
            client: Client::new(Volume(link), epoch, 1),
            epoch,
            request: 1 << 32,
        }
    }
    /// Any request, also one that a normal client never sends.
    fn ask(&mut self, operation: u16, object: u64, revision: u64, aux: u64, count: u32) -> Status {
        self.request += 1;
        let mut header = Header::new(operation, self.request, self.epoch, object);
        (header.revision, header.aux, header.count) = (revision, aux, count);
        match self.client.exchange(&header, &[]) {
            Ok((reply, _)) => Status::from_code(i64::from(reply.status)),
            Err(error) => error,
        }
    }
    fn save(&mut self, object: u64, expected: u64) -> Result<(), Status> {
        let length = LENGTHS[object as usize];
        self.client
            .write(object, expected, NAME, length, |at, out| {
                for (index, value) in out.iter_mut().enumerate() {
                    *value = byte(object, expected + 1, at + index);
                }
            })
            .map(|_| ())
    }
    /// The stored document is exactly the fixture of `revision`.
    fn holds(&mut self, object: u64, revision: u64) -> bool {
        let length = LENGTHS[object as usize];
        let Ok(stat) = self.client.stat(object) else {
            return false;
        };
        let mut same = (stat.revision, stat.length) == (revision, length);
        let read = self.client.read(object, revision, length, |at, bytes| {
            for (index, value) in bytes.iter().enumerate() {
                same &= *value == byte(object, revision, at + index);
            }
        });
        same && read == Ok(length)
    }
    /// Neither reading nor saving `object` is possible.
    fn refused(&mut self, object: u64, revision: u64) -> bool {
        let read = self.client.read(object, revision, 1, |_, _| {});
        matches!(self.client.stat(object), Err((Status::Access, 0)))
            && read == Err(Status::Access)
            && self.save(object, revision) == Err(Status::Access)
    }
}

/// The content that tools/volume_disk.py expects of each revision.
fn byte(object: u64, revision: u64, offset: usize) -> u8 {
    (object as usize * 31 + revision as usize * 7 + offset * 13 + offset / 251) as u8
}

fn files() {
    let link = Link {
        send: SendEndpoint::from_handle(handle(80)),
        receive: ReceiveEndpoint::from_handle(handle(72)),
        peer: support::word(168),
        tag: wire::TAG,
        ticks: TICKS,
    };
    let mut d = Documents::new(link, support::word(32));
    // Both document apps of this image are offered, and no other.
    check!(support::word(720) == 0b11);
    for object in 0..3 {
        check!(d.save(object, 0) == Ok(()));
    }
    check!(d.ask(wire::GRANT, 0, 1, 0, 1) == Status::Ok);
    done(0, 1);
    wait(OTHERS + 8, 1);
    // The save of the app arrived, and nothing else changed.
    check!(d.holds(0, 2) && d.holds(1, 1) && d.holds(2, 1));
    check!(d.ask(wire::END_GRANT, 0, 0, 0, 0) == Status::Ok);
    done(0, 2);
    wait(OTHERS + 8, 2);
    wait(OTHERS + 16, 1);
    // An app can hold two documents and no third. A right ends by the revision that
    // it was given at.
    check!(d.ask(wire::GRANT, 0, 2, 0, 1) == Status::Ok);
    check!(d.ask(wire::GRANT, 1, 1, 0, 0) == Status::Ok);
    check!(d.ask(wire::GRANT, 2, 1, 0, 1) == Status::Busy);
    check!(d.ask(wire::END_GRANT, 0, 1, 0, 1) == Status::Ok);
    check!(d.ask(wire::GRANT, 2, 1, 0, 1) == Status::Busy);
    check!(d.ask(wire::END_GRANT, 0, 2, 0, 1) == Status::Ok);
    check!(d.ask(wire::GRANT, 2, 1, 1, 1) == Status::Ok);
    done(0, 3);
    wait(OTHERS + 8, 3);
    let start = tick();
    check!(d.save(0, 2) == Ok(()));
    support::put(FIRST_NUMBER, tick() - start);
    done(0, 4);
    wait(CLOSED, 1);
    check!(d.save(1, 1) == Err(Status::Access));
    done(0, 5);
}

fn first() {
    let mut d = Documents::new(Link::read(720, wire::TAG, TICKS), support::word(744));
    let send = SendEndpoint::from_handle(handle(720));
    wait(OTHERS, 1);
    check!(d.holds(0, 1));
    check!(d.refused(1, 1) && d.refused(2, 1));
    // An object that does not exist looks the same.
    check!(d.ask(wire::STAT, 3, 0, 0, 0) == Status::Access);
    let mut entries = [ListEntry::EMPTY; PER_DOMAIN];
    check!(d.client.list(0, &mut entries) == Err(Status::Access));
    // It cannot give, renew or end a right, and it cannot close the volume.
    for app in 0..2 {
        check!(d.ask(wire::GRANT, 0, 1, app, 1) == Status::Access);
        check!(d.ask(wire::GRANT, 1, 1, app, 1) == Status::Access);
    }
    check!(d.ask(wire::END_GRANT, 0, 0, 1, 0) == Status::Access);
    check!(d.ask(wire::SHUTDOWN, 0, 0, 0, 0) == Status::Access);
    // Nor can it pass its link on.
    let mut carrier = Outgoing::new(wire::TAG, &[0; wire::SIZE]).unwrap_or_else(|_| fail(line!()));
    let own = Capability {
        handle: send.handle(),
        rights: Rights::SEND,
    };
    check!(carrier.push_cap(own).is_ok());
    let access = nieuw_os_sdk_runtime::Error::Kernel(Status::Access as i64);
    check!(native::send(send, &carrier) == Err(access));
    check!(d.save(0, 1) == Ok(()) && d.holds(0, 2));
    done(1, 1);
    wait(OTHERS, 2);
    check!(d.refused(0, 2));
    done(1, 2);
    wait(OTHERS, 3);
    check!(d.holds(1, 1) && d.save(1, 1) == Err(Status::Access) && d.refused(0, 2));
    done(1, 3);
    // The same read, again and again, without a pause and without reading an
    // answer. After the first one the service has the bytes in memory.
    let mut read = Header::new(wire::READ, 1, d.epoch, 1);
    (read.revision, read.count) = (1, wire::DATA as u32);
    let read =
        Outgoing::new(wire::TAG, &wire::encode(&read, &[])).unwrap_or_else(|_| fail(line!()));
    let (mut sent, mut full) = (0, 0);
    while support::word(CLOSED) == 0 {
        match native::send(send, &read) {
            Ok(()) => sent += 1,
            Err(error) if error.is_again() => full += 1,
            Err(_) => fail(line!()),
        }
        support::put(FIRST_NUMBER, sent);
        support::put(SECOND_NUMBER, full);
    }
    done(1, 4);
}

fn second() {
    let mut d = Documents::new(Link::read(720, wire::TAG, TICKS), support::word(744));
    check!(d.refused(2, 1));
    done(2, 1);
    // Files saved during the flood; now this app ends in the middle of a save.
    wait(OTHERS, 4);
    check!(d.holds(2, 1));
    let half = LENGTHS[2] / 2;
    let part = d
        .client
        .write_partial(2, 1, NAME, LENGTHS[2], half, |_, _| {});
    check!(part.is_ok());
    done(2, 2);
    native::exit(0)
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    match (support::word(728), support::word(752)) {
        (0, _) => {
            ready();
            files()
        }
        (_, 0) => {
            ready();
            first()
        }
        // Init starts the desktop without this app, and still ends its right.
        _ => second(),
    }
    loop {
        let _ = native::yield_now();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(line!())
}
