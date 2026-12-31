#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 ring-3 destination service of kernel case 34 (S09-R5-DEST-FORMAT.md
//! section 4) and of `dest-export` (S09-DESTINATION-SERVICE.md 4.3). It holds
//! the disk-1 block scope, RECV on the control lane (and, for `dest-export`,
//! on the three operation lanes), SEND on the dialog's and the portal's reply
//! endpoints, and no `Entropy` handle: FORMAT draws the fixed test ID
//! (`test-dest-id`). SEAL and VERIFY run the production archive verifier
//! (`volume_core::archive::verify`). All policy lives in `destination-core`.
//!
//! Startup words (set by the kernel manifest): 48 block, 56 control RECV,
//! 64 reply SEND, 160 portal PID (the driver's in `dest-format`), 464
//! end-of-run gate (no authority). `dest-export` (4.3) adds 72 SEND on the
//! portal's reply endpoint and 80, 88, 96 RECV on operation lanes 1-3; a
//! profile without them leaves those words 0, an invalid handle. Report
//! words (read by the kernel, which prints them under fixed labels, B's D4):
//! 600 sequence, 608 entries, 616 next_free, 624 denials, 632 fixed-ID flag,
//! 640 formatted sectors, 648 requests handled; 40 status 1 on a clean end.
//!
//! Stop codes (word 232, exit 2): a `Status` for a bad startup handle or ABI;
//! a kernel code -1 to -11 for a failed reply send; -1 a lane reply without a
//! portal endpoint or an unencodable reply; -12 a non-kernel SDK error; -13
//! reply-send retries exhausted; -14 a dialog reply delivered after a latched
//! facility loss; -15 a third refused dialog reply after that loss; -16 a
//! receive error other than an empty lane; -17 an unexpected N22 outcome.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-service is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::{
    archive_verifier::ScratchVerifier,
    device::{Broker, Request},
    service::{Env, Facility, Meta, Service},
    wire::{self, LANES, SIZE},
    Status, SECTOR,
};
use destination_native::TestId;
use nieuw_os_sdk_runtime::{
    block::{Unflushed, READ_MAX},
    native, BlockDevice, Error, Handle, Outgoing, ReceiveEndpoint, SendEndpoint, WaitCondition,
};

/// Formatted sector count of the profile (kernel `dest_scope::SECTORS`).
const SCOPE: u64 = 2040;
const POLL_LIMIT: usize = 200_000;
/// Message tag of both directions; the endpoint, not the tag, is the authority.
const TAG: u64 = 1;
/// Private, zeroed 64 KiB RW/NX heap the kernel maps for every process
/// before entry; the service's only use is the archive verifier's scratch.
const HEAP: usize = 0x6000 << 16;
const _: () = assert!(volume_core::MAX_LENGTH == 0x10000);

fn stop(code: i64) -> ! {
    support::put(232, code as u64);
    native::exit(2)
}

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| stop(Status::Invalid as i32 as i64))
}

fn code(error: Error) -> i64 {
    match error {
        Error::Kernel(code) => code.into(),
        _ => -12,
    }
}

/// The kernel broker as `destination_core::device::Broker`: one request at a
/// time, completed synchronously in `poll`. Reads go in broker-sized parts.
struct NativeBroker {
    device: BlockDevice,
    unflushed: Unflushed,
    pending: Option<(u8, u64, [u8; SECTOR])>,
}

/// Check 1a (B's design (a)): a non-consuming IPC_WAIT readiness query on
/// the reply SEND handle with deadline 0. C1: any `Ok` mask, 0 (full queue or
/// no readiness) included, is a live facility; every error, non-kernel ones
/// included, is loss. Nothing is sent, so no byte reaches the dialog.
struct ReplyProbe {
    endpoint: SendEndpoint,
    #[cfg(feature = "facility-loss-test")]
    last_code: i64,
}

impl Facility for ReplyProbe {
    fn probe(&mut self) -> Result<(), i32> {
        match native::ipc_wait(&[WaitCondition::send(self.endpoint)], 0) {
            Ok(_) => Ok(()),
            Err(error) => {
                let result = code(error);
                #[cfg(feature = "facility-loss-test")]
                {
                    self.last_code = result;
                }
                Err(result as i32)
            }
        }
    }
}

impl NativeBroker {
    fn run(&mut self, buffer: &mut [u8; SECTOR]) -> Result<(), Error> {
        match self.pending.take() {
            Some((0, sector, _)) => {
                for part in 0..SECTOR / READ_MAX {
                    let range = part * READ_MAX..(part + 1) * READ_MAX;
                    let ticket = native::block_read(
                        self.device,
                        sector,
                        range.start as u64,
                        READ_MAX as u64,
                    )?;
                    let resets =
                        native::block_wait(self.device, ticket, &mut buffer[range], POLL_LIMIT)?;
                    self.unflushed.used(resets);
                }
                Ok(())
            }
            Some((1, sector, bytes)) => {
                let ticket = native::block_write(self.device, sector, &bytes)?;
                let resets = native::block_wait(self.device, ticket, &mut [], usize::MAX)?;
                self.unflushed.used(resets);
                Ok(())
            }
            Some(_) => {
                let result = native::block_flush(self.device).and_then(|ticket| {
                    native::block_wait(self.device, ticket, &mut [], usize::MAX)
                });
                self.unflushed.flushed(result)
            }
            None => Err(Error::Kernel(-1)),
        }
    }
}

impl Broker for NativeBroker {
    fn submit(&mut self, request: Request<'_>) -> i64 {
        self.pending = Some(match request {
            Request::Read(sector) => (0, sector, [0; SECTOR]),
            Request::Write(sector, bytes) => (1, sector, *bytes),
            Request::Flush => (2, 0, [0; SECTOR]),
        });
        0
    }
    fn poll(&mut self, buffer: &mut [u8; SECTOR]) -> i64 {
        self.run(buffer).map_or_else(code, |()| 0)
    }
    fn now(&mut self) -> u64 {
        native::monotonic_ticks().unwrap_or(0)
    }
}

fn report(service: &Service, handled: u64) {
    let catalog = service.catalog();
    for (offset, value) in [
        (600, catalog.sequence),
        (608, catalog.count as u64),
        (616, catalog.next_free),
        (624, service.denials),
        (632, 1),
        (640, catalog.formatted),
        (648, handled),
    ] {
        support::put(offset, value);
    }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() {
        stop(Status::NoSys as i32 as i64);
    }
    let control = ReceiveEndpoint::from_handle(handle(support::word(56)));
    let reply = SendEndpoint::from_handle(handle(support::word(64)));
    // Lane 0 is the control lane; lanes 1-3 exist only where granted.
    let mut lanes = [None; LANES];
    lanes[wire::CONTROL] = Some(control);
    for (lane, offset) in [(1, 80), (2, 88), (3, 96)] {
        lanes[lane] = Handle::from_raw(support::word(offset))
            .ok()
            .map(ReceiveEndpoint::from_handle);
    }
    let portal_reply = Handle::from_raw(support::word(72))
        .ok()
        .map(SendEndpoint::from_handle);
    let portal = support::word(160);
    let mut broker = NativeBroker {
        device: BlockDevice::from_handle(handle(support::word(48))),
        unflushed: Unflushed::default(),
        pending: None,
    };
    let mut service = Service::boot(SCOPE, portal, &mut broker);
    serve(&mut service, &mut broker, lanes, reply, portal_reply)
}

#[inline(never)]
fn serve(
    service: &mut Service,
    broker: &mut NativeBroker,
    lanes: [Option<ReceiveEndpoint>; LANES],
    reply: SendEndpoint,
    portal_reply: Option<SendEndpoint>,
) -> ! {
    // SAFETY: the kernel maps HEAP..HEAP+64 KiB private, zeroed RW/NX for this
    // process before entry and nothing else here uses it; this is the only
    // reference, held for the rest of the run on one thread.
    let scratch = unsafe { &mut *(HEAP as *mut [u8; volume_core::MAX_LENGTH]) };
    let mut verifier = ScratchVerifier(scratch);
    let mut next = 0;
    let mut handled = 0;
    let mut facility = ReplyProbe {
        endpoint: reply,
        #[cfg(feature = "facility-loss-test")]
        last_code: 0,
    };
    #[cfg(feature = "facility-loss-test")]
    let (mut transitions, mut after_loss) = (0u64, 0u64);
    loop {
        if support::word(464) == 1 {
            report(service, handled);
            support::put(40, 1);
            native::exit(0);
        }
        // One request at a time over all lanes, round robin (4.3).
        let Some((lane, message)) = (0..LANES).find_map(|offset| {
            let lane = (next + offset) % LANES;
            match native::receive(lanes[lane]?) {
                Ok(message) => Some((lane, message)),
                // Again (-8) is the only empty-lane result; any other error is real.
                Err(error) if error.is_again() => None,
                Err(_) => stop(-16),
            }
        }) else {
            let _ = native::yield_now();
            continue;
        };
        next = (lane + 1) % LANES;
        let mut body = [0; SIZE];
        let payload = message.payload();
        if payload.len() != SIZE || message.tag() != TAG {
            // Shape refusal before the core: no reply, the kernel sees no SEND.
            if message.cap_count() != 0 {
                let _ = native::close_received_caps(&message);
            }
            service.denials += 1;
            continue;
        }
        body.copy_from_slice(payload);
        let meta = Meta {
            lane,
            sender_pid: message.sender(),
            cap_count: message.cap_count() as u32,
        };
        let mut env = Env {
            broker: &mut *broker,
            verifier: &mut verifier,
            entropy: &mut TestId,
            facility: &mut facility,
        };
        #[cfg(feature = "facility-loss-test")]
        let was_lost = service.facility_lost();
        let outcome = service.handle(meta, &body, &mut env);
        if outcome.close_caps || message.cap_count() != 0 {
            let _ = native::close_received_caps(&message);
        }
        handled += 1;
        #[cfg(feature = "facility-loss-test")]
        {
            if !was_lost && service.facility_lost() {
                transitions += 1;
            }
            if service.facility_lost() {
                after_loss += 1;
            }
            for (offset, value) in [
                (656, facility.last_code as u64),
                (664, transitions),
                (672, outcome.status as i32 as i64 as u64),
                (680, after_loss),
                (688, handled),
                (696, u64::from(service.facility_lost())),
            ] {
                support::put(offset, value);
            }
        }
        if let Some(bytes) = outcome.reply {
            // Control replies go to the dialog, lane replies to the portal;
            // the core suppresses every lane reply to another sender (2.2).
            // Check 1a probes only the dialog's reply endpoint, so its loss
            // latch governs only control replies; portal replies always take
            // the live-facility path, where a refusal stops the service.
            if lane == wire::CONTROL {
                send(reply, &bytes, service.facility_lost());
            } else {
                send(portal_reply.unwrap_or_else(|| stop(-1)), &bytes, false);
            }
        }
        // N22: publish completion only after the normal reply path ran.
        #[cfg(feature = "export-tail")]
        if lane != wire::CONTROL && message.sender() != support::word(160) {
            if outcome.status != Status::Access || service.denials != 1 {
                stop(-17);
            }
            support::put(456, 1);
        }
    }
}

/// Data-only reply (SG4): `Outgoing::new` attaches no handle.
fn send(endpoint: SendEndpoint, body: &[u8; SIZE], facility_lost: bool) {
    let Ok(message) = Outgoing::new(TAG, body) else {
        stop(-1);
    };
    for _ in 0..POLL_LIMIT {
        match native::send(endpoint, &message) {
            Ok(()) if facility_lost => stop(-14),
            Ok(()) => return,
            // After check 1a latches loss, only the terminal reply-endpoint
            // refusals are expected. No queued retry follows a latched loss.
            Err(Error::Kernel(_result @ (-4 | -9 | -10))) if facility_lost => {
                #[cfg(feature = "facility-loss-test")]
                {
                    let count = support::word(720);
                    match count {
                        0 => support::put(704, _result as u64),
                        1 => support::put(712, _result as u64),
                        _ => stop(-15),
                    }
                    support::put(720, count + 1);
                }
                return;
            }
            Err(error) if !facility_lost && error.is_again() => {
                let _ = native::yield_now();
            }
            Err(error) => stop(code(error)),
        }
    }
    stop(-13)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    support::put(232, Status::Protocol as i32 as i64 as u64);
    native::exit(3)
}
