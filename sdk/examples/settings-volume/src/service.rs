#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Resident settings service: serves SET1 GET/SET requests from exactly one
//! compositor process (see `proto`), persisting through the same volume-backed
//! A/B store as `settings-app`. The native window session launches it on the
//! system domain (slot 3, issue #1198 part D) with these startup words:
//!
//! - 0: volume domain slot (1, 2 or 3), as for `settings-app`
//! - 32, 56, 64, 176: volume epoch, receive endpoint, send endpoint and
//!   volume service PID, exactly as for `settings-app`
//! - 72, 80: receive and send endpoint handles of the compositor channel
//! - 184: compositor PID, the only accepted sender
//! - 192: compositor link generation; when it changes (the kernel replaced
//!   the compositor), words 72, 80 and 184 are read again
//! - 88, 96, 104: receive and send handles and the PID of the authentication service,
//!   which keeps its record here (see `records`); 112: the number of that link, written
//!   last, and 0 in an image without that service
//! - 200 to 224: the volume service after a replacement, as
//!   `nieuw_os_sdk_runtime::peer::Storage` reads them from word 960
//!
//! - 256: incidents that the kernel reported in this session; the last eight
//!   lie in words 512 + 64 * (number % 8), as `system_journal::Incident` bytes
//!
//! Report words: 264 incidents stored, 272 incidents lost, 8 tick counter, 40 = 1 once serving (0x100 + step on
//! failure; 2 once the TEST-only write fault fired), 240 failing step, 480
//! requests answered, 488 requests dropped.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("settings-service is only for the Baryon OS x86_64-unknown-none target");

mod support;

use nieuw_os_sdk_runtime::{
    native, peer::Storage, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
    SYSTEM_REPLY_TICKS,
};
use nieuw_os_settings_volume_example::{
    answers,
    proto::{self, Service},
    records::{self, Records},
    VolumeMedia,
};
use system_journal::Incident;
use volume_core::{
    client::{Client, Transport},
    wire, Status,
};

/// In 100 Hz ticks. The volume answers only after it has read every sector of a blank
/// disk: 30 to 40 s on a slow emulated machine. A save can need three flushes of 30 s. The
/// desktop waits a little longer for a save (`SYSTEM_REPLY_TICKS`), and shorter for a read.
const LIMIT: u64 = SYSTEM_REPLY_TICKS - 500;
/// Passes of a wait that ends after `LIMIT`.
fn passes() -> impl Iterator<Item = ()> {
    let end = native::monotonic_ticks().map_or(0, |now| now.saturating_add(LIMIT));
    core::iter::from_fn(move || (native::monotonic_ticks().ok()? < end).then_some(()))
}

/// TEST-only write fault (#1198): the first COMMIT while serving fails with
/// `Io` before it is sent, after BEGIN and APPEND staged the upload, as the
/// host tests' `fail_commit`. `VolumeMedia` then sends ABORT, so the previous
/// record stays the committed one. Word 40 (1 while serving) becomes 2 once it
/// fired, which also disarms it; start-up recovery never commits.
#[cfg(feature = "test-write-fault")]
mod fault {
    use crate::support;
    use volume_core::{wire, Status};

    pub fn fire(request: &[u8; wire::SIZE]) -> Result<(), Status> {
        if wire::header(request).operation != wire::COMMIT || support::word(40) != 1 {
            return Ok(());
        }
        support::put(40, 2);
        Err(Status::Io)
    }
}

fn fail(step: u64) -> ! {
    support::put(240, step);
    support::put(40, 0x100 + step);
    native::exit(1)
}

fn tick() {
    support::put(8, support::word(8).wrapping_add(1));
}

/// Same exchange discipline as `settings-app`: never resend after a send, and
/// any malformed or foreign reply is `Unknown`.
struct Native {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

impl Transport for Native {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        #[cfg(feature = "test-write-fault")]
        fault::fire(request)?;
        let message = Outgoing::new(wire::TAG, request).map_err(|_| Status::Protocol)?;
        let mut sent = false;
        for _ in passes() {
            tick();
            match native::send(self.send, &message) {
                Ok(()) => {
                    sent = true;
                    break;
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Protocol),
            }
        }
        if !sent {
            return Err(Status::Timeout);
        }
        for _ in passes() {
            tick();
            match native::receive(self.receive) {
                Ok(reply) => {
                    let caps = reply.cap_count() != 0;
                    if caps {
                        let _ = native::close_received_caps(&reply);
                    }
                    if caps
                        || reply.sender() != self.service
                        || reply.tag() != wire::TAG
                        || reply.payload().len() != wire::SIZE
                    {
                        return Err(Status::Unknown);
                    }
                    let mut body = [0; wire::SIZE];
                    body.copy_from_slice(reply.payload());
                    // A late answer to a request that already ended in `Unknown`.
                    if !answers(request, &body) {
                        continue;
                    }
                    return Ok(body);
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Unknown),
            }
        }
        Err(Status::Unknown)
    }
}

fn reply(endpoint: SendEndpoint, body: &[u8; proto::SIZE]) {
    let Ok(message) = Outgoing::new(proto::TAG, body) else {
        return;
    };
    for _ in passes() {
        match native::send(endpoint, &message) {
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            // A client that never drains its channel must not wedge the service.
            _ => return,
        }
    }
}

/// Incident `number` of this session, as the kernel wrote it.
fn incident(number: u64) -> Option<Incident> {
    let mut bytes = [0; system_journal::INCIDENT_BYTES];
    for (at, part) in bytes.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        *part = support::word(512 + number % 8 * 64 + at as u64 * 8).to_le_bytes();
    }
    Incident::from_bytes(&bytes)
}

fn endpoint(offset: u64, step: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(step))
}

/// The channel of the authentication service.
struct SignIn {
    link: u64,
    from: Option<ReceiveEndpoint>,
    to: Option<SendEndpoint>,
    records: Records,
}
impl SignIn {
    /// Takes at most one request, so the settings keep their turn. An unread request of a
    /// service that ended went with its channel, and one that was read is settled here,
    /// so a new service reads the store after every save of the one before it.
    fn turn(&mut self, media: &mut VolumeMedia<Native>) -> bool {
        self.records.turn();
        let link = support::word(112);
        if link != self.link {
            let handle = |at| Handle::from_raw(support::word(at)).ok();
            self.link = link;
            self.from = handle(88).map(ReceiveEndpoint::from_handle);
            self.to = handle(96).map(SendEndpoint::from_handle);
            self.records.set_auth(support::word(104));
        }
        // A closed channel is one that the kernel is replacing.
        let Some(Ok(message)) = self.from.map(native::receive) else {
            return false;
        };
        let answer = self.records.handle(
            media,
            message.sender(),
            message.cap_count(),
            message.tag(),
            message.payload(),
        );
        if message.cap_count() != 0 {
            let _ = native::close_received_caps(&message);
        }
        if let Some((to, body)) = self.to.zip(answer) {
            // One attempt: it waits for one answer at a time, so its queue has room.
            if let Ok(message) = Outgoing::new(records::TAG, &body) {
                let _ = native::send(to, &message);
            }
        }
        true
    }
}

fn run() -> ! {
    if native::check_abi().is_err() {
        fail(1);
    }
    let slot = support::word(0);
    // The kernel writes word 192 after 72, 80 and 184: read it first, so a
    // rebind during startup shows up as a later generation change.
    let mut link = support::word(192);
    let compositor = support::word(184);
    if !(1..=3).contains(&slot) || compositor == 0 {
        fail(2);
    }
    let media = |epoch, service, send, receive| {
        let transport = Native {
            send,
            receive,
            service,
        };
        let client = Client::new(transport, epoch, 1 + slot * 1_000_000);
        VolumeMedia::new(client, (slot - 1) as usize)
    };
    let read_storage = || Storage::read(|at| support::word(at - 760));
    // Before the first handles: a replacement during the first mount counts too.
    let mut storage = read_storage();
    let mut service = Service::new(
        media(
            support::word(32),
            support::word(176),
            SendEndpoint::from_handle(endpoint(64, 3)),
            ReceiveEndpoint::from_handle(endpoint(56, 4)),
        ),
        compositor,
    );
    let mut from = ReceiveEndpoint::from_handle(endpoint(72, 5));
    let mut to = SendEndpoint::from_handle(endpoint(80, 6));
    let mut sign_in = SignIn {
        link: 0,
        from: None,
        to: None,
        records: Records::new(0),
    };
    let mut reported = 0;
    // The last incidents that the volume service did not store: the next one gets them.
    let mut unstored = 0;
    // The last one that was written without an answer, with the revision before it.
    let (mut unanswered, mut landed) = (None, None);
    let mut checking = false;
    support::put(40, 1);
    loop {
        tick();
        let busy = sign_in.turn(service.media_mut());
        if support::word(192) != link {
            link = support::word(192);
            from = ReceiveEndpoint::from_handle(endpoint(72, 5));
            to = SendEndpoint::from_handle(endpoint(80, 6));
            let compositor = support::word(184);
            if compositor == 0 {
                fail(2);
            }
            service.set_compositor(compositor);
        }
        // The kernel writes the new volume service first and then the incident about it.
        let incidents = support::word(256);
        let now = read_storage();
        if now != storage {
            storage = now;
            if let Some((pid, send, receive)) = now.there {
                service.set_media(media(now.epoch(), pid, send, receive));
                checking = unanswered.is_some();
                reported -= unstored;
                support::put(272, support::word(272) - unstored);
                unstored = 0;
            }
        }
        match native::receive(from) {
            Ok(message) => {
                let answer = service.handle(
                    message.sender(),
                    message.cap_count(),
                    message.tag(),
                    message.payload(),
                );
                if message.cap_count() != 0 {
                    let _ = native::close_received_caps(&message);
                }
                // Counted first: whoever sees the answer also sees the count.
                support::put(480, service.served());
                support::put(488, service.dropped());
                if let Some(body) = answer {
                    reply(to, &body);
                }
            }
            // The settings go first: the log only uses time without a request.
            // A read failure says nothing about a previous commit. Keep its revision
            // and retry while idle before replaying any incident on this connection.
            Err(error) if error.is_again() && checking && support::word(8) % 32 == 0 => {
                if let Some((number, before)) = unanswered {
                    if let Ok(stored) = service.media_mut().log_landed(before) {
                        landed = stored.then_some(number);
                        unanswered = None;
                        checking = false;
                    }
                }
            }
            Err(error) if error.is_again() && !checking && incidents > reported => {
                // The kernel keeps the last eight reports.
                let number = reported.max(incidents.saturating_sub(8));
                support::put(272, support::word(272) + number - reported);
                let now = native::wall_clock_utc()
                    .map_or(0, |clock| u64::try_from(clock.unix_seconds).unwrap_or(0));
                let stored = landed.take_if(|landed| *landed == number).is_some()
                    || incident(number)
                        .is_some_and(|incident| service.media_mut().append(incident, now).is_ok());
                if let Some(before) = service.media_mut().log_write.take() {
                    unanswered = Some((number, before));
                } else if stored {
                    unanswered = None;
                }
                let word = if stored { 264 } else { 272 };
                support::put(word, support::word(word) + 1);
                unstored = if stored { 0 } else { unstored + 1 };
                reported = number + 1;
            }
            Err(error) if error.is_again() && busy => {}
            // A rebind closes this endpoint, which ends the wait with an error.
            Err(error) if error.is_again() && !busy => {
                let next = native::monotonic_ticks().map_or(0, |now| now.saturating_add(1));
                if native::ipc_wait(&[WaitCondition::receive(from)], next).is_err() {
                    let _ = native::yield_now();
                }
            }
            // The old channel was closed by a rebind after the check above.
            Err(_) if support::word(192) != link => {}
            Err(_) => fail(7),
        }
    }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(999)
}
