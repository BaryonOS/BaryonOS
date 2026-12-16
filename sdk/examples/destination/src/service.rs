#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 ring-3 destination service of kernel case 34 (S09-R5-DEST-FORMAT.md
//! section 4). It holds the disk-1 block scope, RECV on the control lane and
//! SEND on the driver's reply endpoint, and no `Entropy` handle: FORMAT draws
//! the fixed test ID (`test-dest-id`). All policy lives in `destination-core`.
//!
//! Startup words (set by the kernel manifest): 48 block, 56 control RECV,
//! 64 reply SEND, 160 driver PID, 464 end-of-run gate (no authority). Report
//! words (read by the kernel, which prints them under fixed labels, B's D4):
//! 600 sequence, 608 entries, 616 next_free, 624 denials, 632 fixed-ID flag,
//! 640 formatted sectors, 648 requests handled; 40 status 1 on a clean end.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-service is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::{
    device::{Broker, Request},
    service::{Env, Facility, Meta, Service, Source, Summary, Verifier},
    wire::{self, SIZE},
    Status, SECTOR,
};
use destination_native::TestId;
use nieuw_os_sdk_runtime::{
    block::READ_MAX, native, BlockDevice, Error, Handle, Outgoing, ReceiveEndpoint, SendEndpoint,
    WaitCondition,
};

/// Formatted sector count of the profile (kernel `dest_scope::SECTORS`).
const SCOPE: u64 = 2040;
const POLL_LIMIT: usize = 200_000;
/// Message tag of both directions; the endpoint, not the tag, is the authority.
const TAG: u64 = 1;

fn stop(code: i64) -> ! {
    support::put(232, code as u64);
    native::exit(2)
}

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| stop(Status::Invalid as i32 as i64))
}

fn code(error: Error) -> i64 {
    match error {
        Error::Kernel(code) => code,
        _ => -12,
    }
}

/// The kernel broker as `destination_core::device::Broker`: one request at a
/// time, completed synchronously in `poll`. Reads go in broker-sized parts.
struct NativeBroker {
    device: BlockDevice,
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
                    native::block_wait(self.device, ticket, &mut buffer[range], POLL_LIMIT)?;
                }
                Ok(())
            }
            Some((1, sector, bytes)) => {
                let ticket = native::block_write(self.device, sector, &bytes)?;
                native::block_wait(self.device, ticket, &mut [], POLL_LIMIT)
            }
            Some(_) => {
                let ticket = native::block_flush(self.device)?;
                native::block_wait(self.device, ticket, &mut [], POLL_LIMIT)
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

/// `dest-format` runs no EXPORT or RESTORE, so nothing is ever verified.
struct NoVerifier;
impl Verifier for NoVerifier {
    fn verify(&mut self, _: &mut dyn Source) -> Result<Summary, Status> {
        Err(Status::Io)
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
    let driver = support::word(160);
    let mut broker = NativeBroker {
        device: BlockDevice::from_handle(handle(support::word(48))),
        pending: None,
    };
    let mut service = Service::boot(SCOPE, driver, &mut broker);
    serve(&mut service, &mut broker, control, reply)
}

#[inline(never)]
fn serve(
    service: &mut Service,
    broker: &mut NativeBroker,
    control: ReceiveEndpoint,
    reply: SendEndpoint,
) -> ! {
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
        let Ok(message) = native::receive(control) else {
            let _ = native::yield_now();
            continue;
        };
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
            lane: wire::CONTROL,
            sender_pid: message.sender(),
            cap_count: message.cap_count() as u32,
        };
        let mut env = Env {
            broker: &mut *broker,
            verifier: &mut NoVerifier,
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
            send(reply, &bytes, service.facility_lost());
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
