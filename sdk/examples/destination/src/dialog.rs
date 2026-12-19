#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 test-only dest-dialog driver of kernel case 34: runs
//! `destination_native::dialog::Script` (INFO, FORMAT, INFO) on the control
//! lane and checks every reply. It exists only with `test-dest-id` (B's D3).
//!
//! The `export-test` build is the dialog of case 39 (`dest-export`) instead;
//! with `export-tail` that of case 40 (UNBIND and revoke after the export) and
//! cases 41 through 43 reuse the mounted destination without FORMAT.
//!
//! Startup words: 56 reply RECV, 64 control SEND. Report words: 600 entries,
//! 608 formatted, 616 next_free, 648 failure (0 none); 40 status 1 on a pass,
//! 2 on a failure, so the kernel fails the run (observe_exit).

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-dialog is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::wire::SIZE;
#[cfg(any(feature = "facility-loss-test", feature = "export-test"))]
use destination_core::wire::{self, Header};
#[cfg(all(
    any(not(feature = "facility-loss-test"), feature = "export-test"),
    not(feature = "export-second")
))]
use destination_native::dialog::Failure;
#[cfg(not(feature = "export-second"))]
use destination_native::dialog::Script;
#[cfg(all(
    feature = "export-test",
    not(any(feature = "export-restore", feature = "export-verify"))
))]
use destination_native::export::{bind, bound};
#[cfg(feature = "export-test")]
use destination_native::export::{GENERATION, LANE};
use nieuw_os_sdk_runtime::{native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint};
#[cfg(feature = "export-test")]
use nieuw_os_sdk_runtime::{Capability, Rights};

const SCOPE: u64 = 2040;
const POLL_LIMIT: usize = 2_000_000;
const TAG: u64 = 1;

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| fail(10))
}

/// Codes: 1-4 a script failure (Echo, Status, Value, Done) at step 0-2 as
/// 16 * code + step (`script_code`); 10 bad handle; 11 send; 12 no reply;
/// 13 reply shape; 14 a reply that carried a handle (SG4).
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
    #[cfg(all(
        feature = "export-test",
        not(any(feature = "export-tail", feature = "export-second"))
    ))]
    {
        export_case(reply, control)
    }
    #[cfg(feature = "export-tail")]
    {
        tail_case(reply, control)
    }
    #[cfg(feature = "export-second")]
    {
        second_case(reply, control)
    }
    #[cfg(not(any(feature = "facility-loss-test", feature = "export-test")))]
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
                Err(failure) => fail(script_code(failure)),
            }
        }
        support::put(648, 0);
        support::put(456, 1);
        support::put(40, 1);
        native::exit(0)
    }
}

/// 16 * kind + step of a script failure: 16-18 Echo, 32-34 Status, 48-50
/// Value, 64 Done.
#[cfg(all(
    any(not(feature = "facility-loss-test"), feature = "export-test"),
    not(feature = "export-second")
))]
fn script_code(failure: Failure) -> u64 {
    match failure {
        Failure::Echo(step) => 16 + u64::from(step),
        Failure::Status(step, _) => 32 + u64::from(step),
        Failure::Value(step) => 48 + u64::from(step),
        Failure::Done => 64,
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

/// One checked exchange on the control lane (export case only).
#[cfg(feature = "export-test")]
fn exchange(reply: ReceiveEndpoint, control: SendEndpoint, body: &[u8; SIZE]) -> [u8; SIZE] {
    let message = Outgoing::new(TAG, body).unwrap_or_else(|_| fail(11));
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
    let mut out = [0; SIZE];
    out.copy_from_slice(payload);
    out
}

/// TEST-only export dialog of kernel case 39 (S09-DESTINATION-SERVICE.md
/// 4.3): the FORMAT script, BIND of lane 1 for an export, SEND on that lane
/// to the portal with the generation, then, after the kernel gate reports
/// the portal's exit, INFO for the sealed entry. Extra startup words: 72 SEND
/// on the portal's hand-over endpoint, 80 the lane-1 handle. Codes beyond
/// 10-14: 128 + `script_code` for a script failure (144-146, 160-162,
/// 176-178, 192), 80 BIND refused, 81 INFO after the export not one entry,
/// 82 no portal-exit gate within `POLL_LIMIT` yields.
#[cfg(all(
    feature = "export-test",
    not(any(feature = "export-tail", feature = "export-second"))
))]
fn export_case(reply: ReceiveEndpoint, control: SendEndpoint) -> ! {
    let mut script = Script::new(SCOPE);
    let mut formatted = 0;
    while let Some(request) = script.request() {
        match script.reply(&exchange(reply, control, &request)) {
            Ok(Some(report)) => formatted = report.formatted,
            Ok(None) => {}
            Err(failure) => fail(128 + script_code(failure)),
        }
    }
    let request_id = 4;
    if bound(
        &exchange(reply, control, &bind(request_id, LANE, GENERATION)),
        request_id,
    )
    .is_err()
    {
        fail(80);
    }
    let hand = SendEndpoint::from_handle(handle(support::word(72)));
    let mut message = Outgoing::new(TAG, &GENERATION.to_le_bytes()).unwrap_or_else(|_| fail(11));
    message
        .push_cap(Capability {
            handle: handle(support::word(80)),
            rights: Rights::SEND,
        })
        .unwrap_or_else(|_| fail(11));
    if native::send(hand, &message).is_err() {
        fail(11);
    }
    let gate = (0..POLL_LIMIT).any(|_| {
        let open = support::word(464) == 1;
        if !open {
            let _ = native::yield_now();
        }
        open
    });
    if !gate {
        fail(82);
    }
    let request_id = 5;
    let info = exchange(
        reply,
        control,
        &wire::encode(&Header::new(wire::INFO, request_id, 0, 0), &[]),
    );
    let header = wire::header(&info);
    if header.operation != wire::INFO || header.request_id != request_id || header.status != 0 {
        fail(81);
    }
    support::put(600, u64::from(header.count));
    support::put(608, formatted);
    // INFO's aux is the free sector count (2.2); the report word is next_free.
    support::put(616, formatted.wrapping_sub(header.aux));
    if header.count != 1 {
        fail(81);
    }
    support::put(648, 0);
    support::put(456, 1);
    support::put(40, 1);
    native::exit(0)
}

/// BIND of lane 1 for a transfer with `request_id`, then SEND on that lane to
/// the portal with the generation (4.3), cases 40 through 43.
#[cfg(any(feature = "export-tail", feature = "export-second"))]
fn hand_over(reply: ReceiveEndpoint, control: SendEndpoint, request_id: u64) {
    #[cfg(any(feature = "export-restore", feature = "export-verify"))]
    let valid = {
        #[cfg(feature = "export-restore")]
        use destination_native::restore::bind;
        #[cfg(feature = "export-verify")]
        use destination_native::restore::bind_verify as bind;
        let body = exchange(reply, control, &bind(request_id, LANE, GENERATION, 2));
        destination_native::restore::bound(&body, request_id, 2)
    };
    #[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
    let valid = {
        let body = exchange(reply, control, &bind(request_id, LANE, GENERATION));
        bound(&body, request_id)
    };
    if valid.is_err() {
        fail(80);
    }
    // N22: the dialog still holds the lane root, but only the bound portal
    // may use it. Keep the portal waiting until the kernel checks its queue.
    #[cfg(feature = "export-tail")]
    {
        let lane = SendEndpoint::from_handle(handle(support::word(80)));
        let info = wire::encode(&Header::new(wire::INFO, 1, GENERATION, 0), &[]);
        let message = Outgoing::new(TAG, &info).unwrap_or_else(|_| fail(11));
        if native::send(lane, &message).is_err() {
            fail(11);
        }
        wait(1);
    }
    let hand = SendEndpoint::from_handle(handle(support::word(72)));
    let mut message = Outgoing::new(TAG, &GENERATION.to_le_bytes()).unwrap_or_else(|_| fail(11));
    message
        .push_cap(Capability {
            handle: handle(support::word(80)),
            rights: Rights::SEND,
        })
        .unwrap_or_else(|_| fail(11));
    if native::send(hand, &message).is_err() {
        fail(11);
    }
}

/// Waits until the kernel gate (word 464) reaches `at_least`; code 90 if not.
#[cfg(any(feature = "export-tail", feature = "export-second"))]
fn wait(at_least: u64) {
    for _ in 0..POLL_LIMIT {
        if support::word(464) >= at_least {
            return;
        }
        let _ = native::yield_now();
    }
    fail(90);
}

/// One control-lane exchange that must answer `operation` with status 0.
#[cfg(any(feature = "export-tail", feature = "export-second"))]
fn checked(reply: ReceiveEndpoint, control: SendEndpoint, request: Header, code: u64) -> Header {
    let body = exchange(reply, control, &wire::encode(&request, &[]));
    #[cfg(any(feature = "export-verify", feature = "export-full"))]
    if request.operation == wire::INFO {
        let generation = if request.request_id == 1 {
            0
        } else {
            GENERATION
        };
        let entries = if cfg!(feature = "export-full") { 11 } else { 2 };
        if !destination_native::restore::verify_info_with_entries(
            &body,
            request.request_id,
            SCOPE,
            generation,
            entries,
        ) {
            fail(code);
        }
    }
    let header = wire::header(&body);
    if header.operation != request.operation
        || header.request_id != request.request_id
        || header.status != 0
    {
        fail(code);
    }
    header
}

/// The closing INFO: `entries` entries; reports words 600-616 and passes.
#[cfg(any(feature = "export-tail", feature = "export-second"))]
fn finish(
    reply: ReceiveEndpoint,
    control: SendEndpoint,
    request_id: u64,
    entries: u32,
    formatted: u64,
) -> ! {
    let info = checked(
        reply,
        control,
        Header::new(wire::INFO, request_id, 0, 0),
        93,
    );
    support::put(600, u64::from(info.count));
    support::put(608, formatted);
    // INFO's aux is the free sector count (2.2); the report word is next_free.
    support::put(616, SCOPE.wrapping_sub(info.aux));
    if info.count != entries {
        fail(93);
    }
    support::put(648, 0);
    support::put(40, 1);
    native::exit(0)
}

/// TEST-only dialog of kernel case 40 (S09-DESTINATION-SERVICE.md 4.3): case
/// 39's FORMAT and BIND, N22 (gate 1), then hand-over. Once the portal
/// sealed and probed (gate 2), UNBIND of lane 1 (phase 1); once the portal
/// saw the lane released (gate 3), revoke of the lane SEND it handed over
/// (phase 2); after the portal's exit (gate 4), INFO for the one entry. Codes: 128 +
/// `script_code` a script failure, 80 BIND refused, 90 a gate not reached, 91 UNBIND refused, 92
/// revoke refused, 93 the closing INFO not one entry.
#[cfg(feature = "export-tail")]
fn tail_case(reply: ReceiveEndpoint, control: SendEndpoint) -> ! {
    let mut script = Script::new(SCOPE);
    let mut formatted = 0;
    while let Some(request) = script.request() {
        match script.reply(&exchange(reply, control, &request)) {
            Ok(Some(report)) => formatted = report.formatted,
            Ok(None) => {}
            Err(failure) => fail(128 + script_code(failure)),
        }
    }
    hand_over(reply, control, 4);
    wait(2);
    let mut unbind = Header::new(wire::UNBIND, 5, 0, 0);
    unbind.count = LANE;
    checked(reply, control, unbind, 91);
    support::put(456, 1);
    wait(3);
    if native::revoke(handle(support::word(80))).is_err() {
        fail(92);
    }
    support::put(456, 2);
    wait(4);
    finish(reply, control, 6, 1, formatted)
}

/// TEST-only dialog of cases 41–43 (S09-DESTINATION-SERVICE.md 7): INFO
/// on the mounted destination (two entries for restore or verify), BIND and
/// hand-over, then after the portal's exit (gate 1) INFO for two entries.
/// N15 starts and ends with eleven entries on both boots.
/// Codes: 80 BIND refused, 90 the gate not reached, 93 unexpected closing
/// INFO, 94 unexpected initial INFO.
#[cfg(feature = "export-second")]
fn second_case(reply: ReceiveEndpoint, control: SendEndpoint) -> ! {
    let (initial, expected) = if cfg!(feature = "export-full") {
        (11, 11)
    } else if cfg!(any(feature = "export-restore", feature = "export-verify")) {
        (2, 2)
    } else {
        (1, 2)
    };
    if checked(reply, control, Header::new(wire::INFO, 1, 0, 0), 94).count != initial {
        fail(94);
    }
    hand_over(reply, control, 2);
    wait(1);
    finish(reply, control, 3, expected, 0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(15)
}
