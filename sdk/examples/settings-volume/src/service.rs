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
//!
//! Report words: 8 tick counter, 40 = 1 once serving (0x100 + step on
//! failure; 2 once the TEST-only write fault fired), 240 failing step, 480
//! requests answered, 488 requests dropped.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("settings-service is only for the Baryon OS x86_64-unknown-none target");

mod support;

use nieuw_os_sdk_runtime::{
    native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
};
use nieuw_os_settings_volume_example::{
    proto::{self, Service},
    VolumeMedia,
};
use volume_core::{
    client::{Client, Transport},
    wire, Status,
};

/// In 100 Hz ticks. The volume answers only after it has read every sector of a blank
/// disk: 30 to 40 s on a slow emulated machine. The desktop waits for a shorter time and
/// then shows a notice.
const LIMIT: u64 = 6000;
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

fn endpoint(offset: u64, step: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(step))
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
    let transport = Native {
        send: SendEndpoint::from_handle(endpoint(64, 3)),
        receive: ReceiveEndpoint::from_handle(endpoint(56, 4)),
        service: support::word(176),
    };
    let domain = (slot - 1) as usize;
    let client = Client::new(transport, support::word(32), 1 + slot * 1_000_000);
    let mut service = Service::new(VolumeMedia::new(client, domain), compositor);
    let mut from = ReceiveEndpoint::from_handle(endpoint(72, 5));
    let mut to = SendEndpoint::from_handle(endpoint(80, 6));
    support::put(40, 1);
    loop {
        tick();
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
                if let Some(body) = answer {
                    reply(to, &body);
                }
                support::put(480, service.served());
                support::put(488, service.dropped());
            }
            // A rebind closes this endpoint, which ends the wait with an error.
            Err(error) if error.is_again() => {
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
