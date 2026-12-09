//! FR-N01 Friday candidate (#529): the window session's ninth slot runs the
//! ring-3 network service in its resident DHCP profile (manifest word 176 = 3).
//! The grants are exactly the N01/N02 service grants (one raw NIC, one entropy
//! source); no endpoint is issued to or from the service, so no session
//! process gains network authority. The kernel only reads the service's lease
//! report into a read-only status record; nothing flows back to the service.
use super::*;

/// Fixed slot after the eight window-session roles.
pub(super) const NET: usize = 8;
const EPOCH: u64 = 1;
/// Service report words (sdk/examples/network-service, resident profile).
const STARTED: u64 = 400;
const ADDRESS: u64 = 584;
const LEASES: u64 = 560;
const WITHDRAWALS: u64 = 568;
const GATEWAY: u64 = 688;
const PREFIX: u64 = 696;
const SEQUENCE: u64 = 704;

/// Read-only link/DHCP status record for the shell status area. `nic` means
/// the NIC is bound to the running service; carrier is not monitored in this
/// profile. Addresses are IPv4 in host order. No secret is held here.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) nic: bool,
    pub(super) ipv4: u32,
    pub(super) gateway: u32,
    pub(super) prefix: u8,
    pub(super) leases: u64,
    pub(super) withdrawals: u64,
}
const DOWN: Record = Record {
    nic: false,
    ipv4: 0,
    gateway: 0,
    prefix: 0,
    leases: 0,
    withdrawals: 0,
};
static mut RECORD: Record = DOWN;
fn record() -> &'static mut Record {
    // SAFETY: KERNEL held, IF=0, nonreentrant poll callback; no borrow
    // survives scheduling and no user pointer is retained.
    unsafe { &mut *ptr::addr_of_mut!(RECORD) }
}
/// The current record, by value, so a reader can never write it. The shell
/// readout path is owned by U/R and not wired in this slice.
#[allow(dead_code)]
pub(super) fn current() -> Record {
    *record()
}
fn word(s: &State, at: u64) -> u64 {
    read_word(s.processes[NET].physical(DATA + at))
}
fn put(s: &State, at: u64, value: u64) {
    write_word(s.processes[NET].physical(DATA + at), value);
}

pub(super) fn manifest(s: &mut State) {
    let service = s.processes[NET].pid;
    let e = m4::engine();
    e.register(service).unwrap();
    let network = e.create_network(service).unwrap();
    let key = e.check_network(service, network).unwrap();
    network::bind(service, network, key);
    let entropy = e.create_entropy(service).unwrap();
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NETSVC01")),
        (40, EPOCH),
        (48, network),
        (104, entropy),
        (112, service),
        (176, 3),
    ] {
        put(s, at, value);
    }
    // Only the service may use either handle.
    for slot in 0..NET {
        let pid = s.processes[slot].pid;
        if e.check_network(pid, network).is_ok() || e.check_entropy(pid, entropy).is_ok() {
            fail(b"NET_FOREIGN_HANDLE");
        }
    }
    serial::write(b"NET:MANIFEST:PASS\n");
}

/// Samples the service's lease report when it is consistent (even sequence)
/// and prints the record on every change. Untrusted words may only change
/// what is displayed; they never select a grant, PID or kernel action.
pub(super) fn poll(s: &mut State) {
    network::broker_tick(s);
    if s.processes[NET].status == Status::Dead || word(s, SEQUENCE) % 2 != 0 {
        return;
    }
    let next = Record {
        nic: word(s, STARTED) == 1,
        ipv4: word(s, ADDRESS) as u32,
        gateway: word(s, GATEWAY) as u32,
        prefix: word(s, PREFIX).min(32) as u8,
        leases: word(s, LEASES),
        withdrawals: word(s, WITHDRAWALS),
    };
    if next != *record() {
        *record() = next;
        print(&next);
    }
}
fn print(r: &Record) {
    serial::write(b"NET:STATUS:BEGIN\n");
    print_number(b"NET:STATUS:NIC:", u64::from(r.nic));
    print_number(b"NET:STATUS:IPV4:", u64::from(r.ipv4));
    print_number(b"NET:STATUS:GATEWAY:", u64::from(r.gateway));
    print_number(b"NET:STATUS:PREFIX:", u64::from(r.prefix));
    print_number(b"NET:STATUS:LEASES:", r.leases);
    print_number(b"NET:STATUS:WITHDRAWALS:", r.withdrawals);
    serial::write(b"NET:STATUS:END\n");
}

/// Session teardown: report the last record, then stop the service the same
/// way the other window-session services are stopped.
pub(super) fn finish(s: &mut State) {
    let r = *record();
    print_number(b"NET:FINAL:IPV4:", u64::from(r.ipv4));
    print_number(b"NET:FINAL:GATEWAY:", u64::from(r.gateway));
    print_number(b"NET:FINAL:LEASES:", r.leases);
    print_number(b"NET:FINAL:DHCP_DRAWS:", word(s, 600));
    print_number(b"NET:FINAL:SERVICE_STEP:", word(s, 240));
    print_number(b"NET:FINAL:SERVICE_LOOPS:", word(s, 408));
    if s.processes[NET].status != Status::Dead {
        m4::engine().process_died(s.processes[NET].pid, capability_core::PROCESS_KILLED, 0);
        s.processes[NET].status = Status::Dying;
        s.cleanup(NET);
    }
    *record() = DOWN;
}
