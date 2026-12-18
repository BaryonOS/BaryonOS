#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 test-only export portal of kernel case 39 (`dest-export`,
//! S09-DESTINATION-SERVICE.md 4.3, 7): receives SEND on operation lane 1
//! from the dialog, exports volume domain 0 with `volume_core::archive::export`
//! through its read-only volume binding (4.1/4.2), and uploads the stream as
//! one entry with CREATE, APPEND and SEAL on that lane. It exists only with
//! `test-dest-id`, like the dialog.
//!
//! Startup words: 32 volume epoch, 56 RECV on its destination reply endpoint,
//! 64 RECV on its dialog-to-portal endpoint, 72 SEND on the volume domain-0
//! ingress, 80 RECV on its volume reply endpoint, 160 dialog PID, 168
//! destination service PID, 176 volume service PID. Report words: 600 entry,
//! 608 length, 616 trailer FNV, 648 failure (0 none); 40 status 1 on a pass,
//! 2 on a failure, so the kernel fails the run.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-portal is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::{wire::SIZE, Status as DestStatus};
use destination_native::export::{Lane, Upload, GENERATION};
use nieuw_os_sdk_runtime::{native, Handle, Outgoing, ReceiveEndpoint, Rights, SendEndpoint};
use volume_core::{
    archive::{self, Sink},
    client::{Client, Transport},
    wire, Status,
};

const POLL_LIMIT: usize = 2_000_000;
/// The destination wire tag of the service and the dialog.
const TAG: u64 = 1;
const LABEL: &[u8] = b"dest-export";

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| fail(10))
}

/// Codes: 10 bad handle; 12 no message; 14 a hand-over that is not exactly
/// SEND on one lane from the dialog; 15 panic; 100 + n a destination status
/// -n of CREATE, 200 + n of APPEND during the export, 300 + n of SEAL.
/// 400 + n reports volume status -n when export fails without an APPEND refusal.
fn fail(code: u64) -> ! {
    support::put(648, code);
    support::put(40, 2);
    native::exit(0)
}

/// Sends `message`, retrying only while the queue is full.
fn send(endpoint: SendEndpoint, message: &Outgoing) -> bool {
    for _ in 0..POLL_LIMIT {
        match native::send(endpoint, message) {
            Ok(()) => return true,
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return false,
        }
    }
    false
}

/// The next message on `endpoint` from `sender`, or `None` on any shape error.
fn reply(endpoint: ReceiveEndpoint, sender: u64, tag: u64) -> Option<[u8; SIZE]> {
    for _ in 0..POLL_LIMIT {
        match native::receive(endpoint) {
            Ok(message) => {
                let caps = message.cap_count() != 0;
                if caps {
                    let _ = native::close_received_caps(&message);
                }
                if caps
                    || message.sender() != sender
                    || message.tag() != tag
                    || message.payload().len() != SIZE
                {
                    return None;
                }
                let mut body = [0; SIZE];
                body.copy_from_slice(message.payload());
                return Some(body);
            }
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return None,
        }
    }
    None
}

/// The bound operation lane; replies come on the portal's own endpoint.
struct DestLane {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

impl Lane for DestLane {
    fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], DestStatus> {
        let message = Outgoing::new(TAG, request).map_err(|_| DestStatus::Protocol)?;
        if !send(self.send, &message) {
            return Err(DestStatus::Protocol);
        }
        reply(self.receive, self.service, TAG).ok_or(DestStatus::Protocol)
    }
}

/// The volume service through the domain-0 binding.
struct Volume {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

impl Transport for Volume {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let message = Outgoing::new(wire::TAG, request).map_err(|_| Status::Protocol)?;
        if !send(self.send, &message) {
            return Err(Status::Protocol);
        }
        for _ in 0..POLL_LIMIT {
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
                        // Never resend: the request may have been handled.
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

/// The archive stream into the entry; the first destination failure is kept.
struct Entry {
    upload: Upload<DestLane>,
    error: Option<DestStatus>,
}

impl Sink for Entry {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Status> {
        self.upload.put(bytes).map_err(|status| {
            self.error = Some(status);
            Status::Io
        })
    }
}

fn code(base: u64, status: DestStatus) -> u64 {
    base + (-(status as i32)) as u64
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    let dest_reply = ReceiveEndpoint::from_handle(handle(support::word(56)));
    let hand = ReceiveEndpoint::from_handle(handle(support::word(64)));
    let volume = Volume {
        send: SendEndpoint::from_handle(handle(support::word(72))),
        receive: ReceiveEndpoint::from_handle(handle(support::word(80))),
        service: support::word(176),
    };
    let (dialog, service) = (support::word(160), support::word(168));
    // 4.3: the dialog hands over SEND on one lane and tells the generation.
    let mut given = None;
    for _ in 0..POLL_LIMIT {
        match native::receive(hand) {
            Ok(message) => {
                given = Some(message);
                break;
            }
            // Only an empty queue is worth waiting for.
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(12),
        }
    }
    let given = given.unwrap_or_else(|| fail(12));
    let lane = match given.cap(0) {
        Some(cap)
            if given.cap_count() == 1
                && cap.rights == Rights::SEND
                && given.sender() == dialog
                && given.tag() == TAG
                && given.payload() == GENERATION.to_le_bytes() =>
        {
            SendEndpoint::from_handle(cap.handle)
        }
        _ => {
            let _ = native::close_received_caps(&given);
            fail(14)
        }
    };
    let upload = Upload::create(
        DestLane {
            send: lane,
            receive: dest_reply,
            service,
        },
        GENERATION,
        LABEL,
    )
    .unwrap_or_else(|status| fail(code(100, status)));
    let mut entry = Entry {
        upload,
        error: None,
    };
    let mut client = Client::new(volume, support::word(32), 1);
    if let Err(status) = archive::export(&mut client, 0, &mut entry) {
        match entry.error {
            Some(refused) => fail(code(200, refused)),
            // No append was refused: the volume side failed, so report it as such.
            None => fail(400 + (-(status as i32)) as u64),
        }
    }
    let sealed = entry
        .upload
        .seal()
        .unwrap_or_else(|status| fail(code(300, status)));
    support::put(600, sealed.entry);
    support::put(608, sealed.length);
    support::put(616, sealed.trailer);
    support::put(648, 0);
    support::put(40, 1);
    native::exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(15)
}
