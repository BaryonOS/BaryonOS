//! H03-T3b TEST-only trusted boot bindings for the VM-SND-1 audio broker.
//! Row 2 proves fixture creation and authority separation. Row 3
//! (`test-h03-audio-ipc`) adds scripted ring-3 request/reply over the same
//! four ingresses; the PCM output path is a later slice.
use super::*;
use capability_core::{Cap, Error, Message, DERIVE, RECV, SEND};

const BROKER: usize = 0;
const CLIENTS: [usize; 2] = [1, 2];
const LANES: usize = 2; // Private control and data for each client.
                        // Row 3 adds one SEND|DERIVE control-ingress handle per client (CE2).
const CE2_HANDLES: usize = if cfg!(feature = "test-h03-audio-ipc") {
    2
} else {
    0
};

fn fail(reason: &[u8]) -> ! {
    serial::write(b"H03:BOOTSTRAP:FAIL:");
    serial::write(reason);
    serial::write(b"\n");
    serial::exit(0x11)
}

pub fn manifest(state: &mut State) {
    if state.amount != 2 || state.fault || state.exited || state.unexpected {
        fail(b"MANIFEST_STATE");
    }
    // The sdk-app base boots broker and ordinary client. The assistive client
    // is a separate process with the same temporary ELF until its own probe.
    state.amount = 3;
    #[cfg(not(feature = "test-h03-audio-ipc"))]
    state.spawn_process_from(CLIENTS[1], SDK_APP_ELF);
    #[cfg(feature = "test-h03-audio-ipc")]
    state.spawn_process_from(CLIENTS[1], H03_IPC_ELF);
    state.audit();
    let broker = state.processes[BROKER].pid;
    let clients = [
        state.processes[CLIENTS[0]].pid,
        state.processes[CLIENTS[1]].pid,
    ];
    if !(broker < clients[0] && clients[0] < clients[1]) {
        fail(b"PID_ORDER");
    }
    let engine = m4::engine();
    for pid in [broker, clients[0], clients[1]] {
        engine.register(pid).unwrap_or_else(|_| fail(b"REGISTER"));
    }

    let mut ingress_recv = [[0u64; LANES]; CLIENTS.len()];
    let mut ingress_send = [[0u64; LANES]; CLIENTS.len()];
    let mut reply_recv = [0u64; CLIENTS.len()];
    let mut reply_send = [0u64; CLIENTS.len()];
    // Row 3 (CE2): one SEND|DERIVE handle per client to its control ingress.
    let mut derivable = [0u64; CLIENTS.len()];
    for (client_index, client) in clients.into_iter().enumerate() {
        for lane in 0..LANES {
            let root = engine
                .create_capless_endpoint(broker)
                .unwrap_or_else(|_| fail(b"INGRESS_CREATE"));
            ingress_recv[client_index][lane] = engine
                .derive(broker, root, RECV)
                .unwrap_or_else(|_| fail(b"INGRESS_RECV"));
            ingress_send[client_index][lane] = engine
                .bootstrap_delegate(broker, root, client, SEND)
                .unwrap_or_else(|_| fail(b"INGRESS_SEND"));
            if cfg!(feature = "test-h03-audio-ipc") && lane == 0 {
                derivable[client_index] = engine
                    .bootstrap_delegate(broker, root, client, SEND | DERIVE)
                    .unwrap_or_else(|_| fail(b"INGRESS_DERIVABLE"));
            }
            engine
                .close(broker, root)
                .unwrap_or_else(|_| fail(b"INGRESS_ROOT_CLOSE"));
        }
        let root = engine
            .create_endpoint(client)
            .unwrap_or_else(|_| fail(b"REPLY_CREATE"));
        reply_recv[client_index] = engine
            .derive(client, root, RECV)
            .unwrap_or_else(|_| fail(b"REPLY_RECV"));
        reply_send[client_index] = engine
            .bootstrap_delegate(client, root, broker, SEND)
            .unwrap_or_else(|_| fail(b"REPLY_SEND"));
        engine
            .close(client, root)
            .unwrap_or_else(|_| fail(b"REPLY_ROOT_CLOSE"));
    }

    // The negative uses a syntactically valid message. A bogus attached
    // handle still returns Access at each capless ingress before lookup.
    let mut attached = Message::new();
    attached.caps[0] = Cap {
        handle: 0,
        rights: RECV,
    };
    let before = engine.stats();
    for (client_index, client) in clients.into_iter().enumerate() {
        for lane in 0..LANES {
            let sender = ingress_send[client_index][lane];
            if engine.check_endpoint(client, sender, SEND).is_err()
                || engine.check_endpoint(client, sender, RECV).is_ok()
                || engine
                    .check_endpoint(broker, ingress_recv[client_index][lane], RECV)
                    .is_err()
            {
                fail(b"INGRESS_BOUNDARY");
            }
            for count in [1, 2] {
                attached.cap_count = count;
                attached.caps[1] = if count == 2 {
                    attached.caps[0]
                } else {
                    Cap::EMPTY
                };
                if engine.send(client, sender, &attached) != Err(Error::Access)
                    || engine.stats() != before
                {
                    fail(b"INGRESS_ATTACHMENT");
                }
            }
        }
        if engine
            .check_endpoint(client, reply_recv[client_index], RECV)
            .is_err()
            || engine
                .check_endpoint(client, reply_recv[client_index], SEND)
                .is_ok()
            || engine
                .check_endpoint(broker, reply_send[client_index], SEND)
                .is_err()
        {
            fail(b"REPLY_BOUNDARY");
        }
    }
    if before.processes != 3
        || before.endpoints != 6
        || before.handles != 12 + CE2_HANDLES
        || before.queued_messages != 0
        || !engine.check_invariants()
    {
        fail(b"ENGINE_STATE");
    }
    serial::write(b"H03:BOOTSTRAP:PASS\n");
    #[cfg(not(feature = "test-h03-audio-ipc"))]
    serial::exit(0x10);
    #[cfg(feature = "test-h03-audio-ipc")]
    ipc::setup(
        state,
        broker,
        clients,
        ipc::Bindings {
            ingress_recv,
            ingress_send,
            reply_recv,
            reply_send,
            derivable,
        },
    );
}

#[cfg(not(feature = "test-h03-audio-ipc"))]
pub fn poll(_state: &mut State) -> Option<*const u64> {
    fail(b"UNEXPECTED_POLL")
}

#[cfg(not(feature = "test-h03-audio-ipc"))]
pub fn observe_exit(_state: &mut State, _slot: usize, _counter: u64) {
    fail(b"UNEXPECTED_EXIT")
}

#[cfg(feature = "test-h03-audio-ipc")]
pub use ipc::{observe_exit, poll};

pub fn observe_fault(_state: &mut State, _slot: usize, _context: &[u64; 22], _counter: u64) {
    fail(b"UNEXPECTED_FAULT")
}

/// Row 3: the kernel writes each process's `ipc_probe` script before user
/// start, then checks every recorded result against its own copy of the
/// script. The probe only reports actual syscall results.
#[cfg(feature = "test-h03-audio-ipc")]
mod ipc {
    use super::*;
    use capability_core::TRANSFER;

    const ROWS: u64 = DATA + 0x100;
    const RESULTS: u64 = DATA + 0xc00;
    const MAX_ROWS: usize = 32;
    const MSG: u64 = 0x40011000;
    const OUT: u64 = 0x40012000;
    const TIMEOUT_TICKS: u64 = 2400;
    // Client messages, 0x200 apart inside the private MSG page.
    const ONE_CAP: u64 = MSG;
    const TWO_CAPS: u64 = MSG + 0x200;
    const BAD_CAP: u64 = MSG + 0x400;
    const CTRL: u64 = MSG + 0x600;
    const PCM: u64 = MSG + 0x800;
    const XFER: u64 = MSG + 0xa00;
    const DONE: u64 = MSG + 0xc00;
    // Broker messages.
    const REPLY_CAP: u64 = MSG;
    const REPLY: u64 = MSG + 0x200;
    const TAG_CTRL: u64 = 0x4803_0001;
    const TAG_DATA: u64 = 0x4803_0002;
    const TAG_REPLY: u64 = 0x4803_0003;
    const TAG_XFER: u64 = 0x4803_0004;
    const TAG_DONE: u64 = 0x4803_0005;
    const ACCESS: i64 = Error::Access.code();
    const BAD_HANDLE: i64 = Error::BadHandle.code();
    const AGAIN: i64 = Error::Again.code();
    // CE1: a closed endpoint reports Closed before the attachment check.
    const CLOSED: i64 = Error::Closed.code();
    // `bootstrap_delegate` records the broker as issuer of every client
    // ingress node, and the transferred token descends from the broker's own
    // slot, so broker exit revokes both before Closed, Access or BadHandle.
    const REVOKED: i64 = Error::Revoked.code();
    const RESOLVE_ARG0: u64 = 1;
    const DYNAMIC_RDX: u64 = 1 << 6;
    const RETRY_AGAIN: u64 = 1 << 8;

    pub struct Bindings {
        pub ingress_recv: [[u64; LANES]; 2],
        pub ingress_send: [[u64; LANES]; 2],
        pub reply_recv: [u64; 2],
        pub reply_send: [u64; 2],
        pub derivable: [u64; 2],
    }

    #[derive(Clone, Copy)]
    struct Row {
        op: u64,
        arg0: u64,
        rax: i64,
    }
    const NO_ROW: Row = Row {
        op: 0,
        arg0: 0,
        rax: 0,
    };
    struct Plan {
        rows: [[Row; MAX_ROWS]; 3],
        count: [usize; 3],
        ingress: [[u64; LANES]; 2],
        derive_row: [usize; 2],
        ce2_row: [usize; 2],
        transfer_row: usize,
        exit_row: usize,
        broker_exited: bool,
    }
    static mut PLAN: Plan = Plan {
        rows: [[NO_ROW; MAX_ROWS]; 3],
        count: [0; 3],
        ingress: [[0; LANES]; 2],
        derive_row: [0; 2],
        ce2_row: [0; 2],
        transfer_row: 0,
        exit_row: 0,
        broker_exited: false,
    };
    fn plan() -> &'static mut Plan {
        // SAFETY: KERNEL held, IF=0; serialized kernel service-stack access.
        unsafe { &mut *ptr::addr_of_mut!(PLAN) }
    }

    fn word(state: &State, slot: usize, address: u64) -> u64 {
        read_word(state.processes[slot].physical(address))
    }
    fn put(state: &State, slot: usize, address: u64, value: u64) {
        write_word(state.processes[slot].physical(address), value);
    }
    fn data(bytes: &[u8; 4]) -> u64 {
        u64::from(u32::from_le_bytes(*bytes))
    }
    fn message(state: &State, slot: usize, at: u64, tag: u64, bytes: &[u8; 4], caps: &[Cap]) {
        let mut m = Message::new();
        m.tag = tag;
        m.len = 4;
        m.data[..4].copy_from_slice(bytes);
        m.cap_count = caps.len() as u32;
        m.caps[..caps.len()].copy_from_slice(caps);
        for (i, chunk) in m.encode().chunks_exact(8).enumerate() {
            let mut value = [0u8; 8];
            value.copy_from_slice(chunk);
            put(state, slot, at + i as u64 * 8, u64::from_le_bytes(value));
        }
    }

    struct Script {
        slot: usize,
        count: usize,
    }
    impl Script {
        #[allow(clippy::too_many_arguments)]
        fn call(
            &mut self,
            state: &State,
            op: u64,
            a0: u64,
            a1: u64,
            a2: u64,
            rax: i64,
            rdx: u64,
            flags: u64,
        ) -> usize {
            if self.count >= MAX_ROWS {
                fail(b"SCRIPT_LENGTH");
            }
            let i = self.count;
            let row = [op, a0, a1, a2, 0, 0, 0, rax as u64, rdx, flags];
            for (j, value) in row.into_iter().enumerate() {
                put(state, self.slot, ROWS + i as u64 * 80 + j as u64 * 8, value);
            }
            plan().rows[self.slot][i] = Row { op, arg0: a0, rax };
            self.count += 1;
            i
        }
        fn check(&mut self, state: &State, address: u64, value: u64) {
            self.call(state, 0x102, address, value, 0, 0, 0, 0);
        }
        fn send(&mut self, state: &State, handle: u64, at: u64, rax: i64) -> usize {
            self.call(state, 0x20, handle, at, 320, rax, 0, 0)
        }
        /// Receive with yield-and-retry on Again, then check the header.
        fn receive(&mut self, state: &State, handle: u64, pid: u64, tag: u64) {
            self.call(state, 0x21, handle, OUT, 320, 0, 4, RETRY_AGAIN);
            self.check(state, OUT, pid);
            self.check(state, OUT + 8, tag);
        }
        fn finish(self, state: &State) {
            plan().count[self.slot] = self.count;
            put(state, self.slot, DATA + 88, self.count as u64);
            put(state, self.slot, DATA + 96, 0);
            // Nonzero mode makes the probe run its rows instead of idling.
            put(state, self.slot, DATA, 1);
        }
    }

    pub fn setup(state: &mut State, broker: u64, clients: [u64; 2], b: Bindings) {
        let engine = m4::engine();
        // The broker already owns MAX_OWNED_ENDPOINTS (the four ingresses), so
        // the ordinary control uses the client-owned reply and token endpoints.
        let mut token_root = [0u64; 2];
        let mut token_send = [0u64; 2];
        for (i, client) in clients.into_iter().enumerate() {
            token_root[i] = engine
                .create_endpoint(client)
                .unwrap_or_else(|_| fail(b"TOKEN_CREATE"));
            token_send[i] = engine
                .derive(client, token_root[i], SEND | TRANSFER)
                .unwrap_or_else(|_| fail(b"TOKEN_SEND"));
        }
        // The broker transfers this one to client 0 on an ordinary reply.
        let broker_token = engine
            .bootstrap_delegate(clients[0], token_root[0], broker, SEND | TRANSFER)
            .unwrap_or_else(|_| fail(b"BROKER_TOKEN"));
        plan().ingress = b.ingress_send;

        for (i, client) in CLIENTS.into_iter().enumerate() {
            let token = Cap {
                handle: token_send[i],
                rights: SEND,
            };
            let bad = Cap {
                handle: 0,
                rights: SEND,
            };
            message(state, client, ONE_CAP, TAG_CTRL, b"CAP1", &[token]);
            message(state, client, TWO_CAPS, TAG_CTRL, b"CAP2", &[token, token]);
            message(state, client, BAD_CAP, TAG_CTRL, b"BADH", &[bad]);
            message(state, client, CTRL, TAG_CTRL, b"CTRL", &[]);
            message(state, client, PCM, TAG_DATA, b"DATA", &[]);
            message(state, client, XFER, TAG_XFER, b"XFER", &[]);
            message(state, client, DONE, TAG_DONE, b"DONE", &[]);

            let ingress = b.ingress_send[i];
            let mut s = Script {
                slot: client,
                count: 0,
            };
            for handle in ingress {
                s.send(state, handle, ONE_CAP, ACCESS);
                s.send(state, handle, TWO_CAPS, ACCESS);
            }
            // CE2: the restriction lives on the object, not on the handle.
            let derived = s.call(state, 0x11, b.derivable[i], SEND, 0, 0, 0, DYNAMIC_RDX);
            plan().derive_row[i] = derived;
            plan().ce2_row[i] = s.call(
                state,
                0x20,
                derived as u64,
                ONE_CAP,
                320,
                ACCESS,
                0,
                RESOLVE_ARG0,
            );
            s.send(state, ingress[0], BAD_CAP, ACCESS);
            // Ordinary IPC keeps its own precedence: handle lookup fails.
            s.send(state, token_send[i], BAD_CAP, BAD_HANDLE);
            if i == 0 {
                // The attachment refused at every ingress is delivered on
                // ordinary IPC with its rights unchanged.
                s.send(state, token_send[i], ONE_CAP, 0);
                s.receive(state, token_root[i], clients[i], TAG_CTRL);
                s.check(state, OUT + 16, 4 | (1 << 32));
                s.check(state, OUT + 40, SEND);
            }
            s.send(state, ingress[0], CTRL, 0);
            s.send(state, ingress[1], PCM, 0);
            s.receive(state, b.reply_recv[i], broker, TAG_REPLY);
            s.check(state, OUT + 64, data(b"RPLY"));
            let mut transferred = None;
            if i == 0 {
                // A valid capability transfer on ordinary IPC keeps its rights.
                s.check(state, OUT + 16, 4 | (1 << 32));
                s.check(state, OUT + 40, SEND);
                let row = s.call(state, 0x103, OUT + 32, 0, 0, 0, 0, DYNAMIC_RDX);
                plan().transfer_row = row;
                s.call(state, 0x20, row as u64, XFER, 320, 0, 0, RESOLVE_ARG0);
                s.receive(state, token_root[i], clients[i], TAG_XFER);
                s.check(state, OUT + 64, data(b"XFER"));
                transferred = Some(row);
            } else {
                s.check(state, OUT + 16, 4);
                // CE1: the broker closed this client's data ingress before it
                // replied; closing the own token root closes an ordinary
                // endpoint. A bad attachment reports Closed on both.
                s.call(state, 0x10, token_root[i], 0, 0, 0, 0, 0);
                s.send(state, ingress[1], BAD_CAP, CLOSED);
                s.send(state, token_send[i], BAD_CAP, CLOSED);
                // The broker exits only after this, so nothing is revoked yet.
                s.send(state, ingress[0], DONE, 0);
            }
            s.call(state, 0x104, DATA + 96, 1, 0, 0, 0, 0);
            // After broker exit the ingress and the ordinary handle the
            // broker transferred both report Revoked.
            s.send(state, ingress[0], BAD_CAP, REVOKED);
            if let Some(row) = transferred {
                s.call(
                    state,
                    0x20,
                    row as u64,
                    BAD_CAP,
                    320,
                    REVOKED,
                    0,
                    RESOLVE_ARG0,
                );
            }
            s.finish(state);
        }

        message(
            state,
            BROKER,
            REPLY_CAP,
            TAG_REPLY,
            b"RPLY",
            &[Cap {
                handle: broker_token,
                rights: SEND,
            }],
        );
        message(state, BROKER, REPLY, TAG_REPLY, b"RPLY", &[]);
        let mut s = Script {
            slot: BROKER,
            count: 0,
        };
        for (i, client) in clients.into_iter().enumerate() {
            for (lane, tag) in [TAG_CTRL, TAG_DATA].into_iter().enumerate() {
                s.receive(state, b.ingress_recv[i][lane], client, tag);
                s.check(state, OUT + 16, 4);
            }
            // Refused attachments were never queued.
            for lane in 0..LANES {
                s.call(state, 0x21, b.ingress_recv[i][lane], OUT, 320, AGAIN, 0, 0);
            }
            if i == 1 {
                // The last RECV closes the assistive data ingress (CE1).
                s.call(state, 0x10, b.ingress_recv[i][1], 0, 0, 0, 0, 0);
            }
            s.send(
                state,
                b.reply_send[i],
                if i == 0 { REPLY_CAP } else { REPLY },
                0,
            );
        }
        s.receive(state, b.ingress_recv[1][0], clients[1], TAG_DONE);
        plan().exit_row = s.call(state, 2, 0, 0, 0, 0, 0, 0);
        s.finish(state);

        let stats = engine.stats();
        if stats.processes != 3
            || stats.endpoints != 8
            // Row 2's 14, two token roots, two token SENDs and the broker token.
            || stats.handles != 14 + 2 + 2 + 1
            || stats.queued_messages != 0
            || !engine.check_invariants()
        {
            fail(b"IPC_ENGINE_STATE");
        }
        // Frame balance as in the SDK profile: all three processes' frames
        // must return after the broker exit and both client cleanups.
        let mut owned = 0usize;
        for process in &state.processes[..state.amount] {
            let Some(paging) = process.paging.as_ref() else {
                fail(b"MISSING_ADDRESS_SPACE");
            };
            owned = owned
                .checked_add(process.count)
                .and_then(|value| value.checked_add(process.kernel_frames.len()))
                .and_then(|value| value.checked_add(paging.owned_table_count()))
                .unwrap_or_else(|| fail(b"FRAME_COUNT_OVERFLOW"));
        }
        state.free_baseline = state
            .free_count()
            .checked_add(owned)
            .unwrap_or_else(|| fail(b"FRAME_BASELINE_OVERFLOW"));
        serial::write(b"H03:IPC:MANIFEST:PASS\n");
    }

    fn verify(state: &State, slot: usize, rows: &[Row]) {
        for (i, row) in rows.iter().enumerate() {
            let at = ROWS + i as u64 * 80;
            if word(state, slot, at) != row.op
                || word(state, slot, at + 8) != row.arg0
                || word(state, slot, RESULTS + i as u64 * 16) != row.rax as u64
            {
                print_number(b"H03:IPC:DIAG_ROW:", (slot as u64) << 8 | i as u64);
                fail(b"RESULT_TABLE");
            }
        }
    }

    pub fn observe_exit(state: &mut State, slot: usize, _counter: u64) {
        let p = plan();
        if slot != BROKER || p.broker_exited || state.last_event.code != 0 {
            print_number(b"H03:IPC:DIAG_SLOT:", slot as u64);
            print_number(b"H03:IPC:DIAG_STATUS:", word(state, slot, DATA + 48));
            print_number(b"H03:IPC:DIAG_RAX:", word(state, slot, DATA + 80));
            fail(b"UNEXPECTED_EXIT");
        }
        if word(state, slot, DATA + 40) != p.exit_row as u64 || word(state, slot, DATA + 48) != 0 {
            fail(b"BROKER_ROWS");
        }
        verify(state, slot, &p.rows[slot][..p.exit_row]);
        p.broker_exited = true;
        for client in CLIENTS {
            put(state, client, DATA + 96, 1);
        }
        serial::write(b"H03:IPC:BROKER:PASS\n");
    }

    pub fn poll(state: &mut State) -> Option<*const u64> {
        if state.ticks >= TIMEOUT_TICKS || state.fault || state.unexpected {
            fail(b"TIMEOUT_OR_FAULT");
        }
        let p = plan();
        if !p.broker_exited {
            // The m3 event/select loop alone schedules; idle observers must not recurse.
            return None;
        }
        if state.processes[BROKER].status != Status::Dead {
            fail(b"LIFECYCLE");
        }
        for client in CLIENTS {
            if state.processes[client].status == Status::Dead {
                fail(b"LIFECYCLE");
            }
            match word(state, client, DATA + 48) {
                0 => return None,
                1 => {}
                _ => fail(b"CLIENT_FIXTURE"),
            }
        }
        for (i, client) in CLIENTS.into_iter().enumerate() {
            if word(state, client, DATA + 40) != p.count[client] as u64 {
                fail(b"CLIENT_ROWS");
            }
            verify(state, client, &p.rows[client][..p.count[client]]);
            // Each refusal row names the ingress it was sent to.
            for lane in 0..LANES {
                let refusals = p.rows[client][..p.count[client]]
                    .iter()
                    .filter(|row| {
                        row.op == 0x20 && row.arg0 == p.ingress[i][lane] && row.rax == ACCESS
                    })
                    .count();
                if refusals < 2 {
                    fail(b"REFUSE_BINDING");
                }
                serial::write(b"H03:IPC:REFUSE:C");
                serial::write(&[b'0' + i as u8]);
                serial::write(b":L");
                serial::write(&[b'0' + lane as u8]);
                serial::write(b":PASS\n");
            }
            let derived = word(state, client, RESULTS + p.derive_row[i] as u64 * 16 + 8);
            let ce2 = p.rows[client][p.ce2_row[i]];
            if derived == 0 || ce2.arg0 != p.derive_row[i] as u64 || ce2.rax != ACCESS {
                fail(b"CE2_BINDING");
            }
        }
        serial::write(b"H03:IPC:CE2_DERIVED:PASS\n");
        let token = word(state, CLIENTS[0], RESULTS + p.transfer_row as u64 * 16 + 8);
        if token == 0 || p.rows[CLIENTS[0]][p.transfer_row].op != 0x103 {
            fail(b"TRANSFER_BINDING");
        }
        serial::write(b"H03:IPC:ORDINARY_TRANSFER:PASS\n");
        serial::write(b"H03:IPC:CE1_CLOSED:PASS\nH03:IPC:EXIT_REVOKED:PASS\n");

        for client in CLIENTS {
            state.audit_process(client);
            state.processes[client].status = Status::Dying;
            state.cleanup(client);
        }
        let stats = m4::engine().stats();
        if state.free_count() != state.free_baseline
            || stats.processes != 0
            || stats.handles != 0
            || stats.nodes != 0
            || stats.endpoints != 0
            || stats.queued_messages != 0
            || !m4::engine().check_invariants()
        {
            print_number(b"H03:IPC:DIAG_FREE:", state.free_count() as u64);
            print_number(b"H03:IPC:DIAG_BASELINE:", state.free_baseline as u64);
            print_number(b"H03:IPC:DIAG_PROCESSES:", stats.processes as u64);
            print_number(b"H03:IPC:DIAG_HANDLES:", stats.handles as u64);
            print_number(b"H03:IPC:DIAG_ENDPOINTS:", stats.endpoints as u64);
            fail(b"CLEANUP");
        }
        serial::write(b"H03:IPC:CLEANUP:PASS\nH03:IPC:PASS\n");
        serial::exit(0x10)
    }
}
