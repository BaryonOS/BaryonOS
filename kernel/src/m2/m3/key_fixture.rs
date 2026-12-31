//! TEST fixture for call 0x96 (`test-security-key`): the key service, a client in the place of
//! sign-in, and the keyboard, which the kernel reads itself and writes to the serial line. A
//! service that ended starts again. The host decides what happens: it plugs keys and types `n`
//! (the client asks for the next key) or `k` (the service is killed at that moment).
use super::*;
use capability_core::{RECV, SEND};

const SERVICE: usize = 0;
const CLIENT: usize = 1;
/// HID usages.
const K: u8 = 0x0e;
const N: u8 = 0x11;
const TIMEOUT_TICKS: u64 = 60_000;

struct Seen {
    /// Endpoint of the client.
    client: u64,
    reports: u64,
    denied: bool,
    /// For the next service.
    after: u64,
}
static mut SEEN: Seen = Seen {
    client: 0,
    reports: 0,
    denied: false,
    after: 0,
};
fn seen() -> &'static mut Seen {
    // SAFETY: KERNEL held, IF=0, one processor. No borrow outlives the function that took it.
    unsafe { &mut *ptr::addr_of_mut!(SEEN) }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"KEYTEST:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn put(state: &State, slot: usize, offset: u64, value: u64) {
    write_word(state.processes[slot].physical(DATA + offset), value);
}
fn word(state: &State, slot: usize, offset: u64) -> u64 {
    read_word(state.processes[slot].physical(DATA + offset))
}

/// Connects the new process in the place of the service, which looks for a key above `after`.
fn connect(state: &State, after: u64) {
    let e = m4::engine();
    let [service, client] = [SERVICE, CLIENT].map(|slot| state.processes[slot].pid);
    let own = e
        .create_endpoint(service)
        .unwrap_or_else(|_| fail(b"ENDPOINT"));
    let there = e
        .bootstrap_delegate(service, own, client, SEND)
        .unwrap_or_else(|_| fail(b"CLIENT_SEND"));
    let back = e
        .bootstrap_delegate(client, seen().client, service, SEND)
        .unwrap_or_else(|_| fail(b"SERVICE_SEND"));
    let own = e
        .derive(service, own, RECV)
        .unwrap_or_else(|_| fail(b"RECV"));
    for (offset, value) in [(32, 0), (48, after), (56, own), (64, back), (72, service)] {
        put(state, SERVICE, offset, value);
    }
    let old = word(state, CLIENT, 64);
    if old != 0 && e.close(client, old).is_err() {
        fail(b"OLD_SEND");
    }
    put(state, CLIENT, 64, there);
    // Last: the client looks at this one.
    put(state, CLIENT, 40, service);
    security_key::launched(service);
    print_number(b"KEYTEST:SERVICE:", after);
}

pub fn manifest(state: &mut State) {
    if state.amount != 2 || state.fault || state.exited || state.unexpected {
        fail(b"MANIFEST_STATE");
    }
    let e = m4::engine();
    for slot in [SERVICE, CLIENT] {
        e.register(state.processes[slot].pid)
            .unwrap_or_else(|_| fail(b"REGISTER"));
    }
    let client = state.processes[CLIENT].pid;
    seen().client = e
        .create_endpoint(client)
        .unwrap_or_else(|_| fail(b"ENDPOINT"));
    put(state, CLIENT, 32, 1);
    put(state, CLIENT, 56, seen().client);
    put(state, CLIENT, 64, 0);
    connect(state, 0);
}

pub fn observe_exit(state: &mut State, slot: usize, _counter: u64) {
    if slot != SERVICE || state.last_event.code != 0 {
        print_number(b"KEYTEST:SLOT:", slot as u64);
        print_number(b"KEYTEST:CODE:", state.last_event.code);
        fail(b"EXIT");
    }
    seen().after = word(state, slot, 480);
}
pub fn observe_fault(_state: &mut State, slot: usize, _context: &[u64; 22], _counter: u64) {
    print_number(b"KEYTEST:SLOT:", slot as u64);
    fail(b"FAULT")
}
pub fn poll(state: &mut State) -> Option<*const u64> {
    if state.ticks >= TIMEOUT_TICKS || state.fault || state.unexpected {
        fail(b"TIMEOUT_OR_FAULT");
    }
    while let Some([kind, usage, down, source]) = crate::m2::xhci::next() {
        // The other records are a mouse, or a release of everything.
        serial::hex(
            b"KEYTEST:INPUT:",
            u32::from_be_bytes([kind, usage, down, source]).into(),
        );
        if [kind, down] != [1, 1] {
            continue;
        }
        if usage == N {
            put(state, CLIENT, 80, 1);
        }
        if usage == K && state.processes[SERVICE].status != Status::Dead {
            state.processes[SERVICE].status = Status::Dying;
            state.cleanup(SERVICE);
            seen().after = 0;
        }
    }
    if state.processes[SERVICE].status == Status::Dead {
        state.spawn_process_from(SERVICE, process_elf(SERVICE));
        m4::engine()
            .register(state.processes[SERVICE].pid)
            .unwrap_or_else(|_| fail(b"REGISTER"));
        connect(state, seen().after);
    }
    let answers = word(state, CLIENT, 488);
    if answers != 0 && !seen().denied {
        if answers != 5 {
            fail(b"NOT_DENIED");
        }
        seen().denied = true;
        serial::write(b"KEYTEST:DENIED:PASS\n");
    }
    // One line in each call: the serial port is slow.
    let count = word(state, CLIENT, 496);
    if seen().reports < count {
        if count - seen().reports > 32 {
            fail(b"REPORTS");
        }
        let value = word(state, CLIENT, 512 + seen().reports % 32 * 8);
        serial::hex(b"KEYTEST:VIEW:", value);
        seen().reports += 1;
    }
    None
}
