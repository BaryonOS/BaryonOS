//! N03 TLS1 slice A TEST roster (K and B decisions on #1017; QEMU only).
//! Four ring-3 processes: the network service (the only NIC holder), the TLS
//! principal, the Key Service and one TEST consumer. The principal holds
//! exactly one NET1 session whose destination grant the network service pins
//! to the fixture peer, one exclusive RANDOM lease, and the TLS1 ingress and
//! reply; no NIC, block, launch or keyring grant. The kernel ends the run
//! after the consumer exits; the services are not stopped.
use super::*;
use capability_core::{MAX_SLOTS, PROCESS_EXITED, RECV, SEND};

const EPOCH: u64 = 1;
const TLS_EPOCH: u64 = 1;
/// 192.0.2.1 is libslirp's host address: the host-loopback TEST peer.
const PEER: u64 = 0xc000_0201;
const PORT: u64 = 8443;
/// TEST negative: the principal's one probe open outside its pinned grant.
const PROBE_PORT: u64 = PORT + 1;
/// Placeholder second NET1 slot: no process holds a SEND to its ingress.
const IDLE_PORT: u64 = 9;
const RECORD: u64 = 1;
const NO_TIME: bool = cfg!(feature = "test-net-service-tls1-no-time");
const BAD_TIME_SIGNATURE: bool = cfg!(feature = "test-net-service-tls1-bad-time-signature");
// Diagnostic values from tls-principal::link::Refused.
const CASE: (&[u8], u64) = if NO_TIME {
    (b"TLS1:CASE:NO_TIME\n", 2)
} else if BAD_TIME_SIGNATURE {
    (b"TLS1:CASE:BAD_TIME_SIGNATURE\n", 2)
} else if cfg!(feature = "test-net-service-tls1-wrong-cert") {
    (b"TLS1:CASE:WRONG_CERT\n", 8)
} else if cfg!(feature = "test-net-service-tls1-wrong-name") {
    (b"TLS1:CASE:WRONG_NAME\n", 9)
} else if cfg!(feature = "test-net-service-tls1-wrong-pin") {
    (b"TLS1:CASE:WRONG_PIN\n", 10)
} else {
    (b"TLS1:CASE:POSITIVE\n", 0)
};
const REFUSAL: bool = CASE.1 != 0;
const DEADLINE_TICKS: u64 = 15_000;
/// Fail unless at least this much of the mapped stack stayed untouched.
const STACK_HEADROOM: u64 = 16 * 1024;
const RESPONSE_LEN: u64 = 36;
pub(super) const PROCESSES: usize = 4;
const NET: usize = 0;
const TLS: usize = 1;
const KEY: usize = 2;
const CONSUMER: usize = 3;
// Principal diagnostics (sdk/examples/tls-principal/src/main.rs).
const P_WORDS: [u64; 10] = [240, 248, 256, 264, 272, 280, 288, 296, 304, 312];
const P_NAMES: [&[u8]; 10] = [
    b"ERROR_CODE",
    b"FIXTURE",
    b"TIME",
    b"PROBE",
    b"REFUSED",
    b"HEAP_ENGINE",
    b"HEAP_PAYLOAD",
    b"HEAP_USABLE",
    b"SERVED",
    b"READY",
];
// Consumer evidence (sdk/examples/tls-principal/src/bin/consumer.rs).
const C_WORDS: [u64; 5] = [240, 248, 256, 264, 272];
const C_NAMES: [&[u8]; 5] = [b"STEP", b"OPEN_STATUS", b"RECEIVED", b"MATCHED", b"CLOSED"];
// OPENED counts TCP connects accepted by the stack, before peer acceptance.
const N_WORDS: [u64; 5] = [440, 464, 400, 408, 416];
const N_NAMES: [&[u8]; 5] = [b"REJECTED", b"OPENED", b"W400", b"W408", b"W416"];

fn fail(reason: &[u8]) -> ! {
    serial::write(b"TLS1:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}
fn require(ok: bool, reason: &[u8]) {
    if !ok {
        fail(reason)
    }
}
fn put(s: &State, slot: usize, at: u64, value: u64) {
    write_word(s.processes[slot].physical(DATA + at), value);
}
fn word(s: &State, slot: usize, at: u64) -> u64 {
    read_word(s.processes[slot].physical(DATA + at))
}
pub(super) fn process_elf(slot: usize) -> &'static [u8] {
    match slot {
        NET => NETWORK_SERVICE_ELF,
        TLS => TLS_PRINCIPAL_ELF,
        KEY => KEYRING_SERVICE_ELF,
        CONSUMER => TLS1_CONSUMER_ELF,
        _ => panic!("the TLS1 roster starts four processes"),
    }
}
// No launch capability is issued in this manifest.
pub(super) fn image_elf(_: u32) -> Option<&'static [u8]> {
    None
}
fn channel(e: &mut capability_core::Engine, receiver: u64, sender: u64) -> (u64, u64) {
    let root = e.create_endpoint(receiver).unwrap();
    let receive = e.derive(receiver, root, RECV).unwrap();
    let send = e.bootstrap_delegate(receiver, root, sender, SEND).unwrap();
    e.close(receiver, root).unwrap();
    (receive, send)
}
/// One endpoint right with no counterpart in any other process.
fn private(e: &mut capability_core::Engine, pid: u64, rights: u64) -> u64 {
    let root = e.create_endpoint(pid).unwrap();
    let handle = e.derive(pid, root, rights).unwrap();
    e.close(pid, root).unwrap();
    handle
}
fn no_device(e: &mut capability_core::Engine, pid: u64, handles: &[u64]) -> bool {
    handles.iter().all(|h| {
        e.check_network(pid, *h).is_err()
            && e.check_entropy(pid, *h).is_err()
            && e.check_launch(pid, *h).is_err()
            && e.check_block(pid, *h, capability_core::BLOCK_READ).is_err()
    })
}
pub(super) fn manifest(s: &mut State) {
    require(
        s.amount == MAX
            && s.processes[..PROCESSES]
                .iter()
                .all(|p| p.status != Status::Dead)
            && s.processes[PROCESSES..]
                .iter()
                .all(|p| p.status == Status::Dead),
        b"MANIFEST_STATE",
    );
    let ids = [0, 1, 2, 3].map(|slot| s.processes[slot].pid);
    let [net, tls, key, consumer] = ids;
    let e = m4::engine();
    for pid in ids {
        e.register(pid).unwrap();
    }
    // Network service: the NIC, its own entropy, slot 0 for the principal.
    let network = e.create_network(net).unwrap();
    let nic_key = e.check_network(net, network).unwrap();
    network::bind(net, network, nic_key);
    let net_entropy = e.create_entropy(net).unwrap();
    let (net_ingress, net_send) = channel(e, net, tls);
    let (net_reply, net_response) = channel(e, tls, net);
    let idle_ingress = private(e, net, RECV);
    let idle_response = private(e, net, SEND);
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NETSVC01")),
        (40, EPOCH),
        (48, network),
        (56, net_ingress),
        (64, net_response),
        (72, tls),
        (80, idle_ingress),
        (88, idle_response),
        // Identity only: the Key Service holds no right on this slot.
        (96, key),
        (104, net_entropy),
        (112, net),
        (120, PORT),
        (128, IDLE_PORT),
        // shortcut: the service requires a non-zero UDP port per slot; the
        // principal never uses UDP. Upgrade when NET1 allows a TCP-only grant.
        (136, PORT),
        (144, IDLE_PORT),
        // DHCP from libslirp; destination 0 keeps the default 192.0.2.1.
        (176, 1),
        (184, 0),
        (192, 0),
        // Exactly one TCP port: PORT. PROBE_PORT is outside the grant.
        (200, 1),
        (208, 1),
    ] {
        put(s, NET, at, value);
    }
    // Key Service: its own entropy, two legacy ingresses nobody can reach and
    // the RANDOM ingress bound to the principal as its only caller.
    let key_entropy = e.create_entropy(key).unwrap();
    let legacy = [private(e, key, RECV), private(e, key, RECV)];
    let legacy_reply = private(e, key, SEND);
    let random_root = e.create_endpoint(key).unwrap();
    let random_receive = e.derive(key, random_root, RECV).unwrap();
    let random_send = e.bootstrap_delegate(key, random_root, tls, SEND).unwrap();
    e.close(key, random_root).unwrap();
    let (random_reply, random_reply_send) = channel(e, tls, key);
    for (at, value) in [
        (32, 1),
        (40, 0),
        (48, key_entropy),
        (56, legacy[0]),
        (80, legacy[1]),
        (88, legacy_reply),
        (120, u64::from_le_bytes(*b"NOSRNG01")),
        (128, random_receive),
        (136, random_reply_send),
        (144, tls),
        (152, 0),
        (160, consumer),
        (176, key),
    ] {
        put(s, KEY, at, value);
    }
    // K negative: no second RANDOM holder can be created. The principal's
    // lease has no TRANSFER and the Key Service kept only RECV.
    require(
        e.bootstrap_delegate(tls, random_send, consumer, SEND)
            .is_err()
            && e.bootstrap_delegate(key, random_receive, consumer, SEND)
                .is_err(),
        b"RANDOM_SECOND_HOLDER",
    );
    // TLS1 ingress and reply between the principal and the consumer.
    let (ingress, consumer_send) = channel(e, tls, consumer);
    let (consumer_receive, reply) = channel(e, consumer, tls);
    for (at, value) in [
        (32, u64::from_le_bytes(*b"TLSPRN01")),
        (40, TLS_EPOCH),
        (48, net_send),
        (56, net_reply),
        (64, net),
        (72, EPOCH),
        (80, random_send),
        (88, random_reply),
        (96, key),
        (104, ingress),
        (112, reply),
        (120, consumer),
        (128, PEER),
        (136, PORT),
        (144, PROBE_PORT),
    ] {
        put(s, TLS, at, value);
    }
    for (at, value) in [
        (32, u64::from_le_bytes(*b"TLSCON01")),
        (40, consumer_send),
        (48, consumer_receive),
        (56, tls),
        (64, RECORD),
        (72, u64::from(REFUSAL)),
    ] {
        put(s, CONSUMER, at, value);
    }
    let principal = [
        net_send,
        net_reply,
        random_send,
        random_reply,
        ingress,
        reply,
    ];
    // Handles are local to each process. Verify the complete principal and
    // consumer tables using their own handles, then check slot counts below.
    require(
        no_device(e, tls, &principal) && no_device(e, consumer, &[consumer_send, consumer_receive]),
        b"AUTHORITY",
    );
    // Free-slot completeness: every process holds exactly the handles above
    // (slot 0 is the reserved null handle and never available).
    for (slot, (pid, held)) in [(net, 6), (tls, principal.len()), (key, 6), (consumer, 2)]
        .into_iter()
        .enumerate()
    {
        if e.available_slots(pid) != MAX_SLOTS - 1 - held {
            print_number(b"TLS1:SLOTS_SLOT:", slot as u64);
            print_number(
                b"TLS1:SLOTS_HELD:",
                (MAX_SLOTS - 1 - e.available_slots(pid)) as u64,
            );
            fail(b"SLOTS");
        }
    }
    require(e.check_invariants(), b"ENGINE");
    prepare_stack_watermark(s);
    serial::write(b"TLS1:MANIFEST:PASS\n");
    serial::write(CASE.0);
}
fn report(label: &[u8], name: &[u8], value: u64) {
    serial::write(b"TLS1:");
    serial::write(label);
    serial::write(b":");
    serial::write(name);
    print_number(b":", value);
}
const WATERMARK: u64 = 0xa57c_3be1_c369_5a87;

/// Before first dispatch, mark only the private TEST principal stack.
/// Exercise a zero-only write at the headroom boundary and undo it.
fn prepare_stack_watermark(s: &State) {
    let principal = &s.processes[TLS];
    for va in (STACK..STACK_END).step_by(8) {
        write_word(principal.physical(va), WATERMARK);
    }
    let probe = STACK + STACK_HEADROOM - 8;
    write_word(principal.physical(probe), 0);
    require(stack_peak(s, TLS) == STACK_END - probe, b"ZERO_WRITE");
    write_word(principal.physical(probe), WATERMARK);
    require(stack_peak(s, TLS) == 0, b"STACK_BASELINE");
    serial::write(b"TLS1:STACK:ZERO_WRITE:PASS\n");
}

/// Lowest changed word. Untouched reservations and words restored to the
/// watermark are invisible, so this is not a stack-pointer trace.
fn stack_peak(s: &State, slot: usize) -> u64 {
    let p = &s.processes[slot];
    let mut va = STACK;
    while va < STACK_END && read_word(p.physical(va)) == WATERMARK {
        va += 8;
    }
    STACK_END - va
}
pub(super) fn observe_exit(s: &mut State, slot: usize, _: u64) {
    let read = |slot, words: &[u64]| -> [u64; 10] {
        let mut values = [0; 10];
        for (value, at) in values.iter_mut().zip(words) {
            *value = word(s, slot, *at);
        }
        values
    };
    let p = read(TLS, &P_WORDS);
    let c = read(slot, &C_WORDS);
    let n = read(NET, &N_WORDS);
    for (name, value) in P_NAMES.iter().zip(p) {
        report(b"PRINCIPAL", name, value);
    }
    if slot != CONSUMER {
        print_number(b"TLS1:EXIT_SLOT:", slot as u64);
        print_number(b"TLS1:EXIT_WORD240:", c[0]);
        fail(b"UNEXPECTED_EXIT");
    }
    for (name, value) in C_NAMES.iter().zip(c) {
        report(b"CONSUMER", name, value);
    }
    for (name, value) in N_NAMES.iter().zip(n) {
        report(b"NETSVC", name, value);
    }
    let stack = stack_peak(s, TLS);
    print_number(b"TLS1:PRINCIPAL:STACK_PEAK:", stack);
    print_number(b"TLS1:PRINCIPAL:STACK_MAPPED:", STACK_END - STACK);
    print_number(b"TLS1:EXIT_TICKS:", s.ticks);
    require(s.last_event.code == 0 && c[0] == 100, b"CONSUMER_RESULT");
    // Overflow faults on the guard page; this also bounds the headroom.
    require(
        stack + STACK_HEADROOM <= STACK_END - STACK,
        b"STACK_HEADROOM",
    );
    require(
        p[0] == 0 && p[9] == 1 && p[5] + p[6] < p[7] && p[8] >= 1,
        b"PRINCIPAL_STATE",
    );
    // The probe to PROBE_PORT was refused by the network service (Access),
    // which counted it; the principal never reached it.
    require(p[3] == 1 && n[0] >= 1, b"DESTINATION_NEGATIVE");
    // Fixture parsed, TEST time verified (1), absent (2) or signature invalid (3).
    let time = if NO_TIME {
        2
    } else if BAD_TIME_SIGNATURE {
        3
    } else {
        1
    };
    require(p[1] == 1 && p[2] == time, b"FIXTURE_STATE");
    require(n[1] == u64::from(time == 1), b"NETSVC_OPENED");
    if REFUSAL {
        // Refused (status 5) without a token; reason recorded by the principal.
        require(c[1] == 5 && p[4] == CASE.1, b"REFUSAL_EVIDENCE");
    } else {
        require(
            c[1] == 0 && c[2] == RESPONSE_LEN && c[3] == 1 && c[4] == 1 && p[4] == 0,
            b"EXCHANGE_EVIDENCE",
        );
    }
    m4::engine().process_died(s.processes[slot].pid, PROCESS_EXITED, 0);
    require(m4::engine().check_invariants(), b"ENGINE_AFTER_EXIT");
    serial::write(if NO_TIME {
        b"TLS1:LABEL:TEST time absent; open refused before any network effect\n"
    } else if BAD_TIME_SIGNATURE {
        b"TLS1:LABEL:TEST time signature invalid, open refused before connection\n"
    } else {
        b"TLS1:LABEL:TEST time (signed QEMU fixture), not T1 or N03 acceptance\n"
    });
    serial::write(b"TLS1:PASS\nM1:PASS\n");
    serial::exit(0x10)
}
pub(super) fn observe_fault(_: &mut State, slot: usize, _: &[u64; 22], _: u64) {
    print_number(b"TLS1:FAULT_SLOT:", slot as u64);
    fail(b"USER_FAULT")
}
pub(super) fn poll(s: &mut State) -> Option<*const u64> {
    keyring::broker_tick(s);
    network::broker_tick(s);
    require(!s.unexpected, b"UNEXPECTED_EVENT");
    if s.ticks > DEADLINE_TICKS {
        for slot in 0..PROCESSES {
            print_number(b"TLS1:TIMEOUT_SLOT:", slot as u64);
            print_number(b"TLS1:TIMEOUT_WORD240:", word(s, slot, 240));
        }
        for (name, at) in P_NAMES.iter().zip(P_WORDS) {
            report(b"PRINCIPAL", name, word(s, TLS, at));
        }
        fail(b"TIMEOUT");
    }
    None
}
