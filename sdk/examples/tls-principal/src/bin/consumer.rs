#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! TEST-only TLS1 consumer for the QEMU roster (K decision on #1017): its only
//! grants are SEND to the TLS principal's ingress and RECV of its reply. It
//! opens the fixture record, then either finishes one TEST exchange or, in a
//! refusal case, checks that `open` was refused and nothing else happened.

#[path = "../../../system/src/support.rs"]
mod support;

use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_sdk_runtime::{native, Handle, Outgoing, ReceiveEndpoint, SendEndpoint};

/// Linked only because the package library uses `alloc`; never initialised,
/// so any allocation by this consumer fails closed.
#[global_allocator]
static ALLOCATOR: UserAllocator = UserAllocator::new();

const MAGIC: u64 = u64::from_le_bytes(*b"TLSCON01");
const TAG: u64 = u64::from_le_bytes(*b"TLS1RPC1");
// Startup words written by the kernel TEST roster.
const SEND: u64 = 40;
const RECEIVE: u64 = 48;
const PRINCIPAL: u64 = 56;
const RECORD: u64 = 64;
/// 0: expect a full exchange; 1: expect `open` to be refused.
const EXPECT_REFUSAL: u64 = 72;
// Evidence words read by the kernel roster.
const STEP: u64 = 240;
const OPEN_STATUS: u64 = 248;
const RECEIVED: u64 = 256;
const MATCHED: u64 = 264;
const CLOSED: u64 = 272;
const POLLS: u32 = 200_000;
const SIZE: usize = 256;
const HEADER: usize = 32;
pub const REQUEST: &[u8] = b"BARYON-OS TEST TLS1 PING (QEMU only)";
pub const RESPONSE: &[u8] = b"BARYON-OS TEST TLS1 PONG (QEMU only)";

fn fail(code: u64) -> ! {
    support::put(STEP, 1000 + code);
    native::exit(1)
}

fn handle(offset: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(1))
}

struct Link {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    principal: u64,
}

impl Link {
    /// One request, one reply from exactly the principal; returns its length.
    fn call(&self, request: &[u8], reply: &mut [u8; SIZE]) -> usize {
        let outgoing = Outgoing::new(TAG, request).unwrap_or_else(|_| fail(2));
        let mut sent = false;
        for _ in 0..POLLS {
            match native::send(self.send, &outgoing) {
                Ok(()) => {
                    sent = true;
                    break;
                }
                Err(error) if error.is_again() => pause(),
                Err(_) => fail(3),
            }
        }
        if !sent {
            fail(4)
        }
        for _ in 0..POLLS {
            match native::receive(self.receive) {
                Ok(message) => {
                    let payload = message.payload();
                    if message.cap_count() != 0
                        || message.sender() != self.principal
                        || message.tag() != TAG
                        || payload.len() < HEADER
                        || payload.len() > SIZE
                        || payload[0] != request[0]
                    {
                        fail(5)
                    }
                    reply[..payload.len()].copy_from_slice(payload);
                    return payload.len();
                }
                Err(error) if error.is_again() => pause(),
                Err(_) => fail(6),
            }
        }
        fail(7)
    }
}

fn header(op: u8, first: u64, id: u64, length: u16) -> [u8; HEADER] {
    let mut request = [0; HEADER];
    request[0] = op;
    request[8..16].copy_from_slice(&first.to_le_bytes());
    request[16..24].copy_from_slice(&id.to_le_bytes());
    request[24..26].copy_from_slice(&length.to_le_bytes());
    request
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]))
}

fn pause() {
    native::yield_now().unwrap_or_else(|_| fail(8))
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    native::check_abi().unwrap_or_else(|_| fail(9));
    if support::word(32) != MAGIC {
        fail(10)
    }
    let link = Link {
        send: SendEndpoint::from_handle(handle(SEND)),
        receive: ReceiveEndpoint::from_handle(handle(RECEIVE)),
        principal: support::word(PRINCIPAL),
    };
    let mut reply = [0; SIZE];
    support::put(STEP, 1);
    link.call(&header(1, support::word(RECORD), 0, 0), &mut reply);
    support::put(OPEN_STATUS, u64::from(reply[1]));
    if support::word(EXPECT_REFUSAL) == 1 {
        // Refused with no token and no principal payload.
        if reply[1] != 5 || reply[2..].iter().any(|b| *b != 0) {
            fail(11)
        }
        support::put(STEP, 100);
        native::exit(0)
    }
    if reply[1] != 0 {
        fail(12)
    }
    let (epoch, id) = (word(&reply, 8), word(&reply, 16));
    support::put(STEP, 2);
    let mut request = [0; SIZE];
    request[..HEADER].copy_from_slice(&header(2, epoch, id, REQUEST.len() as u16));
    request[HEADER..HEADER + REQUEST.len()].copy_from_slice(REQUEST);
    link.call(&request[..HEADER + REQUEST.len()], &mut reply);
    if reply[1] != 0 || word(&reply, 8) != REQUEST.len() as u64 {
        fail(13)
    }
    support::put(STEP, 3);
    let mut received = [0; SIZE];
    let mut have = 0;
    for _ in 0..POLLS {
        if have >= RESPONSE.len() {
            break;
        }
        let max = (RESPONSE.len() - have) as u16;
        let length = link.call(&header(3, epoch, id, max), &mut reply);
        if reply[1] != 0 || reply[2] != 0 {
            fail(14)
        }
        let n = length - HEADER;
        // A reply longer than requested is a protocol error, not a buffer overrun.
        if n > usize::from(max) {
            fail(15)
        }
        received[have..have + n].copy_from_slice(&reply[HEADER..length]);
        have += n;
        if n == 0 {
            pause();
        }
    }
    support::put(RECEIVED, have as u64);
    if &received[..have] != RESPONSE {
        fail(16)
    }
    support::put(MATCHED, 1);
    support::put(STEP, 4);
    link.call(&header(5, epoch, id, 0), &mut reply);
    support::put(CLOSED, u64::from(reply[1] == 0));
    support::put(STEP, 100);
    native::exit(0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
