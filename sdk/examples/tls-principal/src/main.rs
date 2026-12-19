#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TLS principal ring-3 skeleton: one NET1 session as an ordinary owner, one
//! bootstrap-bound RANDOM lease, the certificate clock, and the TLS1 ingress.
//! It holds no NIC grant, general key right or fallback entropy.
extern crate alloc;

#[path = "../../system/src/support.rs"]
mod support;

use alloc::{boxed::Box, sync::Arc};
use core::num::NonZeroU64;
use nieuw_os_heap_allocator::{Arena, UserAllocator};
use nieuw_os_keyring_random_client::Session as RandomSession;
#[cfg(feature = "test-tls1-fixture")]
use nieuw_os_native_tls_principal::fixture;
use nieuw_os_native_tls_principal::{
    link::{Identity, Limits, NetConnector},
    serve, FixturePolicy,
};
use nieuw_os_net_client::{Error as NetError, Session as NetSession, Status as NetStatus};
use nieuw_os_net_tls::{
    b1::Provider,
    random::{KeyServiceRandom, NativeClock},
    time::{native_reading, CertificateClock},
    tls1::{Authorised, Service, SIZE},
};
use nieuw_os_sdk_runtime::{
    native, Handle, NativeTransport, Outgoing, ReceiveEndpoint, SendEndpoint,
};
use rustls::time_provider::TimeProvider;

#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();

// shortcut: provisional startup words, TLS1 message tag and heap size; no
// kernel profile supplies them yet, so `run` stops at the magic check. K's
// roster review fixes the layout, heap, stack and the fixed TLS1 ingress.
const MAGIC: u64 = u64::from_le_bytes(*b"TLSPRN01");
const TAG: u64 = u64::from_le_bytes(*b"TLS1RPC1");
const EPOCH: u64 = 40;
const NET_SEND: u64 = 48;
const NET_RECEIVE: u64 = 56;
const NET_PEER: u64 = 64;
const NET_EPOCH: u64 = 72;
const KEY_SEND: u64 = 80;
const KEY_RECEIVE: u64 = 88;
const KEY_PID: u64 = 96;
const INGRESS: u64 = 104;
const REPLY: u64 = 112;
const CONSUMER: u64 = 120;
const DESTINATION: u64 = 128;
const PORT: u64 = 136;
/// TEST only: one NET1 open to this other port must be refused by the
/// network service (K negative: another destination).
const PROBE_PORT: u64 = 144;
const FAILURE: u64 = 240;
// Diagnostics on the startup page, read by the kernel TEST fixture.
#[cfg(feature = "test-tls1-fixture")]
const FIXTURE_STATUS: u64 = 248;
#[cfg(feature = "test-tls1-fixture")]
const TIME_STATUS: u64 = 256;
const PROBE_RESULT: u64 = 264;
const REFUSED: u64 = 272;
const HEAP_HIGH_ENGINE: u64 = 280;
const HEAP_HIGH_PAYLOAD: u64 = 288;
const HEAP_USABLE: u64 = 296;
const SERVED: u64 = 304;
const READY: u64 = 312;
const HEAP_PAGES: u64 = 128;
const POLLS: usize = 100_000;
const RANDOM_TIMEOUT_TICKS: u64 = 1_000;
const OPEN_TIMEOUT_TICKS: u32 = 3_000;

/// The read-only TEST blob in this image's own rodata, so the image hash
/// covers it, with a fixed constant size bound (K decision on #1017).
#[cfg(all(feature = "test-tls1-fixture", not(feature = "test-tls1-no-time")))]
const FIXTURE: &[u8] = &{
    let mut blob = *include_bytes!("../fixtures/TEST-tls1-fixture.bin");
    if cfg!(feature = "test-tls1-bad-time-signature") {
        // Change only the low bit of the signed u64 seconds preceding the Ed25519 signature.
        blob[blob.len() - 64 - 8] ^= 1;
    }
    blob
};
/// Negative case: the same blob with the time field marked absent.
#[cfg(all(feature = "test-tls1-fixture", feature = "test-tls1-no-time"))]
const FIXTURE: &[u8] = include_bytes!("../fixtures/TEST-tls1-fixture-no-time.bin");
#[cfg(feature = "test-tls1-fixture")]
const _: () = assert!(FIXTURE.len() <= fixture::MAX);
type Provisioned = (
    Option<Identity>,
    Option<(core::num::NonZeroU64, Authorised)>,
    Arc<dyn TimeProvider>,
);

/// Product builds: no identity or record, and the certificate clock, which
/// refuses every currently available time source.
#[cfg(not(feature = "test-tls1-fixture"))]
fn provision() -> Provisioned {
    (None, None, Arc::new(CertificateClock::new(native_reading)))
}

/// TEST profile: every refusal leaves `open` refused (fail closed).
#[cfg(feature = "test-tls1-fixture")]
fn provision() -> Provisioned {
    let refused: Provisioned = (None, None, Arc::new(CertificateClock::new(native_reading)));
    let Ok(mut parsed) = fixture::parse(FIXTURE) else {
        support::put(FIXTURE_STATUS, 2);
        return refused;
    };
    // Keep the genuine TEST peer and signed clock. Change only the expected binding.
    if cfg!(feature = "test-tls1-wrong-name") {
        parsed.name = "other.tls1.qemu-only.test";
    }
    if cfg!(feature = "test-tls1-wrong-pin") {
        parsed.pin[0] ^= 1;
    }
    let Some(identity) = parsed.identity() else {
        support::put(FIXTURE_STATUS, 3);
        return refused;
    };
    support::put(FIXTURE_STATUS, 1);
    let clock: Arc<dyn TimeProvider> = match parsed.certificate_time() {
        Ok(time) => {
            support::put(TIME_STATUS, 1);
            Arc::new(time)
        }
        Err(error) => {
            support::put(
                TIME_STATUS,
                match error {
                    fixture::TimeError::Missing => 2,
                    fixture::TimeError::Signature => 3,
                },
            );
            Arc::new(CertificateClock::new(native_reading))
        }
    };
    (Some(identity), Some(parsed.authorised()), clock)
}

/// TEST negative: the network service must refuse a destination outside the
/// pinned grant; the session stays usable after this non-terminal refusal.
fn probe_other_destination(net: &mut NetSession<NativeTransport>, address: [u8; 4]) {
    if !cfg!(feature = "test-tls1-fixture") {
        return;
    }
    let Ok(port) = u16::try_from(support::word(PROBE_PORT)) else {
        fail(19)
    };
    if port == 0 {
        return;
    }
    let result = match net.open(address, port, OPEN_TIMEOUT_TICKS) {
        Err(NetError::Service(NetStatus::Access)) => 1,
        Ok(connection) => {
            let _ = net.close(connection);
            2
        }
        Err(_) => 3,
    };
    support::put(PROBE_RESULT, result);
}

fn record_usage(served: u64) {
    let usage = ALLOCATOR.usage();
    support::put(HEAP_HIGH_ENGINE, usage.high_water_engine as u64);
    support::put(HEAP_HIGH_PAYLOAD, usage.high_water_payload as u64);
    support::put(SERVED, served);
}

fn fail(code: u64) -> ! {
    support::put(FAILURE, code);
    native::exit(1)
}

fn pause() {
    native::yield_now().unwrap_or_else(|_| fail(3))
}

fn handle(offset: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(4))
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}

#[inline(never)]
fn run() -> ! {
    native::check_abi().unwrap_or_else(|_| fail(1));
    if support::word(32) != MAGIC {
        fail(2)
    }
    let pages = native::heap_grow_chunked(HEAP_PAGES).unwrap_or_else(|_| fail(5));
    let arena =
        Arena::checked(pages.as_ptr(), pages.len_bytes() as usize).unwrap_or_else(|_| fail(6));
    // SAFETY: the SDK returns a fresh, private RW/NX extent owned by this
    // process; nothing references its contents and it is never returned.
    unsafe {
        ALLOCATOR.initialize_raw(arena).unwrap_or_else(|_| fail(7));
    }

    let epoch = NonZeroU64::new(support::word(EPOCH)).unwrap_or_else(|| fail(8));
    let (net_peer, key_pid, consumer) = (
        support::word(NET_PEER),
        support::word(KEY_PID),
        support::word(CONSUMER),
    );
    let handles = [NET_SEND, NET_RECEIVE, KEY_SEND, KEY_RECEIVE, INGRESS, REPLY].map(handle);
    let distinct = handles
        .iter()
        .enumerate()
        .all(|(i, h)| !handles[..i].contains(h));
    let pids = [net_peer, key_pid, consumer];
    if !distinct || pids.contains(&0) || pids[0] == pids[1] || pids[2] == pids[0] {
        fail(9)
    }
    let destination = u32::try_from(support::word(DESTINATION))
        .unwrap_or_else(|_| fail(10))
        .to_be_bytes();
    let port = u16::try_from(support::word(PORT)).unwrap_or_else(|_| fail(10));

    // Entropy only from the bootstrap-bound Key Service lease; no fallback.
    let random = RandomSession::new(
        NativeTransport,
        SendEndpoint::from_handle(handles[2]),
        ReceiveEndpoint::from_handle(handles[3]),
        key_pid,
        POLLS,
    )
    .unwrap_or_else(|_| fail(11));
    let timeout = NonZeroU64::new(RANDOM_TIMEOUT_TICKS).unwrap_or_else(|| fail(12));
    let random: &'static _ = Box::leak(Box::new(KeyServiceRandom::new(
        random,
        NativeClock,
        timeout,
    )));
    let provider: &'static Provider = Box::leak(Box::new(Provider::new(random)));

    let mut net = NetSession::new(
        NativeTransport,
        support::word(NET_EPOCH),
        net_peer,
        SendEndpoint::from_handle(handles[0]),
        ReceiveEndpoint::from_handle(handles[1]),
        POLLS,
    )
    .unwrap_or_else(|_| fail(13));
    probe_other_destination(&mut net, destination);
    let limits = Limits {
        open_timeout_ticks: OPEN_TIMEOUT_TICKS,
        polls: POLLS,
        pause,
    };
    let (identity, record, clock) = provision();
    let connector = NetConnector::new(net, (destination, port), limits, provider, clock, identity);
    let refused = connector.refused();
    // The boot roster is the owner set until a supervisor endpoint exists.
    let mut service = Service::new(epoch, &[consumer], 1, connector, FixturePolicy::new(record));
    support::put(HEAP_USABLE, pages.len_bytes());
    record_usage(0);
    support::put(READY, 1);
    let mut served = 0u64;

    let ingress = ReceiveEndpoint::from_handle(handles[4]);
    let reply_to = SendEndpoint::from_handle(handles[5]);
    let mut reply = [0; SIZE];
    loop {
        let message = match native::receive(ingress) {
            Ok(message) => message,
            Err(error) if error.is_again() => {
                pause();
                continue;
            }
            Err(_) => fail(14),
        };
        if message.cap_count() != 0 {
            native::close_received_caps(&message).unwrap_or_else(|_| fail(15));
            continue;
        }
        // The fixed reply endpoint reaches only the roster consumer: any other
        // sender gets neither a reply nor an effect on that consumer's state.
        if message.tag() != TAG || message.sender() != consumer {
            continue;
        }
        let length = serve(
            &mut service,
            message.sender(),
            message.payload(),
            &mut reply,
        );
        served += 1;
        support::put(REFUSED, refused.get() as u64);
        record_usage(served);
        let outgoing = Outgoing::new(TAG, &reply[..length]).unwrap_or_else(|_| fail(16));
        let mut sent = false;
        for _ in 0..POLLS {
            match native::send(reply_to, &outgoing) {
                Ok(()) => {
                    sent = true;
                    break;
                }
                Err(error) if error.is_again() => pause(),
                Err(_) => fail(17),
            }
        }
        if !sent {
            fail(18)
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
