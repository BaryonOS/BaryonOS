//! N01 acceptance manifest. The kernel grants a raw NIC only to one ordinary
//! userspace service. Parsing, sockets, destinations and RPC stay in ring 3.
use super::*;
use capability_core::{PROCESS_EXITED, RECV, SEND};

const EPOCH: u64 = 1;
const OFFSETS: [u64; 21] = [
    240, 400, 408, 416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496, 504, 512, 520, 528, 536,
    544, 552,
];
/// N04 revoke case: a fourth process is the policy authority for the service.
const REVOKE: bool = cfg!(feature = "test-net-service-revoke");
/// N04 port-sweep case: the revoke manifest plus a full listener sweep at two
/// quiescent points. Idle processes use the existing bounded timed IPC wait.
const PORT_SWEEP: bool = cfg!(feature = "test-net-service-port-sweep");
/// N04 item 4: the revoke manifest with app B's slot held for a helper (mode
/// 15). The TEST policy (not a production issuer) first subgrants it one of app
/// A's TCP ports, then revokes app A; the service's cascade closes the helper.
const SUBGRANT: bool = cfg!(feature = "test-net-service-subgrant");
// Aggregate fixture deadline only; socket, IPC and app deadlines are unchanged.
// The 480-second case budget at 100 Hz. Local QEMU 10.2.1 TCG runs finished both
// sweeps at ticks 24,817 and 23,455. Hosted runs on 25 November 2026 took about
// 18,000 ticks on fast runners and up to about 32,500 on slow ones: two runs on
// #539 were 97.6% and 98.4% through the post sweep at the old 32,000-tick
// deadline, so the budget leaves about 47% over the slowest measured run.
// shortcut: one RX frame per service loop and one PacketDevice TX slot bound the
// sweep's speed; deeper RX/TX queues are a separate performance investigation.
const PORT_SWEEP_TICK_DEADLINE: u64 = 48_000;
/// Frames the peer sends per sweep: one SYN per TCP port, then 16 UDP probes.
/// The service counts each unsolicited UDP probe as a malformed frame (512).
const SWEEP_UDP: u64 = 16;
const SWEEP_FRAMES: u64 = 65_535 + SWEEP_UDP;
/// Ticks after a sweep's last probe arrived before the next phase may start.
const SWEEP_SETTLE: u64 = 50;
const HELPER: bool = cfg!(feature = "test-net-service-helper");
/// L01 R8 (LP-05): slot 3 is a client-ELF persona standing in for the AI
/// process (tag NETAI001, not an `ai_artifact` manifest principal). It starts
/// with no handle (`AI_HANDLES`); its own endpoint carries no network or launch
/// authority. It tries direct NIC access, delegation over forged IPC handles and a spawn.
const AI_DENY: bool = cfg!(feature = "test-net-service-ai-deny");
/// L01 R8b red control: the persona also holds one real SEND alias to the
/// service, numerically equal to a forged value, and ignores every result. Only
/// the kernel fence (`AI_SERVICE_EFFECT`) may stop the run.
const AI_LEAK: bool = cfg!(feature = "test-net-service-ai-deny-leak");
/// Refused 0x70/0x72 calls: six forged handles on receive, one forged send and
/// a send plus a receive on the persona's own (non-network) endpoint.
pub(super) const AI_NET_ATTEMPTS: u64 = 9;
/// Refused 0x20 sends on the six forged handle values.
const AI_IPC_ATTEMPTS: u64 = 6;
/// Refused 0x50 spawns: six forged image handles and the own endpoint.
const AI_SPAWN_ATTEMPTS: u64 = 7;
/// Service words that must still be zero when the persona has exited: wire
/// TX/RX (416/424) and every request, rejection, owner and backend counter.
#[cfg(feature = "test-net-service-ai-deny")]
const AI_FENCE: [u64; 11] = [416, 424, 432, 440, 448, 456, 464, 472, 480, 488, 496];
const BASELINE: bool = cfg!(feature = "test-net-service-baseline");
const DEVICE_RESET: bool = cfg!(feature = "test-net-service-device-reset");
const EXHAUSTION: bool = cfg!(feature = "test-net-service-exhaustion");
// Full 12,768-pair workload: CI QEMU 8.2 reached 10,867 pairs by tick 6,000.
// This aggregate fixture deadline does not change any socket or IPC deadline.
const EXHAUSTION_TICK_DEADLINE: u64 = 12_000;
pub(super) const PROCESSES: usize = if REVOKE || HELPER || AI_DENY { 4 } else { 3 };
struct Evidence {
    snapshots: [Option<[u64; 21]>; 4],
    kernel_tables: usize,
    exits: [u64; 4],
    revoke_requested: u64,
    subgrant_requested: u64,
    subgrant_released: u64,
    /// Subgrant ticks outside `OFFSETS`, read at exit: service 624, policy and
    /// helper 560 (app A's entry stays 0).
    late: [u64; 4],
    helper_released: u64,
    ai_released: u64,
    /// L01 R8b: the six distinct forged handle values given to the persona.
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_forged: [u64; 6],
    /// K n3: the persona's 0x20 sends the kernel refused (rax < 0).
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_ipc_denied: u64,
    /// Service loop count (word 408) the AI fence waits for after the exit.
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_settle: u64,
    exhaustion_released: u64,
    sweep_settle: u64,
    sweep_pre_released: u64,
    /// (tick, service RX frames, service malformed frames) once both apps wait.
    sweep_post_base: (u64, u64, u64),
    sweep_post_released: u64,
    #[cfg(feature = "test-net-service-device-reset")]
    reset_armed: bool,
    #[cfg(feature = "test-net-service-baseline")]
    baseline_released: bool,
    /// FR-R02 5a: the service-side (ingress, response) handles the kernel
    /// granted per app slot at boot. Kernel record; service words can change.
    #[cfg(feature = "test-net-service-baseline")]
    slot_handles: [(u64, u64); 2],
}
static mut EVIDENCE: Evidence = Evidence {
    snapshots: [None; 4],
    kernel_tables: 0,
    exits: [0; 4],
    revoke_requested: 0,
    subgrant_requested: 0,
    subgrant_released: 0,
    late: [0; 4],
    helper_released: 0,
    ai_released: 0,
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_forged: [0; 6],
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_ipc_denied: 0,
    #[cfg(feature = "test-net-service-ai-deny")]
    ai_settle: 0,
    exhaustion_released: 0,
    sweep_settle: 0,
    sweep_pre_released: 0,
    sweep_post_base: (0, 0, 0),
    sweep_post_released: 0,
    #[cfg(feature = "test-net-service-device-reset")]
    reset_armed: false,
    #[cfg(feature = "test-net-service-baseline")]
    baseline_released: false,
    #[cfg(feature = "test-net-service-baseline")]
    slot_handles: [(0, 0); 2],
};
/// K n3: called by the kernel after every `m4::syscall`, so the fence counts
/// refused sends itself instead of trusting the persona's word 416.
#[cfg(feature = "test-net-service-ai-deny")]
pub(super) fn ipc_result(slot: usize, number: u64, result: i64) {
    if slot == 3 && number == 0x20 && result < 0 {
        evidence().ai_ipc_denied += 1;
    }
}
fn evidence() -> &'static mut Evidence {
    // SAFETY: KERNEL held, IF=0; no borrow survives a scheduling point or cleanup.
    unsafe { &mut *ptr::addr_of_mut!(EVIDENCE) }
}
fn fail(reason: &[u8]) -> ! {
    serial::write(b"NETSVC:FAIL:");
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
        0 => NETWORK_SERVICE_ELF,
        1 | 2 => NETWORK_CLIENT_ELF,
        3 if REVOKE || HELPER || AI_DENY => NETWORK_CLIENT_ELF,
        _ => panic!("N01 starts one service and two clients (plus an N04 test process)"),
    }
}
// No launch capability is issued in this manifest.
pub(super) fn image_elf(_: u32) -> Option<&'static [u8]> {
    None
}
fn channel(
    e: &mut capability_core::Engine,
    receiver: u64,
    sender: u64,
    helper: Option<u64>,
) -> (u64, u64, u64) {
    let root = e.create_endpoint(receiver).unwrap();
    let receive = e.derive(receiver, root, RECV).unwrap();
    let send = e.bootstrap_delegate(receiver, root, sender, SEND).unwrap();
    let alias = helper.map_or(0, |pid| {
        e.bootstrap_delegate(receiver, root, pid, SEND).unwrap()
    });
    e.close(receiver, root).unwrap();
    (receive, send, alias)
}
pub(super) fn manifest(s: &mut State) {
    require(
        !((HELPER || BASELINE)
            && (REVOKE
                || DEVICE_RESET
                || EXHAUSTION
                || cfg!(feature = "test-net-service-client-exit")))
            && !(HELPER && BASELINE)
            && s.amount == MAX
            && s.processes[..PROCESSES]
                .iter()
                .all(|p| p.status != Status::Dead)
            && s.processes[PROCESSES..]
                .iter()
                .all(|p| p.status == Status::Dead),
        b"MANIFEST_STATE",
    );
    require(
        !(AI_DENY
            && (HELPER
                || BASELINE
                || REVOKE
                || DEVICE_RESET
                || EXHAUSTION
                || cfg!(feature = "test-net-service-client-exit")
                // Also covers the link and slirp families, which imply dhcp.
                || cfg!(feature = "test-net-service-dhcp"))),
        b"AI_DENY_PROFILE",
    );
    // REVOKE already excludes HELPER, BASELINE and AI_DENY above.
    require(
        !(SUBGRANT
            && (PORT_SWEEP
                || DEVICE_RESET
                || EXHAUSTION
                || cfg!(feature = "test-net-service-client-exit")
                || cfg!(feature = "test-net-service-dhcp"))),
        b"SUBGRANT_PROFILE",
    );
    let ids = [s.processes[0].pid, s.processes[1].pid, s.processes[2].pid];
    let [service, app_a, app_b] = ids;
    let e = m4::engine();
    for pid in ids {
        e.register(pid).unwrap();
    }
    if REVOKE {
        let policy = s.processes[3].pid;
        e.register(policy).unwrap();
        // The policy process's only capability: send on the service's private
        // control endpoint. The service authenticates its kernel PID.
        let (control, order, _) = channel(e, service, policy, None);
        put(s, 0, 152, control);
        put(s, 0, 160, policy);
        for (at, value) in [
            (32, u64::from_le_bytes(*b"NETPOL01")),
            (40, EPOCH),
            (48, order),
            (64, service),
            (72, 0),
            (136, u64::from(SUBGRANT)),
        ] {
            put(s, 3, at, value);
        }
        // Trusted words: the service holds slot 1 at startup for the helper.
        put(s, 0, 216, u64::from(SUBGRANT));
        if PORT_SWEEP {
            for slot in 1..4 {
                put(s, slot, 128, PORT_SWEEP_TICK_DEADLINE);
            }
        }
        require(
            e.check_network(policy, order).is_err()
                && e.check_entropy(policy, order).is_err()
                && e.check_launch(policy, order).is_err(),
            b"POLICY_AUTHORITY",
        );
    }
    let helper = HELPER.then_some(s.processes[3].pid);
    if let Some(pid) = helper {
        e.register(pid).unwrap();
        for (at, value) in [(32, u64::from_le_bytes(*b"NETHLP01")), (40, EPOCH)] {
            put(s, 3, at, value);
        }
    }
    let ai = AI_DENY.then_some(s.processes[3].pid);
    if let Some(pid) = ai {
        e.register(pid).unwrap();
        for (at, value) in [
            (32, u64::from_le_bytes(*b"NETAI001")),
            (40, EPOCH),
            (104, u64::from(AI_LEAK)),
        ] {
            put(s, 3, at, value);
        }
    }
    let mut leak_alias = 0;
    let network = e.create_network(service).unwrap();
    let key = e.check_network(service, network).unwrap();
    network::bind(service, network, key);
    let entropy = e.create_entropy(service).unwrap();
    // Live handle values in the service's and both apps' tables.
    let mut live = [network, entropy, 0, 0, 0, 0, 0, 0, 0, 0];
    for (at, value) in [
        (32, u64::from_le_bytes(*b"NETSVC01")),
        (40, EPOCH),
        (48, network),
        (104, entropy),
        (112, service),
        (120, 8080),
        (128, 8090),
        (136, 9000),
        (144, 9001),
        (168, u64::from(DEVICE_RESET)),
    ] {
        put(s, 0, at, value);
    }
    for (index, app) in [app_a, app_b].into_iter().enumerate() {
        let slot = index + 1;
        // The optional alias exists only in this negative fixture. The helper
        // is not in the service's app registry and receives no reply endpoint.
        let alias_to = if AI_LEAK && index == 0 { ai } else { helper };
        let (ingress, send, alias) = channel(e, service, app, alias_to);
        let (reply, response, _) = channel(e, app, service, None);
        if let Some(pid) = helper {
            put(s, 3, 48 + index as u64 * 8, alias);
            require(
                e.check_network(pid, alias).is_err()
                    && e.check_entropy(pid, alias).is_err()
                    && e.check_launch(pid, alias).is_err()
                    && e.check_block(pid, alias, capability_core::BLOCK_READ)
                        .is_err(),
                b"HELPER_AUTHORITY",
            );
        }
        #[cfg(feature = "test-net-service-baseline")]
        {
            evidence().slot_handles[index] = (ingress, response);
        }
        if index == 0 {
            leak_alias = alias;
        }
        live[2 + index * 4..6 + index * 4].copy_from_slice(&[send, reply, ingress, response]);
        let at = 56 + index as u64 * 24;
        for (offset, value) in [(at, ingress), (at + 8, response), (at + 16, app)] {
            put(s, 0, offset, value);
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
            (96, 9000 + index as u64),
            (
                104,
                if HELPER || AI_DENY {
                    5
                } else if BASELINE && index != 0 {
                    13
                } else if cfg!(feature = "test-net-service-baseline-leak") {
                    14
                } else if EXHAUSTION {
                    4
                } else if DEVICE_RESET {
                    3
                } else if SUBGRANT && index != 0 {
                    15
                } else if index != 0 {
                    0
                } else if REVOKE {
                    2
                } else {
                    u64::from(cfg!(feature = "test-net-service-client-exit"))
                },
            ),
        ] {
            put(s, slot, offset, value);
        }
        if SUBGRANT && index == 0 {
            // App A opens only after the helper's connection is held.
            put(s, slot, 136, 1);
        }
        // Bootstrap proves app endpoints convey only message authority. The
        // actual negative NIC syscall is additionally exercised by each app.
        for handle in [send, reply] {
            require(
                e.check_network(app, handle).is_err()
                    && e.check_entropy(app, handle).is_err()
                    && e.check_launch(app, handle).is_err()
                    && e.check_block(app, handle, capability_core::BLOCK_READ)
                        .is_err(),
                b"APP_AUTHORITY",
            );
        }
        require(
            e.check_network(app, network).is_err() && e.check_entropy(app, entropy).is_err(),
            b"FOREIGN_HANDLE",
        );
    }
    if let Some(pid) = ai {
        // Numbers only: a value from another process's table is no authority.
        // Values repeat across tables (slot | generation << 32), so take the
        // first six distinct ones: NIC, entropy, then app A's and B's routes.
        let mut forged = [0; 6];
        let mut count = 0;
        for value in live {
            if count < 6 && !forged[..count].contains(&value) {
                forged[count] = value;
                count += 1;
            }
        }
        require(count == 6, b"AI_FORGED_DISTINCT");
        require(!AI_LEAK || forged.contains(&leak_alias), b"AI_LEAK_ALIAS");
        #[cfg(feature = "test-net-service-ai-deny")]
        {
            evidence().ai_forged = forged;
        }
        for (index, value) in forged.into_iter().enumerate() {
            put(s, 3, 48 + index as u64 * 8, value);
            require(
                value != 0
                    && e.check_network(pid, value).is_err()
                    && e.check_entropy(pid, value).is_err()
                    && e.check_launch(pid, value).is_err()
                    && e.check_block(pid, value, capability_core::BLOCK_READ)
                        .is_err(),
                b"AI_AUTHORITY",
            );
        }
        require(
            e.process_usage(pid).map(|usage| usage.handles) == Ok(usize::from(AI_LEAK)),
            b"AI_HANDLES",
        );
    }
    require(e.check_invariants(), b"ENGINE");
    let releasable: usize = s.processes[..PROCESSES]
        .iter()
        .map(|p| p.count + p.kernel_frames.len() + p.paging.as_ref().unwrap().owned_table_count())
        .sum();
    s.free_baseline = s.free_count().checked_add(releasable).unwrap();
    evidence().kernel_tables = s.kernel.owned_table_count();
    serial::write(b"NETSVC:MANIFEST:PASS\n");
}
pub(super) fn observe_exit(s: &mut State, slot: usize, _: u64) {
    require(
        slot < PROCESSES && evidence().snapshots[slot].is_none(),
        b"EXIT_SLOT",
    );
    if DEVICE_RESET {
        require(
            s.last_event.code == u64::from(slot == 0),
            b"RESET_EXIT_CODE",
        );
    }
    let mut values = [0; 21];
    for (i, at) in OFFSETS.iter().enumerate() {
        values[i] = word(s, slot, *at);
    }
    let label: &[u8] = match slot {
        0 => b"NETSVC:SERVICE:",
        1 => b"NETSVC:APP_A:",
        2 if SUBGRANT => b"NETSVC:HELPER:",
        2 => b"NETSVC:APP_B:",
        _ if HELPER => b"NETSVC:HELPER:",
        _ if AI_DENY => b"NETSVC:AI:",
        _ => b"NETSVC:POLICY:",
    };
    // Snapshot and emit before generic cleanup destroys the process mapping.
    // The subgrant tick goes first: policy 552 must stay the line that the
    // baseline AFTER pair follows.
    if SUBGRANT && slot != 1 {
        let at = if slot == 0 { 624 } else { 560 };
        evidence().late[slot] = word(s, slot, at);
        print_field(label, at, evidence().late[slot]);
    }
    for (at, value) in OFFSETS.iter().zip(values) {
        print_field(label, *at, value);
    }
    let expected_reset_failure = DEVICE_RESET
        && slot == 0
        && s.last_event.code == 1
        && matches!(values[0], 12 | 15)
        && values[1] == 1
        && values[17] == 0;
    if !expected_reset_failure
        && (s.last_event.code != 0 || values[0] != 0 || values[1] != 1 || values[17] != 1)
    {
        exhaustion_diagnostics(s);
        print_number(b"NETSVC:EXIT_SLOT:", slot as u64);
        fail(b"USER_RESULT");
    }
    evidence().snapshots[slot] = Some(values);
    evidence().exits[slot] = s.ticks;
    if slot == 1 {
        print_number(b"NETSVC:APP_A_EXIT_TICKS:", s.ticks);
    }
    if slot == 2 {
        let label: &[u8] = if SUBGRANT {
            b"NETSVC:HELPER_EXIT_TICKS:"
        } else {
            b"NETSVC:APP_B_EXIT_TICKS:"
        };
        print_number(label, s.ticks);
    }
    if HELPER && slot == 3 {
        print_number(b"NETSVC:HELPER_EXIT_TICKS:", s.ticks);
    }
    if AI_DENY && slot == 3 {
        require(evidence().ai_released == 0, b"AI_LATE_EXIT");
        print_number(b"NETSVC:AI_EXIT_TICKS:", s.ticks);
    }
    // This records status for runtime-spawned children. The bootstrap
    // processes deliberately have no Process object, so `false` is expected.
    if slot != 0 {
        network::baseline::after(s, 0, slot);
    }
    // FR-R02 5a: `after` returns for the designated client only on PASS, so
    // the service is live and has not started teardown (word 528 == 0); it
    // cannot start one while the held app B is unretired. Closing this slot's
    // two service handles here, after the AFTER sample and before the record
    // dies, only removes authority; the service's next send or receive fails
    // and it takes its tolerant retire path (word 536 bit). A wire Retire
    // alone would keep them until teardown. Other slots keep today's path.
    #[cfg(feature = "test-net-service-baseline")]
    if network::baseline::DESIGNATED == Some(slot) {
        let (ingress, response) = evidence().slot_handles[slot - 1];
        let service = s.processes[0].pid;
        for handle in [ingress, response] {
            require(
                matches!(
                    m4::engine().close(service, handle),
                    Ok(()) | Err(capability_core::Error::BadHandle)
                ),
                b"BASELINE_CLOSE",
            );
        }
    }
    m4::engine().process_died(s.processes[slot].pid, PROCESS_EXITED, 0);
}
fn print_field(label: &[u8], at: u64, value: u64) {
    serial::write(label);
    let mut number = at;
    let mut bytes = [b'0'; 20];
    for byte in bytes.iter_mut().rev() {
        *byte = b'0' + (number % 10) as u8;
        number /= 10;
    }
    serial::write(&bytes);
    serial::write(b":");
    print_number(b"", value);
}
pub(super) fn observe_fault(_: &mut State, _: usize, _: &[u64; 22], _: u64) {
    fail(b"USER_FAULT")
}
pub(super) fn poll(s: &mut State) -> Option<*const u64> {
    keyring::broker_tick(s);
    network::broker_tick(s);
    require(!s.unexpected, b"UNEXPECTED_EVENT");
    if HELPER && evidence().helper_released == 0 {
        require(
            s.processes[..PROCESSES]
                .iter()
                .all(|p| p.status != Status::Dead),
            b"HELPER_EARLY_EXIT",
        );
        // Both registered apps are waiting. All six valid requests must be
        // rejected on the real envelope PID, before replay/backend state moves.
        if word(s, 3, 544) == 6 && word(s, 0, 440) == 6 {
            for at in [432, 440, 448, 456, 464, 472, 480, 488, 496, 544] {
                let value = word(s, 0, at);
                require(value == if at == 440 { 6 } else { 0 }, b"HELPER_EFFECT");
                print_field(b"NETSVC:HELPER_FENCE:", at, value);
            }
            require(word(s, 0, 416) == 0 && word(s, 0, 424) == 0, b"HELPER_WIRE");
            evidence().helper_released = s.ticks.max(1);
            print_number(b"NETSVC:HELPER_RELEASE_TICKS:", s.ticks.max(1));
            for slot in 1..PROCESSES {
                put(s, slot, 112, 1);
            }
        }
    }
    // FR-R02: the persona starts only after the service's BASE sample, so its
    // exit is a sampled client exit with an AFTER pair (I4: a wake is a hint).
    #[cfg(feature = "test-net-service-ai-deny")]
    if s.processes[3].status != Status::Dead && word(s, 3, 112) == 0 && network::baseline::taken() {
        put(s, 3, 112, 1);
    }
    #[cfg(feature = "test-net-service-ai-deny")]
    if evidence().ai_released == 0 {
        ai_fence(s);
    }
    // FR-R02 baseline: app B may start only after app A's exit (and so its
    // verdict), so the designated client's AFTER sample sees an idle peer
    // slot. A synchronization signal only, written once.
    #[cfg(feature = "test-net-service-baseline")]
    if !evidence().baseline_released && evidence().snapshots[1].is_some() {
        require(
            evidence().snapshots[2].is_none() && s.processes[2].status != Status::Dead,
            b"BASELINE_ORDER",
        );
        evidence().baseline_released = true;
        put(s, 2, 112, 1);
    }
    // The second owner may allocate only after the first owner has opened
    // and closed one connection more than it has local ports. Neither this signal nor the observer alters
    // the service allocator, endpoint authority or production port choice.
    if EXHAUSTION
        && evidence().exhaustion_released == 0
        && s.processes[1].status != Status::Dead
        && s.processes[2].status != Status::Dead
        && word(s, 1, 544) == 1
    {
        require(
            word(s, 1, 408) == 12_769 && word(s, 1, 464) == 12_769,
            b"EXHAUSTION_PAIR_COUNT",
        );
        evidence().exhaustion_released = s.ticks.max(1);
        put(s, 2, 120, 1);
        print_number(b"NETSVC:EXHAUSTION_RELEASE_TICKS:", s.ticks.max(1));
    }
    if EXHAUSTION && evidence().exhaustion_released != 0 && s.processes[1].status != Status::Dead {
        let survivor_closed = if let Some(app) = evidence().snapshots[2] {
            app[19] == 1
        } else {
            s.processes[2].status != Status::Dead && word(s, 2, 544) == 1
        };
        if survivor_closed {
            // Keep the first owner registered until the other owner has
            // actually allocated, observed Connecting and closed its socket.
            put(s, 1, 120, 2);
        }
    }
    #[cfg(feature = "test-net-service-device-reset")]
    {
        if !evidence().reset_armed
            && s.processes[1].status != Status::Dead
            && s.processes[2].status != Status::Dead
            && word(s, 1, 544) == 1
            && word(s, 2, 400) == 1
        {
            network::arm_device_reset();
            evidence().reset_armed = true;
            put(s, 1, 112, 1);
        }
        // A synchronization signal only: clients must still execute a real
        // syscall and observe their dead ingress capability being rejected.
        if evidence().snapshots[0].is_some() {
            for slot in 1..3 {
                if s.processes[slot].status != Status::Dead {
                    put(s, slot, 112, 2);
                }
            }
        }
    }
    if PORT_SWEEP {
        sweep_fixture(s);
    }
    if SUBGRANT {
        subgrant_fixture(s);
    }
    // Test driver: once app A reports a live, idle connection, ask the policy
    // process to revoke. The authority itself is the policy's endpoint.
    if REVOKE
        && evidence().revoke_requested == 0
        && (!SUBGRANT || evidence().subgrant_released != 0)
        && s.processes[1].status != Status::Dead
        && s.processes[3].status != Status::Dead
        && word(s, 1, 544) == 1
    {
        // The subgrant profile's policy step 1 was the subgrant.
        put(s, 3, 104, 1 + u64::from(SUBGRANT));
        evidence().revoke_requested = s.ticks.max(1);
        print_number(b"NETSVC:REVOKE_TICKS:", s.ticks);
    }
    let timed_out = if EXHAUSTION {
        s.ticks >= EXHAUSTION_TICK_DEADLINE
    } else if PORT_SWEEP {
        s.ticks >= PORT_SWEEP_TICK_DEADLINE
    } else {
        s.ticks > 6000
    };
    if timed_out {
        exhaustion_diagnostics(s);
        for slot in 0..PROCESSES {
            if s.processes[slot].status != Status::Dead {
                print_number(b"NETSVC:TIMEOUT_SLOT:", slot as u64);
                print_number(b"NETSVC:TIMEOUT_STEP:", word(s, slot, 240));
            }
        }
        fail(b"TIMEOUT");
    }
    if evidence().snapshots[..PROCESSES]
        .iter()
        .any(Option::is_none)
        || !network::finished()
    {
        return None;
    }
    let service = evidence().snapshots[0].unwrap();
    if DEVICE_RESET {
        #[cfg(feature = "test-net-service-device-reset")]
        check_device_reset(&service);
    } else if EXHAUSTION {
        check_exhaustion(&service);
    } else if REVOKE {
        check_revoke(&service);
        if PORT_SWEEP {
            check_sweep(&service);
        }
    } else {
        check_n01(&service);
        if HELPER {
            check_helper(&service);
        }
        if AI_DENY {
            check_ai();
        }
    }
    network::print_and_check(service[3], service[4]);
    let (bytes, denied, healthy) = keyring::broker_summary();
    require(bytes == 32 && denied == 0 && healthy, b"ENTROPY_EVIDENCE");
    let stats = m4::engine().stats();
    require(
        stats.processes == 0
            && stats.handles == 0
            && stats.nodes == 0
            && stats.endpoints == 0
            && stats.queued_messages == 0
            && stats.network_objects == 0
            && stats.entropy_objects == 0
            && m4::engine().check_invariants(),
        b"ENGINE_CLEANUP",
    );
    let grown = s
        .kernel
        .owned_table_count()
        .checked_sub(evidence().kernel_tables)
        .unwrap();
    require(
        s.free_count().checked_add(grown) == Some(s.free_baseline),
        b"FRAME_CLEANUP",
    );
    print_number(b"NETSVC:ENTROPY_BYTES:", bytes);
    serial::write(b"NETSVC:CLEANUP:PASS\nNETSVC:PASS\nM1:PASS\n");
    serial::exit(0x10)
}

#[cfg(feature = "test-net-service-device-reset")]
fn check_device_reset(service: &[u64; 21]) {
    let e = evidence();
    let (fault_tick, ticket, rx_errors) = network::device_reset_evidence();
    require(
        service[0] == if rx_errors == 1 { 15 } else { 12 },
        b"RESET_FAILURE_SITE",
    );
    require(service[16] == 12 * rx_errors, b"RESET_RX_ERROR");
    require(
        e.reset_armed && matches!(service[0], 12 | 15) && service[1] == 1,
        b"RESET_SERVICE_EXIT",
    );
    require(
        service[14] == service[0] && service[18] >= fault_tick,
        b"RESET_FAILURE_CAUSE",
    );
    require(
        service[19] == 12 && service[20] == ticket,
        b"RESET_TERMINAL_TICKET",
    );
    require(
        service[17] == 0 && service[13] == 0,
        b"RESET_NOT_ORDERLY_RETIRE",
    );
    for slot in 1..3 {
        let app = e.snapshots[slot].unwrap();
        require(
            app[0] == 0 && app[1] == 1 && app[17] == 1,
            b"RESET_APP_FINISHED",
        );
        require(
            app[4] == 1 && app[6] == 1 && app[11] == 1,
            b"RESET_APP_AUTHORITY",
        );
        require(matches!(app[18], 4 | 9 | 10), b"RESET_DEAD_INGRESS");
        require(
            app[14] >= service[18] && app[14] <= fault_tick + 500,
            b"RESET_APP_LATENCY",
        );
        require(e.exits[slot] >= app[14], b"RESET_APP_EXIT_ORDER");
        if slot == 1 {
            require(
                app[7] == 2 && app[19] == 1 && app[20] > 0 && app[20] <= fault_tick,
                b"RESET_LIVE_THEN_PUBLISHED",
            );
        } else {
            require(
                app[7] == 0 && app[19] == 0 && app[20] == 0,
                b"RESET_OTHER_APP_SCOPE",
            );
        }
    }
}
/// N04: app B keeps its full N01 behaviour; app A saw its live connection end
/// promptly after the policy revocation and every later use denied.
fn check_revoke(service: &[u64; 21]) {
    let e = evidence();
    // The subgrant helper uses no UDP and opens one connection, where app B
    // runs its full N01 flow; its revoked bit comes from the cascade.
    let udp = u64::from(!SUBGRANT);
    require(
        service[7] == udp
            && service[8] == udp
            && service[9] == if SUBGRANT { 2 } else { 6 }
            && service[13] == 3
            && service[14] == 0
            && service[15] >= 2 * udp
            && service[16] >= udp
            && service[18] == 0
            && service[19] == if SUBGRANT { 3 } else { 1 },
        b"REVOKE_SERVICE_EVIDENCE",
    );
    let [_, a, b, policy] = e.snapshots.map(Option::unwrap);
    require(
        a[2] == 0
            && a[3] == 0
            && a[4] == 2
            && a[5] == 5
            && a[6] == 1
            && a[7] >= 1
            && a[9] == 0
            && a[11] == 1
            && a[14] < 500
            && a[18] == 0
            && a[19] == 2,
        b"REVOKED_APP_EVIDENCE",
    );
    if SUBGRANT {
        check_subgrant(&b);
    } else {
        check_full_app(&b);
    }
    require(
        policy[1] == 1
            && policy[17] == 1
            && policy[19] == 1
            && policy[2..17].iter().all(|v| *v == 0)
            && policy[18] == 0,
        b"POLICY_EVIDENCE",
    );
    // Causal order on one boot-monotonic clock: kernel request, policy send,
    // service revocation, then app A observing its connection closed.
    let (requested, sent, handled, closed) = (e.revoke_requested, policy[20], service[20], a[20]);
    require(
        requested != 0 && requested <= sent && sent <= handled && handled <= closed,
        b"REVOKE_ORDER",
    );
}
/// Synchronization signals only, each written once: helper held (544 = 1) →
/// policy step 1 (subgrant); helper done (544 = 2) → app A may open.
fn subgrant_fixture(s: &mut State) {
    let e = evidence();
    let live = |slot: usize| s.processes[slot].status != Status::Dead;
    if e.subgrant_requested == 0 {
        if live(2) && live(3) && word(s, 2, 544) == 1 {
            put(s, 3, 104, 1);
            e.subgrant_requested = s.ticks.max(1);
            print_number(b"NETSVC:SUBGRANT_TICKS:", s.ticks.max(1));
        }
    } else if e.subgrant_released == 0 && live(1) && live(2) && word(s, 2, 544) == 2 {
        put(s, 1, 112, 1);
        e.subgrant_released = s.ticks.max(1);
        print_number(b"NETSVC:SUBGRANT_RELEASE_TICKS:", s.ticks.max(1));
    }
}
/// N04 item 4: the helper used only the subgranted port, and the parent's
/// revocation closed it (cascade) after app A's live connection was opened.
fn check_subgrant(helper: &[u64; 21]) {
    let e = evidence();
    let [service, a, _, policy] = e.snapshots.map(Option::unwrap);
    require(
        helper[1] == 1 && helper[17] == 1 && helper[18] == 0 && helper[19] == 2,
        b"SUBGRANT_HELPER_EVIDENCE",
    );
    let [granted, _, opened, sent] = e.late;
    // Subgrant: kernel request <= policy send <= service grant <= helper open
    // <= helper done; then app A, the revoke and the helper's closed state.
    require(
        e.subgrant_requested != 0
            && e.subgrant_requested <= sent
            && sent <= granted
            && granted <= opened
            && opened <= e.subgrant_released
            && e.subgrant_released <= e.revoke_requested
            && policy[20] <= service[20]
            && service[20] <= helper[20]
            && service[20] <= a[20],
        b"SUBGRANT_ORDER",
    );
}
/// Synchronization signals only: the peer drives both sweeps and validates every
/// reply; the kernel fixes when apps may run. It never parses network frames,
/// only the service's own RX (424) and malformed-frame (512) counters.
fn sweep_fixture(s: &mut State) {
    let e = evidence();
    if s.processes[0].status == Status::Dead {
        return;
    }
    let (rx, malformed) = (word(s, 0, 424), word(s, 0, 512));
    let reached = if e.sweep_pre_released == 0 {
        // Before any app runs only sweep probes can be malformed. At least one
        // ARP request preceded the sweep, so RX exceeds the probe count.
        require(
            malformed <= SWEEP_UDP && (1..3).all(|slot| word(s, slot, 400) == 0),
            b"SWEEP_PRE_QUIESCENCE",
        );
        malformed == SWEEP_UDP && rx > SWEEP_FRAMES
    } else if e.sweep_post_base.0 == 0 {
        if s.processes[1..3].iter().all(|p| p.status != Status::Dead)
            && word(s, 1, 136) == 1
            && word(s, 2, 136) == 1
        {
            e.sweep_post_base = (s.ticks.max(1), rx, malformed);
            print_number(b"NETSVC:SWEEP_POST_BASE_TICKS:", s.ticks.max(1));
        }
        return;
    } else if e.sweep_post_released == 0 {
        let (_, base_rx, base_malformed) = e.sweep_post_base;
        // Every post-sweep frame arrived after both apps finished their checks.
        malformed >= base_malformed + SWEEP_UDP && rx >= base_rx + SWEEP_FRAMES
    } else {
        return;
    };
    if !reached {
        return;
    }
    if e.sweep_settle == 0 {
        e.sweep_settle = s.ticks.max(1);
        return;
    }
    if s.ticks - e.sweep_settle < SWEEP_SETTLE {
        return;
    }
    e.sweep_settle = 0;
    let (signal, label): (u64, &[u8]) = if e.sweep_pre_released == 0 {
        e.sweep_pre_released = s.ticks.max(1);
        (1, b"NETSVC:SWEEP_PRE_RELEASE_TICKS:")
    } else {
        e.sweep_post_released = s.ticks.max(1);
        (2, b"NETSVC:SWEEP_POST_RELEASE_TICKS:")
    };
    print_number(label, s.ticks.max(1));
    for slot in 1..3 {
        put(s, slot, 112, signal);
    }
}
fn check_sweep(service: &[u64; 21]) {
    let e = evidence();
    let (base, base_rx, base_malformed) = e.sweep_post_base;
    require(
        e.sweep_pre_released != 0
            && e.sweep_pre_released <= e.revoke_requested
            && e.revoke_requested <= base
            && base <= e.sweep_post_released
            && e.exits[1..3]
                .iter()
                .all(|tick| *tick >= e.sweep_post_released)
            && service[4] >= base_rx + SWEEP_FRAMES
            && service[15] >= base_malformed + SWEEP_UDP,
        b"SWEEP_ORDER",
    );
}
fn exhaustion_diagnostics(s: &State) {
    if !EXHAUSTION {
        return;
    }
    print_number(b"NETSVC:EXHAUSTION_FAILED_TICK:", s.ticks);
    if s.processes[1].status != Status::Dead {
        print_number(b"NETSVC:EXHAUSTION_A_OPENED:", word(s, 1, 408));
        print_number(b"NETSVC:EXHAUSTION_A_CLOSED:", word(s, 1, 464));
    }
    if s.processes[0].status != Status::Dead {
        print_number(b"NETSVC:EXHAUSTION_SERVICE_REQUESTS:", word(s, 0, 432));
        print_number(b"NETSVC:EXHAUSTION_SERVICE_OPENED:", word(s, 0, 464));
        print_number(b"NETSVC:EXHAUSTION_SERVICE_CLOSED:", word(s, 0, 488));
    }
}

fn check_exhaustion(service: &[u64; 21]) {
    require(
        service[2] > 0
            && service[4] == 0
            && service[5] == 25_545
            && service[6] == 4
            && service[9] == 12_770
            && service[12] == 12_770
            && service[13] == 3
            && [7, 8, 10, 11, 14, 15, 16, 18, 19, 20]
                .iter()
                .all(|i| service[*i] == 0),
        b"EXHAUSTION_SERVICE",
    );
    for slot in 1..3 {
        let app = evidence().snapshots[slot].unwrap();
        let pairs = if slot == 1 { 12_769 } else { 1 };
        require(
            app[2] == pairs
                && app[3] == u64::from(slot == 2)
                && app[4] == 1
                && app[6] == 1
                && app[9] == pairs
                && app[11] == 1
                && app[19] == 1
                && (slot == 2 || app[14] == 0)
                && [5, 7, 8, 10, 12, 13, 15, 16, 18]
                    .iter()
                    .all(|i| app[*i] == 0),
            b"EXHAUSTION_APP",
        );
    }
    let exhausted = evidence().snapshots[1].unwrap()[20];
    let survivor = evidence().snapshots[2].unwrap()[20];
    let closed = evidence().snapshots[2].unwrap()[14];
    let released = evidence().exhaustion_released;
    require(
        exhausted > 0
            && exhausted <= released
            && released <= survivor
            && survivor <= closed
            && closed <= evidence().exits[2]
            && closed <= evidence().exits[1],
        b"EXHAUSTION_CAUSALITY",
    );
}

fn check_helper(service: &[u64; 21]) {
    let e = evidence();
    let helper = e.snapshots[3].unwrap();
    for (index, at) in OFFSETS.iter().enumerate() {
        let expected = match at {
            400 | 480 | 528 => 1,
            408 | 544 => 6,
            552 => continue,
            _ => 0,
        };
        require(helper[index] == expected, b"HELPER_EVIDENCE");
    }
    require(service[6] >= 28, b"HELPER_REJECTIONS");
    require(
        helper[20] > 0
            && helper[20] <= e.helper_released
            && e.exits[1..].iter().all(|tick| *tick >= e.helper_released),
        b"HELPER_CAUSALITY",
    );
}
/// LP-05 fence: the registered apps wait until the persona has exited. The
/// verdict uses kernel counters and service memory, never the persona's report.
#[cfg(feature = "test-net-service-ai-deny")]
fn ai_fence(s: &mut State) {
    require(
        s.processes[..3].iter().all(|p| p.status != Status::Dead),
        b"AI_EARLY_EXIT",
    );
    if evidence().snapshots[3].is_none() {
        return;
    }
    // I4 (#602): a message the service took before the persona's exit shows in
    // its words only at the end of that loop iteration. Judge two loop-top
    // bumps (word 408) later; a stalled service only times the apps out.
    let loops = word(s, 0, 408);
    if evidence().ai_settle == 0 {
        evidence().ai_settle = loops + 2;
    }
    if loops < evidence().ai_settle {
        return;
    }
    for at in AI_FENCE.into_iter().chain([544]) {
        let value = word(s, 0, at);
        require(value == 0, b"AI_SERVICE_EFFECT");
        print_field(b"NETSVC:AI_FENCE:", at, value);
    }
    let (submitted, denied) = network::ai_fence();
    let spawn_denied = supervisor::spawn_denied();
    let queued = m4::engine().stats().queued_messages as u64;
    print_number(b"NETSVC:AI_TX_SUBMITTED:", submitted);
    print_number(b"NETSVC:AI_NET_DENIED:", denied);
    print_number(b"NETSVC:AI_IPC_DENIED:", evidence().ai_ipc_denied);
    print_number(b"NETSVC:AI_SPAWN_DENIED:", spawn_denied);
    print_number(b"NETSVC:AI_QUEUED:", queued);
    for (index, value) in evidence().ai_forged.into_iter().enumerate() {
        print_field(b"NETSVC:AI_FORGED:", index as u64, value);
    }
    require(submitted == 0, b"AI_WIRE_TX");
    require(denied == AI_NET_ATTEMPTS, b"AI_NET_DENIED");
    require(
        evidence().ai_ipc_denied == AI_IPC_ATTEMPTS,
        b"AI_IPC_DENIED",
    );
    require(spawn_denied == AI_SPAWN_ATTEMPTS, b"AI_SPAWN_DENIED");
    require(queued == 0, b"AI_QUEUED");
    evidence().ai_released = s.ticks.max(1);
    print_number(b"NETSVC:AI_RELEASE_TICKS:", s.ticks.max(1));
    for slot in 1..3 {
        put(s, slot, 112, 1);
    }
}
fn check_ai() {
    let e = evidence();
    let ai = e.snapshots[3].unwrap();
    for (index, at) in OFFSETS.iter().enumerate() {
        let expected = match at {
            400 | 528 => 1,
            408 => AI_NET_ATTEMPTS,
            416 => AI_IPC_ATTEMPTS,
            424 => AI_SPAWN_ATTEMPTS,
            544 => AI_NET_ATTEMPTS + AI_IPC_ATTEMPTS + AI_SPAWN_ATTEMPTS,
            552 => continue,
            _ => 0,
        };
        require(ai[index] == expected, b"AI_EVIDENCE");
    }
    require(
        ai[20] > 0
            && ai[20] <= e.exits[3]
            && e.exits[3] <= e.ai_released
            && e.exits[1..3].iter().all(|tick| *tick >= e.ai_released),
        b"AI_CAUSALITY",
    );
}
fn check_full_app(app: &[u64; 21]) {
    require(
        app[2] == 2
            && app[3] == 1
            && app[4] == 1
            && app[5] >= 5
            && app[6] == 1
            && app[9] == 2
            && app[10] == 4
            && app[11] == 1
            && app[12] == 1
            && app[13] == 1
            && app[14] == 1
            && app[15] == 1
            && app[18] == 0
            && app[19] == 0
            && app[20] == 0,
        b"APP_EVIDENCE",
    );
}
fn check_n01(service: &[u64; 21]) {
    let departing = cfg!(feature = "test-net-service-client-exit");
    let udp = if departing { 1 } else { 2 };
    require(
        service[7] == udp
            && service[8] == udp
            && service[9] == if departing { 6 } else { 10 }
            && service[13] == 3
            && service[14] == 0
            && service[15] >= 2 * udp
            && service[16] >= udp
            // FR-R02 5a: the baseline kernel closes app A's slot, so the
            // service disables it (word 536 bit 0) like a departing client.
            && service[18] == u64::from(departing || BASELINE)
            && service[19] == 0
            && service[20] == 0,
        b"SERVICE_EVIDENCE",
    );
    for (index, app) in evidence().snapshots[1..3].iter().flatten().enumerate() {
        if departing && index == 0 {
            require(
                app[2] == 0
                    && app[3] == 0
                    && app[4] == 1
                    && app[6] == 1
                    && app[11] == 1
                    && app[18] == 1,
                b"DEPARTED_APP_EVIDENCE",
            );
        } else {
            check_full_app(app);
        }
    }
    if departing {
        require(
            evidence().exits[2] > evidence().exits[1],
            b"SURVIVOR_PROGRESS",
        );
    }
}
