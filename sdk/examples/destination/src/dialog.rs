#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 test-only dest-dialog driver of kernel case 34: runs
//! `destination_native::dialog::Script` (INFO, FORMAT, INFO) on the control
//! lane and checks every reply. It exists only with `test-dest-id` (B's D3).
//!
//! Startup words: 56 reply RECV, 64 control SEND. Report words: 600 entries,
//! 608 formatted, 616 next_free, 648 failure (0 none); 40 status 1 on a pass,
//! 2 on a failure, so the kernel fails the run (observe_exit).

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-dialog is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::wire::SIZE;
#[cfg(feature = "facility-loss-test")]
use destination_core::wire::{self, Header};
#[cfg(not(feature = "facility-loss-test"))]
use destination_native::dialog::Failure;
use destination_native::dialog::Script;
use nieuw_os_sdk_runtime::{native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint};

const SCOPE: u64 = 2040;
const POLL_LIMIT: usize = 2_000_000;
const TAG: u64 = 1;

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| fail(10))
}

/// Codes: 1-4 a script failure (Echo, Status, Value, Done) at step 0-2 as
/// 16 * code + step; 10 bad handle; 11 send; 12 no reply; 13 reply shape;
/// 14 a reply that carried a handle (SG4).
fn fail(code: u64) -> ! {
    support::put(648, code);
    support::put(40, 2);
    native::exit(0)
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    let reply = ReceiveEndpoint::from_handle(handle(support::word(56)));
    let control = SendEndpoint::from_handle(handle(support::word(64)));
    #[cfg(feature = "facility-loss-test")]
    {
        loss_case(reply, control)
    }
    #[cfg(not(feature = "facility-loss-test"))]
    {
        let mut script = Script::new(SCOPE);
        while let Some(request) = script.request() {
            let message = Outgoing::new(TAG, &request).unwrap_or_else(|_| fail(11));
            if native::send(control, &message).is_err() {
                fail(11);
            }
            let received = (0..POLL_LIMIT)
                .find_map(|_| native::receive(reply).map_err(|_| native::yield_now()).ok())
                .unwrap_or_else(|| fail(12));
            if received.cap_count() != 0 {
                let _ = native::close_received_caps(&received);
                fail(14);
            }
            let payload = received.payload();
            if payload.len() != SIZE || received.tag() != TAG {
                fail(13);
            }
            let mut body = [0; SIZE];
            body.copy_from_slice(payload);
            match script.reply(&body) {
                Ok(Some(report)) => {
                    support::put(600, u64::from(report.entries));
                    support::put(608, report.formatted);
                    support::put(616, report.next_free);
                }
                Ok(None) => {}
                // T2: the script latched; stop on the first failure.
                Err(failure) => fail(match failure {
                    Failure::Echo(step) => 16 + u64::from(step),
                    Failure::Status(step, _) => 32 + u64::from(step),
                    Failure::Value(step) => 48 + u64::from(step),
                    Failure::Done => 64,
                }),
            }
        }
        support::put(648, 0);
        support::put(456, 1);
        support::put(40, 1);
        native::exit(0)
    }
}

/// TEST-only negative dialog. Revoked exits after one checked INFO reply;
/// Closed keeps the dialog alive after closing its last reply RECV and sends
/// two later control requests. Neither case sends a mutating operation.
#[cfg(feature = "facility-loss-test")]
fn loss_case(reply: ReceiveEndpoint, control: SendEndpoint) -> ! {
    let mode = support::word(472);
    if !matches!(mode, 1 | 2) {
        fail(17);
    }
    let mut script = Script::new(SCOPE);
    let first = script.request().unwrap_or_else(|| fail(17));
    let message = Outgoing::new(TAG, &first).unwrap_or_else(|_| fail(11));
    if native::send(control, &message).is_err() {
        fail(11);
    }
    let received = (0..POLL_LIMIT)
        .find_map(|_| native::receive(reply).map_err(|_| native::yield_now()).ok())
        .unwrap_or_else(|| fail(12));
    if received.cap_count() != 0 {
        let _ = native::close_received_caps(&received);
        fail(14);
    }
    let payload = received.payload();
    if payload.len() != SIZE || received.tag() != TAG {
        fail(13);
    }
    let mut body = [0; SIZE];
    body.copy_from_slice(payload);
    if !matches!(script.reply(&body), Ok(None)) {
        fail(17);
    }
    if mode == 2 {
        if native::close(reply.handle()).is_err() {
            fail(18);
        }
        for request_id in 2..=3 {
            let body = wire::encode(&Header::new(wire::INFO, request_id, 0, 0), &[]);
            let message = Outgoing::new(TAG, &body).unwrap_or_else(|_| fail(11));
            if native::send(control, &message).is_err() {
                fail(11);
            }
        }
        for _ in 0..POLL_LIMIT {
            if support::word(464) == 1 {
                support::put(648, 0);
                support::put(40, 1);
                native::exit(0);
            }
            let _ = native::yield_now();
        }
        fail(19);
    }
    support::put(648, 0);
    support::put(40, 1);
    native::exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(15)
}
