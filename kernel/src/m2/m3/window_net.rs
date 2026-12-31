//! FR-N01 Friday candidate (#529): the window session's ninth slot runs the
//! ring-3 network service in its resident DHCP profile (manifest word 176 = 3).
//! The grants are exactly the N01/N02 service grants (one raw NIC, one entropy
//! source); no endpoint is issued to or from the service, so no session
//! process gains network authority. The kernel only reads the service's lease
//! report into a read-only status record; nothing flows back to the service.
use super::*;

/// Fixed slot after the eight window-session roles.
pub(super) const NET: usize = 8;
/// The first start; every replacement counts on.
pub(super) const EPOCH: u64 = 1;
/// Service report words (sdk/examples/network-service, resident profile).
pub(super) const STARTED: u64 = 400;
const ADDRESS: u64 = 584;
const LEASES: u64 = 560;
const WITHDRAWALS: u64 = 568;
const GATEWAY: u64 = 688;
const PREFIX: u64 = 696;
const SEQUENCE: u64 = 704;
const LINK_EPOCH: u64 = 712;
/// To the service: the address of the one it replaces, or 0. A request only;
/// the DHCP server and the conflict probe decide whether it is used.
const PREVIOUS: u64 = 720;
/// From the service: its first name server and the tick when the lease ends.
const NAME_SERVER: u64 = 728;
const EXPIRES: u64 = 736;
/// The address that the service last held on a running device, or 0 once
/// its link generation was no longer the current one.
static mut LEASED: u32 = 0;

/// Read-only link/DHCP status record for the shell status area. `nic` means
/// the service started and the kernel broker's NIC is usable (kernel truth,
/// not a service word): 0 without a NIC or after the device went offline.
/// The service follows the carrier through 0x74 and withdraws its lease on a
/// down edge. Addresses are IPv4 in host order. No secret is held here.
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
/// None until the first consistent sample, which is always printed (also
/// the all-zero record of a session without a NIC).
static mut RECORD: Option<Record> = None;
fn record() -> &'static mut Option<Record> {
    // SAFETY: KERNEL held, IF=0, nonreentrant poll callback; no borrow
    // survives scheduling and no user pointer is retained.
    unsafe { &mut *ptr::addr_of_mut!(RECORD) }
}
/// The current record, by value; the compositor receives a separate bounded
/// observation through its own private startup page after it is ready.
pub(super) fn current() -> Record {
    record().unwrap_or(DOWN)
}
/// Zero once the service has ended and its memory is gone.
fn word(s: &State, at: u64) -> u64 {
    if s.processes[NET].status == Status::Dead {
        return 0;
    }
    read_word(s.processes[NET].physical(DATA + at))
}
/// The words `STARTED` up to and including `EXPIRES`, read at once: to read a page of a
/// process costs a mapping of its own.
struct Report([u64; REPORT_WORDS]);
const REPORT_WORDS: usize = ((EXPIRES - STARTED) / 8 + 1) as usize;
impl Report {
    const NONE: Self = Self([0; REPORT_WORDS]);
    /// All zero once the service has ended and its memory is gone, as with `word`.
    fn read(s: &State) -> Self {
        if s.processes[NET].status == Status::Dead {
            return Self::NONE;
        }
        Self(read_words(s.processes[NET].physical(DATA + STARTED)))
    }
    fn word(&self, at: u64) -> u64 {
        self.0[((at - STARTED) / 8) as usize]
    }
}
fn put(s: &State, at: u64, value: u64) {
    write_word(s.processes[NET].physical(DATA + at), value);
}

/// The registered process in the slot becomes the service, at the start of the
/// session and as a replacement (window_services.rs).
pub(super) fn start(s: &mut State, epoch: u64) -> Result<(), i64> {
    let service = s.processes[NET].pid;
    let e = m4::engine();
    let network = e.create_network(service).map_err(|v| v.code())?;
    let key = e.check_network(service, network).map_err(|v| v.code())?;
    let entropy = e.create_entropy(service).map_err(|v| v.code())?;
    let mut previous = 0;
    if epoch != EPOCH {
        // SAFETY: as for PUBLISHED: KERNEL held with IF=0, value only.
        previous = unsafe { ptr::addr_of!(LEASED).read() };
        network::restart()?;
    }
    network::bind(service, network, key);
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NETSVC01")),
        (40, epoch),
        (48, network),
        (104, entropy),
        (112, service),
        (176, PROFILE),
        (PREVIOUS, u64::from(previous)),
    ] {
        put(s, at, value);
    }
    // Only the service may use either handle.
    for slot in (0..s.processes.len()).filter(|slot| *slot != NET) {
        let pid = s.processes[slot].pid;
        if e.check_network(pid, network).is_ok() || e.check_entropy(pid, entropy).is_ok() {
            fail(b"NET_FOREIGN_HANDLE");
        }
    }
    clients(s, network, entropy);
    Ok(())
}

/// The tick and the state of the link at the last sample.
type Looked = (u64, Option<u64>, [bool; 3]);
static mut LOOKED: Option<Looked> = None;
/// This runs at every kernel entry, and reading a page of a process is slow. A sample can
/// differ from the last one only when the service or the compositor just ran, the link
/// changed or a tick passed. What the kernel itself does to these processes, such as an end,
/// a replacement or giving up on the service, can wait for that tick.
fn may_differ(s: &State) -> bool {
    let link = [
        network::online(),
        network::cable_out(),
        network::link_exhausted(),
    ];
    let now = (s.ticks, network::usable_link_epoch(), link);
    // SAFETY: as for RECORD: KERNEL held with IF=0 in the nonreentrant poll, value only.
    let before = unsafe { ptr::addr_of_mut!(LOOKED).replace(Some(now)) };
    before != Some(now) || s.current == NET || s.current == COMP
}

/// Samples the service's lease report when it is consistent (even sequence)
/// and prints the record on every change. Untrusted words may only change
/// what is displayed and the address offered to a replacement of the same
/// service, which it could request itself; they never select a grant, PID or
/// kernel action.
pub(super) fn poll(s: &mut State) {
    tick(s);
    if !may_differ(s) {
        return;
    }
    if s.processes[NET].status == Status::Dead {
        if *record() != Some(DOWN) {
            *record() = Some(DOWN);
            print(&DOWN);
        }
        publish_shell(s, &Report::NONE);
        return;
    }
    let r = Report::read(s);
    if !r.word(SEQUENCE).is_multiple_of(2) {
        // Half-written words are not shown. A state that shows none of them still is, so a
        // service that never completes its report cannot keep an expired address on the screen.
        if state(s, &r) != CONNECTED {
            publish_shell(s, &r);
        }
        return;
    }
    let mut next = Record {
        // The C4 TEST profiles end with the service's own exit, which
        // detaches the broker; their records keep the started-only meaning.
        nic: r.word(STARTED) == 1 && (PROFILE != 3 || network::online()),
        ipv4: r.word(ADDRESS) as u32,
        gateway: r.word(GATEWAY) as u32,
        prefix: r.word(PREFIX).min(32) as u8,
        leases: r.word(LEASES),
        withdrawals: r.word(WITHDRAWALS),
    };
    // A withdrawn device/address must not retain an old lease in the UI.
    if !next.nic || next.ipv4 == 0 {
        next.ipv4 = 0;
        next.gateway = 0;
        next.prefix = 0;
    }
    // Another network must not learn the address: only a lease on the current
    // link generation counts. A stopped device keeps the last value, because
    // the kernel cannot see the link until the replacement has started it.
    if network::online() {
        let current = network::usable_link_epoch() == Some(r.word(LINK_EPOCH));
        // SAFETY: as for PUBLISHED.
        unsafe { ptr::addr_of_mut!(LEASED).write(if current { next.ipv4 } else { 0 }) };
    }
    if *record() != Some(next) {
        *record() = Some(next);
        print(&next);
    }
    publish_shell(s, &r);
}

// The destination is the current kernel-owned compositor slot, not a PID or
// pointer from the service. This copy carries observations only. It adds no
// IPC endpoint, raw NIC capability or path back into the network service.
const SHELL_STATUS: u64 = 832;
const SHELL_SEQUENCE: u64 = SHELL_STATUS + 8;
/// The state of the connection and, with a lease, what the page Network shows.
type Shown = [u64; 6];
static mut PUBLISHED: (u64, u64, Option<Shown>) = (0, 0, None);
/// Why there is no connection, or `CONNECTED` for a lease on the current link. The numbers
/// are those of `State` in sdk/examples/window-session/src/network.rs. Only the kernel can tell a
/// disconnected cable from an adapter or a service that stopped.
const WAITING: u64 = 5;
const CONNECTED: u64 = 6;
/// The compositor's report of the state that it shows.
const SHELL_SHOWN: u64 = 944;
static mut SHOWN: u64 = 0;
fn state(s: &State, r: &Report) -> u64 {
    let link_epoch = network::usable_link_epoch();
    if super::RECOVERY {
        3 // This kernel looks for no adapter.
    } else if matches!(s.processes[NET].status, Status::Dead | Status::Dying)
        || r.word(STARTED) != 1
    {
        1 + u64::from(services::off(NET))
    } else if network::link_exhausted() {
        2
    } else if !network::online() {
        3
    } else if network::cable_out() {
        4
    } else if link_epoch.is_none()
        || current().ipv4 == 0
        || (PROFILE == 3 && (link_epoch != Some(r.word(LINK_EPOCH)) || r.word(EXPIRES) <= s.ticks))
    {
        WAITING
    } else {
        CONNECTED
    }
}
fn publish_shell(s: &State, r: &Report) {
    // Bootstrap::decode requires reserved words to be zero. Word 472 is set
    // only after the compositor has validated and copied its whole startup
    // record; replacement processes must perform the same handshake.
    if matches!(s.processes[COMP].status, Status::Dead | Status::Dying)
        || super::word(s, COMP, 472) != 1
    {
        return;
    }
    let seen = super::word(s, COMP, SHELL_SHOWN);
    // SAFETY: as for PUBLISHED.
    if seen <= CONNECTED && seen != unsafe { ptr::addr_of!(SHOWN).read() } {
        // SAFETY: as for PUBLISHED.
        unsafe { ptr::addr_of_mut!(SHOWN).write(seen) };
        print_number(b"NET:SHOWN:", seen);
    }
    // The serial record above describes the device lifetime. The shell shows a usable
    // link, so a carrier-down edge clears its lease before the service withdraws it.
    let state = state(s, r);
    let lease = current();
    let shown = if state == CONNECTED {
        [
            state,
            u64::from(lease.ipv4),
            u64::from(lease.gateway),
            u64::from(lease.prefix),
            u64::from(r.word(NAME_SERVER) as u32),
            r.word(EXPIRES),
        ]
    } else {
        [state, 0, 0, 0, 0, 0]
    };
    let pid = s.processes[COMP].pid;
    // SAFETY: This callback holds KERNEL with IF=0 on the single-core window
    // profile. The value is copied, no reference survives or aliases a write.
    let (previous_pid, previous_sequence, previous) = unsafe { ptr::addr_of!(PUBLISHED).read() };
    if previous_pid == pid && previous == Some(shown) {
        return;
    }
    let sequence = if previous_pid == pid {
        previous_sequence
    } else {
        0
    };
    let Some(next) = sequence.checked_add(2) else {
        return;
    };
    super::put(s, COMP, SHELL_SEQUENCE, next - 1);
    for (index, value) in [u64::from_le_bytes(*b"BARYNET2"), next - 1]
        .into_iter()
        .chain(shown)
        .enumerate()
    {
        super::put(s, COMP, SHELL_STATUS + index as u64 * 8, value);
    }
    super::put(s, COMP, SHELL_SEQUENCE, next);
    // SAFETY: Same exclusive callback and value-only publication as above.
    unsafe {
        ptr::addr_of_mut!(PUBLISHED).write((pid, next, Some(shown)));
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
    let r = current();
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
    *record() = Some(DOWN);
}

/// Service profile word 176: 3 is the resident product profile (with link
/// watch through 0x74). The C4 TEST profiles run the service's client-capable
/// N02 DHCP profile instead: 1 without and 2 with link watch.
const PROFILE: u64 = if cfg!(feature = "test-window-session-net-link") {
    2
} else if cfg!(feature = "test-window-session-net-resolve") {
    1
} else {
    3
};
/// Last network slot: the service alone, or the service and two clients.
pub(super) const LAST: usize = if cfg!(feature = "test-window-session-net-resolve") {
    NET + 2
} else {
    NET
};
#[inline(always)]
pub(super) fn elf(_slot: usize) -> &'static [u8] {
    #[cfg(feature = "test-window-session-net-resolve")]
    if _slot != NET {
        return c4::CLIENT_ELF;
    }
    NETWORK_SERVICE_ELF
}
#[inline(always)]
fn clients(_s: &mut State, _network: u64, _entropy: u64) {
    #[cfg(feature = "test-window-session-net-resolve")]
    c4::manifest(_s, _network, _entropy);
    serial::write(b"NET:MANIFEST:PASS\n");
}
#[inline(always)]
fn tick(s: &mut State) {
    network::broker_tick(s);
    #[cfg(feature = "test-window-session-net-resolve")]
    c4::poll(s);
}
#[cfg(feature = "test-window-session-net-resolve")]
pub(super) use c4::exit;

/// C4 TEST profiles (FR-N01/N02, VM part of FR-H03): the N02 libslirp client
/// manifest of network_dhcp.rs, moved into the window session. Slots 9 and 10
/// run the IPC-only network client; app A's UDP grant is DNS to the libslirp
/// DNS address, app B keeps a non-DNS port and must be refused. The grants are
/// exactly the N02 ones: no client receives a NIC, entropy, launch or block
/// handle, and no session role receives a client endpoint. The kernel ends
/// the run (exit 0x10) once all three network processes exited and their
/// report words and the broker state match the case; the window session
/// itself keeps running until then.
#[cfg(feature = "test-window-session-net-resolve")]
mod c4 {
    use super::*;

    pub(super) const CLIENT_ELF: &[u8] = include_bytes!(env!("NOS_NETWORK_CLIENT_ELF"));
    const LINK: bool = cfg!(feature = "test-window-session-net-link");
    const A: usize = NET + 1;
    const B: usize = NET + 2;
    /// Client mode (startup word 104): 12 the N02 libslirp link case,
    /// 16 one positive and two negative resolutions only (no SOA in the
    /// NXDOMAIN, so RFC 2308 forbids caching it: each repeat queries again).
    /// Mode 15 belongs to the N04 held subgrant helper.
    const MODE: u64 = if LINK { 12 } else { 16 };
    /// The scripted resolver's answer for example.com (93.184.216.34).
    const FIXTURE_ADDRESS: u64 = 0x5db8_d822;
    /// The N02 report words snapshotted at every network-slot exit.
    const OFFSETS: [u64; 35] = [
        240, 400, 408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 504, 512, 520, 528,
        536, 544, 552, 560, 568, 576, 584, 592, 600, 608, 616, 624, 632, 640, 648, 656, 664,
    ];
    /// Diagnostic bound for the whole boot, in kernel ticks.
    const LAST_TICK: u64 = 30_000;
    struct Evidence {
        snapshots: [Option<[u64; 35]>; 3],
        exits: [u64; 3],
    }
    static mut EVIDENCE: Evidence = Evidence {
        snapshots: [None; 3],
        exits: [0; 3],
    };
    fn evidence() -> &'static mut Evidence {
        // SAFETY: KERNEL held, IF=0, nonreentrant exit/poll callbacks; no
        // borrow survives scheduling and no user pointer is retained.
        unsafe { &mut *ptr::addr_of_mut!(EVIDENCE) }
    }
    fn set(s: &State, slot: usize, at: u64, value: u64) {
        write_word(s.processes[slot].physical(DATA + at), value);
    }

    pub(super) fn manifest(s: &mut State, network: u64, entropy: u64) {
        let service = s.processes[NET].pid;
        let e = m4::engine();
        // network_dhcp.rs slirp grants: A = UDP/53 to 192.0.2.3 (libslirp
        // DNS) and TCP 8080..8084; B = TCP 192.0.2.1:8090..8094 and UDP 9001.
        for (at, value) in [
            (120, 8080),
            (128, 8090),
            (136, 53),
            (144, 9001),
            (184, 0xc000_0203),
            (192, 0),
            (200, 0),
            (208, 0),
        ] {
            set(s, NET, at, value);
        }
        for (index, slot) in [A, B].into_iter().enumerate() {
            let app = s.processes[slot].pid;
            let (ingress, send) = channel(e, service, app);
            let (reply, response) = channel(e, app, service);
            let at = 56 + index as u64 * 24;
            for (offset, value) in [(at, ingress), (at + 8, response), (at + 16, app)] {
                set(s, NET, offset, value);
            }
            for (offset, value) in [
                (32, u64::from_le_bytes(*b"NETAPP01")),
                (40, EPOCH),
                (48, send),
                (56, reply),
                (64, service),
                (72, index as u64),
                (80, app),
                (88, 8080 + index as u64 * 10),
                (96, if index == 0 { 53 } else { 9001 }),
                (104, MODE),
            ] {
                set(s, slot, offset, value);
            }
            for handle in [send, reply, network, entropy] {
                require(
                    e.check_network(app, handle).is_err()
                        && e.check_entropy(app, handle).is_err()
                        && e.check_launch(app, handle).is_err()
                        && e.check_block(app, handle, BLOCK_READ).is_err(),
                    b"NET_APP_AUTHORITY",
                );
            }
        }
    }

    /// Snapshot and print the report words of an exiting network slot before
    /// cleanup unmaps it. False for every other slot.
    pub(in super::super) fn exit(s: &State, slot: usize) -> bool {
        let index = match slot {
            NET => 0,
            A => 1,
            B => 2,
            _ => return false,
        };
        require(evidence().snapshots[index].is_none(), b"NET_EXIT_SLOT");
        let mut values = [0; 35];
        for (value, at) in values.iter_mut().zip(OFFSETS) {
            *value = read_word(s.processes[slot].physical(DATA + at));
        }
        let label = [
            b"WINDOWNET:SERVICE:".as_slice(),
            b"WINDOWNET:APP_A:",
            b"WINDOWNET:APP_B:",
        ][index];
        for (at, value) in OFFSETS.iter().zip(values) {
            // LABEL<20-digit offset>:<20-digit value>, as network_dhcp.rs prints.
            let mut digits = [b'0'; 21];
            let mut number = *at;
            for byte in digits[..20].iter_mut().rev() {
                *byte = b'0' + (number % 10) as u8;
                number /= 10;
            }
            digits[20] = b':';
            serial::write(label);
            serial::write(&digits);
            print_number(b"", value);
        }
        require(
            s.last_event.code == 0 && values[0] == 0 && values[1] == 1 && values[17] == 1,
            b"NET_USER_RESULT",
        );
        evidence().snapshots[index] = Some(values);
        evidence().exits[index] = s.ticks;
        true
    }

    pub(super) fn poll(s: &mut State) {
        if s.ticks > LAST_TICK {
            for slot in NET..=B {
                if s.processes[slot].status != Status::Dead {
                    print_number(b"WINDOWNET:TIMEOUT_SLOT:", slot as u64);
                    print_number(
                        b"WINDOWNET:TIMEOUT_STEP:",
                        read_word(s.processes[slot].physical(DATA + 240)),
                    );
                }
            }
            fail(b"NET_TIMEOUT");
        }
        if evidence().snapshots.iter().any(Option::is_none) || !network::finished() {
            return;
        }
        let [service, a, b] = evidence().snapshots.map(Option::unwrap);
        check(&service, &a, &b);
        serial::write(b"WINDOWNET:CASE:PASS\nM1:PASS\n");
        serial::exit(0x10)
    }

    fn subnet_host(address: u64) -> bool {
        address >> 8 == 0xc000_02 && !matches!(address & 0xff, 0 | 1 | 255)
    }

    /// network_dhcp.rs check_slirp for modes 12 and 16. Rejected requests:
    /// A = malformed 1 + Access 1 + NotFound (mode 16: 2, the second from
    /// its own wire query; mode 12: 1); B = malformed 1 + Access 1 + refused Resolve 1
    /// (+ wrong token 1 in mode 12, whose HTTP exchange probes a stale id).
    fn check(service: &[u64; 35], a: &[u64; 35], b: &[u64; 35]) {
        let exits = evidence().exits;
        let (rejected, queries, opened) = if LINK { (7, 3, 1) } else { (7, 3, 0) };
        require(
            service[6] == rejected
                && service[7] == queries
                && service[8] == 0
                && service[9] == opened
                && service[13] == 3
                && service[14] == 0
                && service[15] == 0
                && service[16] == 0
                && service[18] == 0
                && service[19] == 0
                && service[20] == 0,
            b"NET_SERVICE_EVIDENCE",
        );
        // Mode 12: two libslirp leases of the same address, one withdrawal by
        // the link drop, one observed down and two ups (first sample included).
        let (leases, withdrawals, downs, ups) = if LINK { (2, 1, 1, 2) } else { (1, 0, 0, 0) };
        require(
            service[21] == leases
                && service[22] == withdrawals
                && subnet_host(service[23])
                && service[24] == service[23]
                && service[26] > 0
                && service[27] == 0
                && service[33] == downs
                && service[34] == ups,
            b"NET_LEASE_EVIDENCE",
        );
        require(
            a[3] == 0 && a[29] != 0 && a[29] <= exits[1] && a[33] == FIXTURE_ADDRESS && a[34] == 1,
            b"NET_APP_A_EVIDENCE",
        );
        let fixture = if LINK {
            // First answer, withdrawal (592), the app's first Again (632),
            // the re-lease (616), the fresh answer (640) and its address.
            let (withdrawn, rebound) = (service[25], service[28]);
            a[32] == FIXTURE_ADDRESS
                && a[29] < withdrawn
                && withdrawn <= a[30]
                && a[30] <= rebound
                && rebound <= a[31]
        } else {
            // Two NotFound answers, each from its own wire query (harness).
            a[30] == 2
        };
        require(fixture, b"NET_FIXTURE_EVIDENCE");
        let exchange = if LINK {
            b[2] == 1 && b[8] == 77 && b[9] == 1
        } else {
            b[2] == 0 && b[8] == 0 && b[9] == 0
        };
        require(
            exchange && b[29] == 1 && b[33] == 0 && b[34] == 0,
            b"NET_APP_B_EVIDENCE",
        );
        // The service saw the real down edge before withdrawing, and leased
        // again only after the real up edge (N02-T3b kernel summary).
        #[cfg(feature = "test-window-session-net-link")]
        {
            let (down, up) = network::link::check_service();
            require(down <= service[25] && up < service[28], b"NET_LINK_ORDER");
        }
    }
}
