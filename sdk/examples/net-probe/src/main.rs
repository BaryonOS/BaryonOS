#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Actual independent ring-3 ARP/UDP/DNS client. The external host process is
//! solely a synthetic packet peer, never a substitute for these OS operations.

#[path = "../../system/src/support.rs"]
mod support;
use core::arch::asm;
use nieuw_os_net_protocol::{
    arp::{self, Interface, NeighborSlot},
    build_udp_ipv4,
    dns::{self, Address, Endpoint, Name, PendingQuery, QueryType, Question},
    parse, UdpIpv4Tx,
};
use nieuw_os_sdk_runtime::{decode_return, native, Error, Handle, NetworkSource};

const LOCAL: Interface = Interface {
    mac: [2, 0, 0, 0, 0, 7],
    ipv4: [192, 0, 2, 2],
};
const PEER_MAC: [u8; 6] = [2, 0, 0, 0, 0, 1];
const PEER_IP: [u8; 4] = [192, 0, 2, 1];
const DNS_IP: [u8; 4] = [192, 0, 2, 53];
const POLLS: usize = 50_000;
const ARP_REPLIES: u64 = 400;
const UDP_ECHOES: u64 = 408;
const DNS_ANSWERS: u64 = 416;
const DENIED: u64 = 424;
const TX_COMPLETIONS: u64 = 432;
const RX_FRAMES: u64 = 440;
const ARP_REJECTS: u64 = 448;
const DNS_REJECTS: u64 = 456;
const RX_TIMEOUTS: u64 = 464;
const CACHE_INTACT: u64 = 472;
const STALE_CAP: u64 = 480;
// H04-T3 link phase (cargo feature `link`, kernel feature `test-system-net-link`).
// Input: the kernel-written mode word. Output: evidence words read at exit.
#[cfg(feature = "link")]
const LINK_MODE: u64 = 592;
#[cfg(feature = "link")]
const LINK_SUPPORTED: u64 = 600;
#[cfg(feature = "link")]
const LINK_FIRST_EPOCH: u64 = 608;
#[cfg(feature = "link")]
const LINK_DOWN_EPOCH: u64 = 616;
#[cfg(feature = "link")]
const LINK_UP_EPOCH: u64 = 624;
#[cfg(feature = "link")]
const LINK_TX_REFUSED: u64 = 632;
#[cfg(feature = "link")]
const LINK_RX_REFUSED: u64 = 640;
#[cfg(feature = "link")]
const LINK_STALE_ABSENT: u64 = 648;
#[cfg(feature = "link")]
const LINK_ARP: u64 = 656;
#[cfg(feature = "link")]
const LINK_ECHO: u64 = 664;
#[cfg(feature = "link")]
const LINK_DENIED: u64 = 672;
#[cfg(feature = "link")]
const LINK_OFFLINE: u64 = 680;
#[cfg(feature = "link")]
const LINK_PREDOWN: u64 = 688;
#[cfg(feature = "link")]
const LINK_LAST_EPOCH: u64 = 696;
/// Query budget while the host toggles the link; the kernel deadline and the
/// runner timeout bound the wall time.
#[cfg(feature = "link")]
const LINK_POLLS: usize = 5_000_000;

fn fail(step: u64) -> ! {
    support::put(240, step);
    support::put(40, 0x100 + step);
    native::exit(1)
}
fn check(ok: bool, step: u64) {
    if !ok {
        fail(step);
    }
}
fn bump(offset: u64) {
    support::put(offset, support::word(offset) + 1);
}
fn tick() {
    support::put(8, support::word(8).wrapping_add(1));
}

/// Deliberately raw ABI probes pass invalid integers, never invalid Rust slices.
/// The kernel must reject every malformed request before accessing user memory.
fn raw(number: u64, args: [u64; 6]) -> Result<u64, Error> {
    let mut primary = number;
    let mut secondary = args[2];
    // SAFETY: Baryon OS int80 ABI preserves GPRs except RAX/RDX. Numeric invalid
    // pointers are not dereferenced here; kernel tests their complete ranges.
    // No nomem flag because a valid syscall may copy bytes through its arguments.
    unsafe {
        asm!("int 0x80", inout("rax") primary, in("rdi") args[0],
             in("rsi") args[1], inout("rdx") secondary, in("r10") args[3],
             in("r8") args[4], in("r9") args[5], options(nostack));
    }
    decode_return(primary as i64, secondary)
}

fn denied(result: Result<u64, Error>, code: i64, step: u64) {
    check(result == Err(Error::Kernel(code)), step);
    bump(DENIED);
}

fn send(source: NetworkSource, frame: &[u8], step: u64) {
    support::put(240, step);
    let mut ticket = None;
    for _ in 0..POLLS {
        tick();
        match native::net_send(source, frame, 100) {
            Ok(value) => {
                ticket = Some(value);
                break;
            }
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(step),
        }
    }
    let ticket = ticket.unwrap_or_else(|| fail(step));
    check(ticket != 0, step);
    for _ in 0..POLLS {
        tick();
        match native::net_poll_tx(source, ticket) {
            Ok(length) => {
                check(length == frame.len().max(60), step);
                bump(TX_COMPLETIONS);
                return;
            }
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(step),
        }
    }
    // Never repeat an already-published frame after an uncertain completion.
    fail(step)
}

fn receive(source: NetworkSource, output: &mut [u8; 1514], clock: &mut u64) -> Option<usize> {
    for _ in 0..POLLS {
        *clock += 1;
        tick();
        match native::net_receive(source, output) {
            Ok(length) => {
                check((14..=1514).contains(&length), 20);
                bump(RX_FRAMES);
                return Some(length);
            }
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(21),
        }
    }
    None
}

fn udp(payload: &[u8], ip: [u8; 4], port: u16, source_port: u16, output: &mut [u8; 1514]) -> usize {
    build_udp_ipv4(
        UdpIpv4Tx {
            destination_mac: PEER_MAC,
            source_mac: LOCAL.mac,
            source_ipv4: LOCAL.ipv4,
            destination_ipv4: ip,
            source_port,
            destination_port: port,
            identification: 0x1632,
            ttl: 64,
            mtu: 1500,
        },
        payload,
        output,
    )
    .unwrap_or_else(|_| fail(22))
}

#[cfg(feature = "link")]
fn link_denied(result: Result<u64, Error>, code: i64, step: u64) {
    check(result == Err(Error::Kernel(code)), step);
    bump(LINK_DENIED);
}

/// Poll the kernel's (epoch, up) until `accept` holds. Again (-8) is only
/// valid before the kernel's first sample; any other error fails the step.
#[cfg(feature = "link")]
fn wait_link(source: NetworkSource, step: u64, accept: impl Fn(u64, bool) -> bool) -> (u64, bool) {
    support::put(240, step);
    for _ in 0..LINK_POLLS {
        tick();
        match native::net_link(source) {
            Ok((epoch, up)) => {
                support::put(LINK_LAST_EPOCH, epoch);
                if accept(epoch, up) {
                    return (epoch, up);
                }
            }
            Err(error) if error.is_again() => {}
            Err(_) => fail(step),
        }
        let _ = native::yield_now();
    }
    fail(step)
}

/// Raw ABI checks, then wait for the first kernel link sample. Returns false
/// when the device has no STATUS feature (-15): the link is assumed active.
#[cfg(feature = "link")]
fn link_start(source: NetworkSource, handle: Handle, wrong_type: u64) -> bool {
    for offset in (LINK_SUPPORTED..=LINK_LAST_EPOCH).step_by(8) {
        support::put(offset, 0);
    }
    link_denied(raw(0x74, [handle.raw(), 1, 0, 0, 0, 0]), -1, 50);
    link_denied(raw(0x74, [wrong_type, 0, 0, 0, 0, 0]), -6, 51);
    support::put(240, 52);
    for _ in 0..LINK_POLLS {
        tick();
        match native::net_link(source) {
            Ok((epoch, true)) => {
                support::put(LINK_SUPPORTED, 1);
                support::put(LINK_FIRST_EPOCH, epoch);
                support::put(LINK_LAST_EPOCH, epoch);
                return true;
            }
            Ok((_, false)) => {}
            Err(Error::Kernel(-15)) => return false,
            Err(error) if error.is_again() => {}
            Err(_) => fail(53),
        }
        let _ = native::yield_now();
    }
    fail(54)
}

#[cfg(feature = "link")]
fn link_payload(tag: &[u8], output: &mut [u8; 48]) -> usize {
    output[..tag.len()].copy_from_slice(tag);
    output[tag.len()..tag.len() + 8].copy_from_slice(&support::word(176).to_le_bytes());
    tag.len() + 8
}

/// An echo whose reply stays undelivered. The runner turns the link off only
/// after the kernel holds this reply; the kernel must destroy it at the down
/// edge, so it can never surface in the next link epoch.
#[cfg(feature = "link")]
fn predown_echo(source: NetworkSource, tx: &mut [u8; 1514]) {
    let mut payload = [0; 48];
    let size = link_payload(b"nieuw-os-link/old:", &mut payload);
    let length = udp(&payload[..size], PEER_IP, 9000, 49154, tx);
    send(source, &tx[..length], 55);
    bump(LINK_PREDOWN);
}

/// Down: both directions refused with -23. Up: no stale frame, a fresh ARP
/// resolution in the new epoch and a fresh UDP echo with new bytes.
#[cfg(feature = "link")]
fn link_cycle(source: NetworkSource, tx: &mut [u8; 1514], rx: &mut [u8; 1514], clock: &mut u64) {
    let first = support::word(LINK_FIRST_EPOCH);
    let (down, _) = wait_link(source, 56, |epoch, up| !up && epoch > first);
    support::put(LINK_DOWN_EPOCH, down);
    let length = arp::build_request(LOCAL, PEER_IP, tx).unwrap_or_else(|_| fail(57));
    check(
        native::net_send(source, &tx[..length], 100) == Err(Error::Kernel(native::NET_LINK_DOWN)),
        58,
    );
    bump(LINK_TX_REFUSED);
    check(
        native::net_receive(source, rx) == Err(Error::Kernel(native::NET_LINK_DOWN)),
        59,
    );
    bump(LINK_RX_REFUSED);
    let (up, _) = wait_link(source, 60, |epoch, up| up && epoch > down);
    support::put(LINK_UP_EPOCH, up);
    check(
        native::net_receive(source, rx).is_err_and(|error| error.is_again()),
        61,
    );
    support::put(LINK_STALE_ABSENT, 1);
    // A new link epoch invalidates neighbour state: resolve from scratch.
    let mut neighbor = NeighborSlot::new(LOCAL).unwrap_or_else(|_| fail(62));
    check(neighbor.begin(PEER_IP, *clock, 1_000_000).is_ok(), 63);
    check(neighbor.lookup(PEER_IP, *clock).is_none(), 64);
    let length = arp::build_request(LOCAL, PEER_IP, tx).unwrap_or_else(|_| fail(65));
    send(source, &tx[..length], 66);
    let length = receive(source, rx, clock).unwrap_or_else(|| fail(67));
    // The first frame of the new epoch is this reply, not the old echo.
    check(
        neighbor.accept_reply(&rx[..length], *clock, 1_000_000) == Ok(PEER_MAC),
        68,
    );
    bump(LINK_ARP);
    let mut payload = [0; 48];
    let size = link_payload(b"nieuw-os-link/new:", &mut payload);
    let length = udp(&payload[..size], PEER_IP, 9000, 49155, tx);
    send(source, &tx[..length], 69);
    let length = receive(source, rx, clock).unwrap_or_else(|| fail(70));
    let echo = parse(&rx[..length]).unwrap_or_else(|_| fail(71));
    check(
        echo.source_address() == PEER_IP
            && echo.destination_port() == 49155
            && echo.payload() == &payload[..size],
        72,
    );
    bump(LINK_ECHO);
    let (epoch, link_up) = wait_link(source, 73, |_, _| true);
    check(link_up && epoch == up, 74);
}

/// Watch the runner's handshaked toggles until the kernel latches the
/// exhausted transition budget; Offline (-14) then refuses send and receive.
#[cfg(feature = "link")]
fn link_storm(source: NetworkSource, tx: &mut [u8; 1514], rx: &mut [u8; 1514]) {
    support::put(240, 75);
    let mut latched = false;
    for _ in 0..LINK_POLLS {
        tick();
        match native::net_link(source) {
            Ok((epoch, _)) => support::put(LINK_LAST_EPOCH, epoch),
            Err(Error::Kernel(-14)) => {
                latched = true;
                break;
            }
            Err(_) => fail(76),
        }
        let _ = native::yield_now();
    }
    check(latched, 77);
    check(
        native::net_send(source, &tx[..60], 100) == Err(Error::Kernel(-14)),
        78,
    );
    bump(LINK_OFFLINE);
    check(
        native::net_receive(source, rx) == Err(Error::Kernel(-14)),
        79,
    );
    bump(LINK_OFFLINE);
}

/// H04-TXDOWN TX deadline (ticks) of every probe-mode send: the kernel's hold
/// ends at the edge depth or this deadline, whichever comes first.
#[cfg(feature = "link")]
const TXPROBE_DEADLINE: u64 = 500;

/// A UDP frame the synthetic peer counts but never answers (no RX can race
/// the edge). `sequence` keeps the two payloads of TXDOWN-2 distinct.
#[cfg(feature = "link")]
fn txprobe_frame(tx: &mut [u8; 1514], sequence: u8) -> usize {
    let mut payload = [0; 48];
    let size = link_payload(b"nieuw-os-link/tx:", &mut payload);
    payload[size] = sequence;
    udp(&payload[..size + 1], PEER_IP, 9000, 49156, tx)
}

/// One accepted 0x70 through the SDK with the fixed deadline.
#[cfg(feature = "link")]
fn txprobe_publish(source: NetworkSource, frame: &[u8], step: u64) -> u64 {
    support::put(240, step);
    match native::net_send(source, frame, TXPROBE_DEADLINE) {
        Ok(ticket) if ticket != 0 => ticket,
        _ => fail(step),
    }
}

/// Poll 0x71(ticket) through zero or more Again results; returns the first
/// other result. The kernel deadline bounds the hold, LINK_POLLS the loop.
#[cfg(feature = "link")]
fn txprobe_collect(source: NetworkSource, ticket: u64, step: u64) -> Result<usize, Error> {
    support::put(240, step);
    for _ in 0..LINK_POLLS {
        tick();
        match native::net_poll_tx(source, ticket) {
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            other => return other,
        }
    }
    fail(step)
}

/// H04-TXDOWN probe modes, run right after `link_start` without the base
/// phase (ADR-H04-LINK-20261119, amendment H04-TXDOWN; #600 and N's review
/// issuecomment-7223451657). Returns the TX completions, -27 included.
/// 3 TXDOWN-1: held across one down edge -> -27, then 0x70 while down -> -23.
/// 4 TXDOWN-2: held across down and up -> -27, then a fresh TX completes.
/// 5 control: no hold; completed and collected, then the link goes down.
#[cfg(feature = "link")]
fn txprobe(source: NetworkSource, mode: u64, tx: &mut [u8; 1514]) -> u64 {
    let first = support::word(LINK_FIRST_EPOCH);
    let length = txprobe_frame(tx, 1);
    let ticket = txprobe_publish(source, &tx[..length], 83);
    if mode == 5 {
        // The control may collect before the first poll: Again is optional.
        check(
            txprobe_collect(source, ticket, 84) == Ok(length.max(60)),
            85,
        );
    } else {
        // Second 0x70 after publication, before the off edge: Again.
        check(
            native::net_send(source, &tx[..length], TXPROBE_DEADLINE)
                .is_err_and(|error| error.is_again()),
            86,
        );
        // The first read of the held ticket is Again; the kernel then prints
        // NETLINK:TX_HELD, the runner's only trigger for the off edge.
        check(
            native::net_poll_tx(source, ticket).is_err_and(|error| error.is_again()),
            87,
        );
        check(
            txprobe_collect(source, ticket, 88) == Err(Error::Kernel(native::NET_TX_EDGE)),
            89,
        );
    }
    bump(TX_COMPLETIONS);
    // A consumed ticket is unknown: -1 (counted in the kernel's denied).
    check(
        native::net_poll_tx(source, ticket) == Err(Error::Kernel(-1)),
        90,
    );
    if mode == 4 {
        let (up, _) = wait_link(source, 91, |epoch, up| up && epoch >= first + 2);
        support::put(LINK_UP_EPOCH, up);
        let length = txprobe_frame(tx, 2);
        let second = txprobe_publish(source, &tx[..length], 92);
        check(second == ticket + 1, 93);
        check(
            txprobe_collect(source, second, 94) == Ok(length.max(60)),
            95,
        );
        bump(TX_COMPLETIONS);
        return 2;
    }
    let (down, _) = wait_link(source, 96, |epoch, up| !up && epoch > first);
    support::put(LINK_DOWN_EPOCH, down);
    check(
        native::net_send(source, &tx[..length], TXPROBE_DEADLINE)
            == Err(Error::Kernel(native::NET_LINK_DOWN)),
        97,
    );
    bump(LINK_TX_REFUSED);
    1
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    main()
}

#[inline(never)]
fn main() -> ! {
    check(native::abi_info() == Ok((1u64 << 32) | 5), 1);
    for offset in (400..=480).step_by(8) {
        support::put(offset, 0);
    }
    let handle = Handle::from_raw(support::word(48)).unwrap_or_else(|_| fail(2));
    let source = NetworkSource::from_handle(handle);
    let wrong_type = support::word(56);
    let mut tx = [0; 1514];
    let mut rx = [0; 1514];
    denied(
        raw(0x70, [wrong_type, tx.as_ptr() as u64, 60, 100, 0, 0]),
        -6,
        3,
    );
    denied(raw(0x70, [handle.raw(), 0, 60, 100, 0, 0]), -3, 4);
    denied(
        raw(0x70, [handle.raw(), tx.as_ptr() as u64, 1515, 100, 0, 0]),
        -11,
        5,
    );
    denied(raw(0x72, [handle.raw(), 0, 1514, 0, 0, 0]), -3, 6);
    denied(
        raw(0x72, [handle.raw(), rx.as_mut_ptr() as u64, 1515, 0, 0, 0]),
        -11,
        7,
    );
    denied(raw(0x71, [handle.raw(), 0, 0, 0, 0, 0]), -1, 8);
    #[cfg(feature = "link")]
    let supported = link_start(source, handle, wrong_type);
    #[cfg(feature = "link")]
    if matches!(support::word(LINK_MODE), 3..=5) {
        check(supported, 82);
        let completions = txprobe(source, support::word(LINK_MODE), &mut tx);
        check(native::close(handle).is_ok(), 43);
        denied(
            raw(0x70, [handle.raw(), tx.as_ptr() as u64, 60, 100, 0, 0]),
            -4,
            44,
        );
        bump(STALE_CAP);
        link_denied(raw(0x74, [handle.raw(), 0, 0, 0, 0, 0]), -4, 81);
        check(
            support::word(DENIED) == 7
                && support::word(TX_COMPLETIONS) == completions
                && support::word(RX_FRAMES) == 0,
            45,
        );
        support::put(240, 0);
        support::put(40, 1);
        native::exit(0)
    }

    let mut clock = 0u64; // Monotonic receive-poll steps, not wall-clock seconds.
    let mut neighbor = NeighborSlot::new(LOCAL).unwrap_or_else(|_| fail(9));
    check(neighbor.begin(PEER_IP, clock, 1_000_000).is_ok(), 10);
    for attempt in 0..3 {
        let length = arp::build_request(LOCAL, PEER_IP, &mut tx).unwrap_or_else(|_| fail(11));
        send(source, &tx[..length], 12);
        let length = receive(source, &mut rx, &mut clock).unwrap_or_else(|| fail(13));
        let reply = neighbor.accept_reply(&rx[..length], clock, 1_000_000);
        if attempt < 2 {
            check(
                reply
                    == Err(if attempt == 0 {
                        arp::Error::SenderMismatch
                    } else {
                        arp::Error::TargetMismatch
                    }),
                14,
            );
            check(neighbor.lookup(PEER_IP, clock).is_none(), 15);
            bump(ARP_REJECTS);
        } else {
            check(reply == Ok(PEER_MAC), 16);
            bump(ARP_REPLIES);
        }
    }
    check(neighbor.lookup(PEER_IP, clock) == Some(PEER_MAC), 17);

    let mut payload = [0; 40];
    let prefix = b"nieuw-os-native/1:";
    payload[..prefix.len()].copy_from_slice(prefix);
    payload[prefix.len()..prefix.len() + 8].copy_from_slice(&support::word(176).to_le_bytes());
    let payload = &payload[..prefix.len() + 8];
    let length = udp(payload, PEER_IP, 9000, 49153, &mut tx);
    send(source, &tx[..length], 23);
    let length = receive(source, &mut rx, &mut clock).unwrap_or_else(|| fail(24));
    let echo = parse(&rx[..length]).unwrap_or_else(|_| fail(25));
    check(
        echo.source_mac() == PEER_MAC
            && echo.destination_mac() == LOCAL.mac
            && echo.source_address() == PEER_IP
            && echo.destination_address() == LOCAL.ipv4
            && echo.source_port() == 9000
            && echo.destination_port() == 49153
            && echo.payload() == payload,
        26,
    );
    bump(UDP_ECHOES);

    let question = Question {
        id: 0x1234,
        name: Name::from_ascii("native.nieuw.test").unwrap_or_else(|_| fail(27)),
        kind: QueryType::A,
    };
    let local = Endpoint {
        address: LOCAL.ipv4,
        port: 49152,
    };
    let server = Endpoint {
        address: DNS_IP,
        port: 53,
    };
    let mut pending =
        PendingQuery::new(question, local, server, clock, 1_000_000).unwrap_or_else(|_| fail(28));
    let mut query = [0; 256];
    let query_len = dns::build_query(question, &mut query).unwrap_or_else(|_| fail(29));
    for attempt in 0..3 {
        let length = udp(&query[..query_len], DNS_IP, 53, 49152, &mut tx);
        send(source, &tx[..length], 30);
        let length = receive(source, &mut rx, &mut clock).unwrap_or_else(|| fail(31));
        let packet = parse(&rx[..length]).unwrap_or_else(|_| fail(32));
        match pending.accept(&packet, clock) {
            Err(error) if attempt < 2 => {
                check(
                    error
                        == if attempt == 0 {
                            dns::Error::WrongId
                        } else {
                            dns::Error::CompressionLoop
                        },
                    33,
                );
                bump(DNS_REJECTS);
            }
            Ok(response) if attempt == 2 => {
                let result = response.resolve().unwrap_or_else(|_| fail(34));
                let mut addresses = result.addresses();
                check(
                    result.canonical_name == question.name
                        && result.cache_ttl == 60
                        && addresses.next() == Some(&Address::Ipv4([198, 51, 100, 42]))
                        && addresses.next().is_none(),
                    35,
                );
                bump(DNS_ANSWERS);
            }
            _ => fail(36),
        }
    }
    let timeout_question = Question {
        id: 0x5678,
        name: Name::from_ascii("timeout.nieuw.test").unwrap_or_else(|_| fail(37)),
        kind: QueryType::A,
    };
    let mut pending = PendingQuery::new(timeout_question, local, server, clock, POLLS as u64)
        .unwrap_or_else(|_| fail(38));
    let query_len = dns::build_query(timeout_question, &mut query).unwrap_or_else(|_| fail(39));
    let length = udp(&query[..query_len], DNS_IP, 53, 49152, &mut tx);
    send(source, &tx[..length], 40);
    check(receive(source, &mut rx, &mut clock).is_none(), 41);
    pending.cancel();
    bump(RX_TIMEOUTS);
    check(neighbor.lookup(PEER_IP, clock) == Some(PEER_MAC), 42);
    bump(CACHE_INTACT);
    // Extra TX completions and RX frames of the link phase.
    #[allow(unused_mut)]
    let mut extra = (0, 0);
    #[cfg(feature = "link")]
    if supported {
        predown_echo(source, &mut tx);
        extra = match support::word(LINK_MODE) {
            1 => {
                link_cycle(source, &mut tx, &mut rx, &mut clock);
                (3, 2)
            }
            2 => {
                link_storm(source, &mut tx, &mut rx);
                (1, 0)
            }
            _ => fail(80),
        };
    }

    check(native::close(handle).is_ok(), 43);
    denied(
        raw(0x70, [handle.raw(), tx.as_ptr() as u64, 60, 100, 0, 0]),
        -4,
        44,
    );
    bump(STALE_CAP);
    #[cfg(feature = "link")]
    link_denied(raw(0x74, [handle.raw(), 0, 0, 0, 0, 0]), -4, 81);
    check(
        support::word(DENIED) == 7
            && support::word(TX_COMPLETIONS) == 8 + extra.0
            && support::word(RX_FRAMES) == 7 + extra.1,
        45,
    );
    support::put(240, 0);
    support::put(40, 1);
    native::exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
