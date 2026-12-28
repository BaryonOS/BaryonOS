//! H03-T3b TEST-only trusted boot bindings for the VM-SND-1 audio broker.
//! Row 2 proves fixture creation and authority separation. Row 3
//! (`test-h03-audio-ipc`) adds scripted ring-3 request/reply over the same
//! four ingresses. Row 4 (`test-h03-audio-full`) saturates one data ingress
//! and proves Flush progress, drain and resumption. Row 5
//! (`test-h03-audio-right`) issues the manifest-only AUDIO right to the broker
//! and adds `0xC0 audio_status`. Row 6 exercises `0xC1 audio_submit` on a synthetic period.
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

#[cfg(all(feature = "test-h03-audio-full", feature = "test-h03-audio-right"))]
compile_error!("H03 rows 4 and 5 are separate TEST profiles");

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
    audit(state);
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

#[cfg(feature = "test-h03-audio-pcm")]
pub use ipc::waiting_for_pcm;
#[cfg(feature = "test-h03-audio-ipc")]
pub use ipc::{observe_exit, poll};

/// H03-T3b row 5: `0xC0 audio_status(handle)`, RDX = 0. Every result,
/// including success, leaves authority and queues unchanged (CE4); the
/// PCM fixture adds submit while unassigned numbers still return -2.
#[cfg(feature = "test-h03-audio-right")]
pub fn syscall(state: &mut State, slot: usize, number: u64, args: [u64; 6]) -> (i64, u64) {
    if let Some(result) = route(state, slot, number, args) {
        return result;
    }
    if args[1..].iter().any(|&arg| arg != 0) {
        return (Error::Invalid.code(), 0);
    }
    let before = m4::observe_authority();
    let result = m4::engine().check_audio(state.processes[slot].pid, args[0]);
    let unchanged = before.matches_current();
    drop(before);
    assert!(unchanged, "audio_status changed authority");
    match result {
        Ok(_) => (0, 0),
        Err(error) => (error.code(), 0),
    }
}

pub fn observe_fault(_state: &mut State, _slot: usize, _context: &[u64; 22], _counter: u64) {
    fail(b"UNEXPECTED_FAULT")
}

/// Row 3: the kernel writes each process's `ipc_probe` script before user
/// start, then checks every recorded result against its own copy of the
/// script. The probe only reports actual syscall results.
#[cfg(feature = "test-h03-audio-ipc")]
// Row 4 reuses the module and leaves row-3-only items unused.
#[cfg_attr(feature = "test-h03-audio-full", allow(dead_code, unused_imports))]
mod ipc {
    #[cfg(feature = "test-h03-audio-pcm")]
    use super::super::super::snd;
    use super::*;
    use capability_core::TRANSFER;

    const ROWS: u64 = DATA + 0x100;
    const RESULTS: u64 = DATA + 0xc00;
    const MAX_ROWS: usize = 32;
    const MSG: u64 = 0x40021000;
    const OUT: u64 = 0x40022000;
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
    #[cfg(feature = "test-h03-audio-full")]
    const FLUSH: u64 = MSG + 0xe00;
    #[cfg(feature = "test-h03-audio-full")]
    const FACK: u64 = MSG + 0x400;
    #[cfg(feature = "test-h03-audio-full")]
    const TAG_FLUSH: u64 = 0x4803_0006;
    #[cfg(feature = "test-h03-audio-full")]
    const TAG_FACK: u64 = 0x4803_0007;
    const ACCESS: i64 = Error::Access.code();
    const BAD_HANDLE: i64 = Error::BadHandle.code();
    const AGAIN: i64 = Error::Again.code();
    // CE1: a closed endpoint reports Closed before the attachment check.
    const CLOSED: i64 = Error::Closed.code();
    // `bootstrap_delegate` records the broker as issuer of every client
    // ingress node, and the transferred token descends from the broker's own
    // slot, so broker exit revokes both before Closed, Access or BadHandle.
    const REVOKED: i64 = Error::Revoked.code();
    const NOSYS: i64 = Error::NoSys.code();
    #[cfg(feature = "test-h03-audio-full")]
    const QUOTA: i64 = Error::Quota.code();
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
        arg1: u64,
        arg2: u64,
        rax: i64,
    }
    const NO_ROW: Row = Row {
        op: 0,
        arg0: 0,
        arg1: 0,
        arg2: 0,
        rax: 0,
    };
    struct Plan {
        rows: [[Row; MAX_ROWS]; 3],
        count: [usize; 3],
        ingress: [[u64; LANES]; 2],
        #[cfg(feature = "test-h03-audio-full")]
        recv: [[u64; LANES]; 2],
        derive_row: [usize; 2],
        ce2_row: [usize; 2],
        transfer_row: usize,
        exit_row: usize,
        broker_exited: bool,
        #[cfg(not(feature = "test-h03-audio-full"))]
        exit_wait_rows: [usize; 2],
        #[cfg(not(feature = "test-h03-audio-full"))]
        broker_wait_row: usize,
        #[cfg(not(feature = "test-h03-audio-full"))]
        done_checked: bool,
        #[cfg(feature = "test-h03-audio-pcm")]
        drained: bool,
        #[cfg(feature = "test-h03-audio-pcm")]
        drain_rows: [usize; 3],
        // Row 4 bindings: see `full::Mark`; row 5: see `right`.
        #[cfg(any(feature = "test-h03-audio-full", feature = "test-h03-audio-right"))]
        marks: [usize; 10],
        #[cfg(feature = "test-h03-audio-right")]
        audio: u64,
        #[cfg(feature = "test-h03-audio-right")]
        broker_pid: u64,
    }
    static mut PLAN: Plan = Plan {
        rows: [[NO_ROW; MAX_ROWS]; 3],
        count: [0; 3],
        ingress: [[0; LANES]; 2],
        #[cfg(feature = "test-h03-audio-full")]
        recv: [[0; LANES]; 2],
        #[cfg(any(feature = "test-h03-audio-full", feature = "test-h03-audio-right"))]
        marks: [0; 10],
        derive_row: [0; 2],
        ce2_row: [0; 2],
        transfer_row: 0,
        exit_row: 0,
        broker_exited: false,
        #[cfg(not(feature = "test-h03-audio-full"))]
        exit_wait_rows: [usize::MAX; 2],
        #[cfg(not(feature = "test-h03-audio-full"))]
        broker_wait_row: usize::MAX,
        #[cfg(not(feature = "test-h03-audio-full"))]
        done_checked: false,
        #[cfg(feature = "test-h03-audio-pcm")]
        drained: false,
        #[cfg(feature = "test-h03-audio-pcm")]
        drain_rows: [usize::MAX; 3],
        #[cfg(feature = "test-h03-audio-right")]
        audio: 0,
        #[cfg(feature = "test-h03-audio-right")]
        broker_pid: 0,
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
            plan().rows[self.slot][i] = Row {
                op,
                arg0: a0,
                arg1: a1,
                arg2: a2,
                rax,
            };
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

    #[cfg(not(feature = "test-h03-audio-full"))]
    pub fn setup(state: &mut State, broker: u64, clients: [u64; 2], b: Bindings) {
        let engine = m4::engine();
        // The broker owns only its four ingresses; the ordinary control uses
        // the client-owned reply and token endpoints.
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
        #[cfg(feature = "test-h03-audio-right")]
        right::issue(broker, clients);
        #[cfg(feature = "test-h03-audio-pcm")]
        pcm::prepare(state, plan().audio);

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
            // Client 0's script is at MAX_ROWS, so client 1 carries the
            // 0xC0 rows: refused in row 5, -2 in every other profile.
            if i == 1 {
                #[cfg(feature = "test-h03-audio-right")]
                right::client_rows(
                    state,
                    &mut s,
                    &[
                        ingress[0],
                        ingress[1],
                        b.derivable[i],
                        b.reply_recv[i],
                        token_send[i],
                    ],
                );
                #[cfg(not(feature = "test-h03-audio-right"))]
                s.call(state, 0xC0, ingress[0], 0, 0, NOSYS, 0, 0);
            }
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
                // The broker waits for DONE. Yield on the TEST client's own
                // flag while the M3 tick reclaims the TX and the voice drains.
                #[cfg(feature = "test-h03-audio-pcm")]
                if snd::attached() {
                    put(state, client, pcm::DRAINED, 0);
                    plan().drain_rows[client] = s.call(state, 0x104, pcm::DRAINED, 1, 0, 0, 0, 0);
                }
                // The broker exits only after this, so nothing is revoked yet.
                s.send(state, ingress[0], DONE, 0);
            }
            let exit_wait = s.call(state, 0x104, DATA + 96, 1, 0, 0, 0, 0);
            plan().exit_wait_rows[i] = exit_wait;
            #[cfg(feature = "test-h03-audio-pcm")]
            if i == 0 {
                plan().drain_rows[client] = s.count - 1;
            }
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
        #[cfg(feature = "test-h03-audio-right")]
        right::broker_rows(state, &mut s, b.reply_send[0]);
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
        #[cfg(feature = "test-h03-audio-pcm")]
        {
            plan().drain_rows[BROKER] = s.count;
        }
        s.call(
            state,
            0x21,
            b.ingress_recv[1][0],
            OUT,
            320,
            0,
            4,
            RETRY_AGAIN,
        );
        s.check(state, OUT, clients[1]);
        // Keep the 32-row limit: only the final tag assertion moves from CPL3
        // to the trusted TEST verdict, which checks the whole received DONE.
        // The receive result/length and sender assertions remain in CPL3.
        let broker_wait = s.call(state, 0x104, DATA + 96, 1, 0, 0, 0, 0);
        plan().broker_wait_row = broker_wait;
        plan().exit_row = s.call(state, 2, 0, 0, 0, 0, 0, 0);
        s.finish(state);
        check_exit_wait_guard(plan().exit_wait_rows);
        check_done_guard();
        // Row 2's 14, two token roots, two token SENDs and the broker token
        // (row 5: plus the broker's AUDIO handle).
        // Two more endpoints: the client token roots.
        baseline(
            state,
            8,
            14 + 2 + 2 + 1 + usize::from(cfg!(feature = "test-h03-audio-right")),
        );
    }
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn both_at_exit_wait(wanted: [usize; 2], observed: [u64; 2]) -> bool {
        wanted
            .into_iter()
            .zip(observed)
            .all(|(row, position)| row < MAX_ROWS && position == row as u64)
    }
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn check_exit_wait_guard(wanted: [usize; 2]) {
        let ready = wanted.map(|row| row as u64);
        if !both_at_exit_wait(wanted, ready)
            || both_at_exit_wait(wanted, [0, 0])
            || both_at_exit_wait(wanted, [ready[0], 0])
            || both_at_exit_wait(wanted, [0, ready[1]])
            || both_at_exit_wait(wanted, [ready[0] + 1, ready[1]])
            || both_at_exit_wait(wanted, [ready[0], ready[1] + 1])
            || both_at_exit_wait([MAX_ROWS; 2], [MAX_ROWS as u64; 2])
        {
            fail(b"EXIT_WAIT_GUARD");
        }
    }
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn done_message(sender: u64) -> [u8; capability_core::MESSAGE_SIZE] {
        let mut message = Message::new();
        message.sender_pid = sender;
        message.tag = TAG_DONE;
        message.len = 4;
        message.data[..4].copy_from_slice(b"DONE");
        message.encode()
    }
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn done_matches(sender: u64, mut read: impl FnMut(usize) -> u64) -> bool {
        done_message(sender)
            .chunks_exact(8)
            .enumerate()
            .all(|(i, bytes)| read(i) == u64::from_le_bytes(bytes.try_into().unwrap()))
    }
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn check_done_guard() {
        let valid = done_message(7);
        let read = |bytes: &[u8], i: usize| {
            u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
        };
        if !done_matches(7, |i| read(&valid, i)) {
            fail(b"DONE_GUARD");
        }
        // Sender, tag, length, cap count, reserved/cap fields and payload/tail.
        for offset in [0, 8, 16, 20, 24, 32, 40, 64, 319] {
            let mut changed = valid;
            changed[offset] ^= 1;
            if done_matches(7, |i| read(&changed, i)) {
                fail(b"DONE_GUARD");
            }
        }
    }

    /// Engine census and frame baseline after scripting, then the manifest marker.
    fn baseline(state: &mut State, endpoints: usize, handles: usize) {
        let engine = m4::engine();
        let stats = engine.stats();
        if stats.processes != 3
            || stats.endpoints != endpoints
            || stats.handles != handles
            || stats.queued_messages != 0
            || !engine.check_invariants()
        {
            print_number(b"H03:IPC:DIAG_ENDPOINTS:", stats.endpoints as u64);
            print_number(b"H03:IPC:DIAG_HANDLES:", stats.handles as u64);
            print_number(b"H03:IPC:DIAG_QUEUED:", stats.queued_messages as u64);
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
                || word(state, slot, at + 16) != row.arg1
                || word(state, slot, at + 24) != row.arg2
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
        #[cfg(not(feature = "test-h03-audio-full"))]
        if !p.done_checked {
            fail(b"DONE_UNCHECKED");
        }
        if word(state, slot, DATA + 40) != p.exit_row as u64 || word(state, slot, DATA + 48) != 0 {
            fail(b"BROKER_ROWS");
        }
        verify(state, slot, &p.rows[slot][..p.exit_row]);
        p.broker_exited = exit_fence();
        for client in CLIENTS {
            put(state, client, DATA + 96, 1);
        }
        serial::write(b"H03:IPC:BROKER:PASS\n");
    }

    /// The broker awaits DONE, client 0 awaits broker exit and client 1
    /// awaits the running drain. Only the timer can make progress. User row
    /// counters are scheduling hints, never used as indices or proof.
    #[cfg(feature = "test-h03-audio-pcm")]
    pub fn waiting_for_pcm(state: &State) -> bool {
        let p = plan();
        !p.broker_exited
            && !p.drained
            && snd::attached()
            && state.amount == p.drain_rows.len()
            && p.drain_rows.iter().enumerate().all(|(slot, &row)| {
                state.processes[slot].status == Status::Ready
                    && row < p.count[slot]
                    && word(state, slot, DATA + 40) == row as u64
            })
    }

    pub fn poll(state: &mut State) -> Option<*const u64> {
        if state.ticks >= TIMEOUT_TICKS || state.fault || state.unexpected {
            fail(b"TIMEOUT_OR_FAULT");
        }
        let p = plan();
        if !p.broker_exited {
            #[cfg(not(feature = "test-h03-audio-full"))]
            if !p.done_checked
                && p.broker_wait_row < MAX_ROWS
                && word(state, BROKER, DATA + 40) == p.broker_wait_row as u64
                && both_at_exit_wait(
                    p.exit_wait_rows,
                    CLIENTS.map(|client| word(state, client, DATA + 40)),
                )
            {
                if !done_matches(state.processes[CLIENTS[1]].pid, |i| {
                    word(state, BROKER, OUT + i as u64 * 8)
                }) {
                    fail(b"DONE_MESSAGE");
                }
                p.done_checked = true;
                put(state, BROKER, DATA + 96, 1);
            }
            #[cfg(feature = "test-h03-audio-pcm")]
            if snd::take_drain() {
                p.drained = true;
                put(state, CLIENTS[1], pcm::DRAINED, 1);
            }
            // The m3 event/select loop alone schedules; idle observers must not recurse.
            return None;
        }
        #[cfg(not(feature = "test-h03-audio-full"))]
        if !p.done_checked {
            fail(b"DONE_UNCHECKED");
        }
        if exit_reclaim(state.processes[BROKER].status) != Status::Dead {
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
        for client in CLIENTS {
            if word(state, client, DATA + 40) != p.count[client] as u64 {
                fail(b"CLIENT_ROWS");
            }
            verify(state, client, &p.rows[client][..p.count[client]]);
        }
        judge(state, p);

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

    /// Row 3: bind every expected-result row to the property it proves.
    #[cfg(not(feature = "test-h03-audio-full"))]
    fn judge(state: &State, p: &Plan) {
        for (i, client) in CLIENTS.into_iter().enumerate() {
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
        #[cfg(feature = "test-h03-audio-right")]
        right::judge(p);
    }

    /// H03-T3b row 5: the AUDIO right is issued once by this manifest, works
    /// only for the broker, cannot be derived or transferred, and ends with
    /// the broker (ADR-H-AUDIO-HW-OWNER-20261127 B1).
    #[cfg(feature = "test-h03-audio-right")]
    mod right {
        use super::*;
        use capability_core::AUDIO;

        const INVALID: i64 = Error::Invalid.code();
        const TYPE: i64 = Error::Type.code();
        const AUDIO_CAP: u64 = MSG + 0x400;
        const TAG_AUDIO: u64 = 0x4803_0008;
        const STATUS: usize = 0;
        const C1_ROW: usize = 1;
        const DERIVE_ROW: usize = 2;
        const TRANSFER_ROW: usize = 3;
        const UNUSED_ROW: usize = 4;
        const CLIENT_ROWS: usize = 6;

        /// Kernel bootstrap is the only issuer (B C2); a second create is
        /// Quota for the broker and for a client, with no engine change.
        pub fn issue(broker: u64, clients: [u64; 2]) {
            let engine = m4::engine();
            let audio = engine
                .create_audio(broker)
                .unwrap_or_else(|_| fail(b"AUDIO_CREATE"));
            let before = engine.stats();
            if before.audio_objects != 1
                || engine.check_audio(broker, audio).is_err()
                || engine.create_audio(broker) != Err(Error::Quota)
                || engine.create_audio(clients[0]) != Err(Error::Quota)
                || engine.stats() != before
            {
                fail(b"AUDIO_ISSUE");
            }
            plan().audio = audio;
            plan().broker_pid = broker;
            serial::write(b"H03:RIGHT:ISSUE_ONCE:PASS\n");
        }

        /// Every own handle is the wrong type and handle 0 does not resolve.
        pub fn client_rows(state: &State, s: &mut Script, own: &[u64]) {
            for &handle in own {
                s.call(state, 0xC0, handle, 0, 0, TYPE, 0, 0);
            }
            s.call(state, 0xC0, 0, 0, 0, BAD_HANDLE, 0, 0);
            #[cfg(feature = "test-h03-audio-pcm")]
            {
                s.call(state, 0xC1, own[0], pcm::OFFSET, pcm::LEN, TYPE, 0, 0);
                s.call(state, 0xC1, 0, pcm::OFFSET, pcm::LEN, BAD_HANDLE, 0, 0);
                s.call(state, 0xC2, own[0], 0, 0, NOSYS, 0, 0);
            }
        }

        /// Broker status, the profile-specific 0xC1 call, a nonzero unused argument,
        /// derive and an ordinary-IPC attachment of the AUDIO handle. The
        /// attachment uses its own tag, so client 0's next receive on that
        /// endpoint proves it was not queued.
        pub fn broker_rows(state: &State, s: &mut Script, ordinary: u64) {
            let audio = plan().audio;
            let cap = Cap {
                handle: audio,
                rights: AUDIO,
            };
            message(state, BROKER, AUDIO_CAP, TAG_AUDIO, b"AUDI", &[cap]);
            plan().marks[STATUS] = s.call(state, 0xC0, audio, 0, 0, 0, 0, 0);
            let (offset, len, result) = c1();
            plan().marks[C1_ROW] = s.call(state, 0xC1, audio, offset, len, result, 0, 0);
            plan().marks[UNUSED_ROW] = s.call(state, 0xC0, audio, 1, 0, INVALID, 0, 0);
            plan().marks[DERIVE_ROW] = s.call(state, 0x11, audio, AUDIO, 0, INVALID, 0, 0);
            plan().marks[TRANSFER_ROW] = s.send(state, ordinary, AUDIO_CAP, INVALID);
        }

        pub fn judge(p: &Plan) {
            let row = |mark: usize| p.rows[BROKER][p.marks[mark]];
            let is = |r: Row, op: u64, arg1: u64, rax: i64| {
                r.op == op && r.arg0 == p.audio && r.arg1 == arg1 && r.rax == rax
            };
            let (offset, len, result) = c1();
            if !is(row(STATUS), 0xC0, 0, 0)
                || !is(row(C1_ROW), 0xC1, offset, result)
                || row(C1_ROW).arg2 != len
                || !is(row(UNUSED_ROW), 0xC0, 1, INVALID)
            {
                fail(b"STATUS_BINDING");
            }
            serial::write(b"H03:RIGHT:BROKER_STATUS:PASS\n");
            let client = CLIENTS[1];
            let calls = p.rows[client][..p.count[client]]
                .iter()
                .filter(|r| r.op == 0xC0);
            if calls.clone().count() != CLIENT_ROWS
                || calls.clone().any(|r| r.rax != TYPE && r.rax != BAD_HANDLE)
                || calls.filter(|r| r.rax == BAD_HANDLE).count() != 1
            {
                fail(b"CLIENT_BINDING");
            }
            serial::write(b"H03:RIGHT:CLIENT_REFUSED:PASS\n");
            if !is(row(DERIVE_ROW), 0x11, AUDIO, INVALID) {
                fail(b"DERIVE_BINDING");
            }
            serial::write(b"H03:RIGHT:NO_DERIVE:PASS\n");
            let transfer = row(TRANSFER_ROW);
            if transfer.op != 0x20 || transfer.arg1 != AUDIO_CAP || transfer.rax != INVALID {
                fail(b"TRANSFER_BINDING");
            }
            serial::write(b"H03:RIGHT:NO_TRANSFER:PASS\n");
            let engine = m4::engine();
            let stats = engine.stats();
            if engine.check_audio(p.broker_pid, p.audio).is_ok()
                || stats.audio_objects != 0
                || stats.retired_audio_objects != 0
            {
                fail(b"AUDIO_AFTER_EXIT");
            }
            serial::write(b"H03:RIGHT:EXIT_ENDED:PASS\n");
            #[cfg(feature = "test-h03-audio-pcm")]
            {
                let mut calls = p.rows[client][..p.count[client]]
                    .iter()
                    .filter(|r| r.op == 0xC1);
                for (handle, expected) in [(p.ingress[1][0], TYPE), (0, BAD_HANDLE)] {
                    if !calls.next().is_some_and(|r| {
                        r.arg0 == handle && r.arg1 == offset && r.arg2 == len && r.rax == expected
                    }) {
                        fail(b"PCM_CLIENT_BINDING");
                    }
                }
                if calls.next().is_some() {
                    fail(b"PCM_CLIENT_EXTRA");
                }
                // The client flag is only a wakeup, never evidence.
                if p.drained != (result == 0) {
                    fail(b"PCM_DRAIN");
                }
                if result == 0 {
                    serial::write(b"H03:PCM:SUBMIT:PASS\n");
                } else {
                    serial::write(b"H03:PCM:OFFLINE:PASS\n");
                }
                serial::write(b"H03:PCM:CLIENT_REFUSED:PASS\n");
            }
        }
    }

    #[cfg(feature = "test-h03-audio-full")]
    use full::judge;
    #[cfg(feature = "test-h03-audio-full")]
    pub use full::setup;

    /// H03-T3b row 4: a saturated data ingress keeps resources, control
    /// (Flush) progress and the other client's delivery, and resumes after
    /// the broker drains it.
    #[cfg(feature = "test-h03-audio-full")]
    mod full {
        use super::*;
        use capability_core::QUEUE_CAPACITY;

        // Indexes into `Plan::marks`.
        const AGAIN_ROW: usize = 0; // client 0: send to the full data ingress
        const REFUSE_ROW: usize = 1; // client 0: attachment to the full ingress
        const FLUSH_ROW: usize = 2; // client 0: Flush on its control ingress
        const RESUME_ROW: usize = 3; // client 0: data send after the drain
        const BROKER_FLUSH: usize = 4; // broker: receive Flush
        const OTHER_DATA: usize = 5; // broker: client 1 data before the drain
        const DRAIN_FIRST: usize = 6; // broker: first of QUEUE_CAPACITY receives
        const BROKER_RESUME: usize = 7; // broker: receive the resumed data
        const TABLE_FIRST: usize = 8; // broker: derive refused, table full
        const TABLE_LAST: usize = 9; // broker: derive refused, still full

        pub fn setup(state: &mut State, broker: u64, clients: [u64; 2], b: Bindings) {
            let engine = m4::engine();
            plan().ingress = b.ingress_send;
            plan().recv = b.ingress_recv;
            // Transferable attachments: each client's own SEND|TRANSFER token.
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
            // B's full-receiver case: fill every free broker slot, so any
            // attachment that reached the broker could not be received.
            let mut filler = 0u64;
            let mut filled = 0usize;
            loop {
                match engine.bootstrap_delegate(clients[0], token_root[0], broker, SEND | DERIVE) {
                    Ok(handle) => {
                        if filled == 0 {
                            filler = handle;
                        }
                        filled += 1;
                    }
                    Err(Error::Quota) => break,
                    Err(_) => fail(b"FILL_TABLE"),
                }
            }
            if filled == 0 {
                fail(b"FILL_TABLE");
            }
            for (i, client) in CLIENTS.into_iter().enumerate() {
                let token = Cap {
                    handle: token_send[i],
                    rights: SEND,
                };
                message(state, client, ONE_CAP, TAG_CTRL, b"CAP1", &[token]);
                message(state, client, TWO_CAPS, TAG_CTRL, b"CAP2", &[token, token]);
                message(state, client, CTRL, TAG_CTRL, b"CTRL", &[]);
                message(state, client, PCM, TAG_DATA, b"DATA", &[]);
                message(state, client, FLUSH, TAG_FLUSH, b"FLSH", &[]);
            }

            // Client 0 fills its data ingress, then must still reach the broker
            // over control; nothing it sends to the full lane is reserved.
            let [control, pcm_in] = b.ingress_send[0];
            let mut s = Script {
                slot: CLIENTS[0],
                count: 0,
            };
            refuse(state, &mut s, b.ingress_send[0]);
            for _ in 0..QUEUE_CAPACITY {
                s.send(state, pcm_in, PCM, 0);
            }
            plan().marks[AGAIN_ROW] = s.send(state, pcm_in, PCM, AGAIN);
            // Capless refusal precedes the full-queue check (CE4 snapshot holds).
            plan().marks[REFUSE_ROW] = s.send(state, pcm_in, ONE_CAP, ACCESS);
            // B n1 on #896: the two-cap order too, bound as REFUSE_ROW + 1.
            s.send(state, pcm_in, TWO_CAPS, ACCESS);
            plan().marks[FLUSH_ROW] = s.send(state, control, FLUSH, 0);
            s.receive(state, b.reply_recv[0], broker, TAG_FACK);
            s.check(state, OUT + 64, data(b"FACK"));
            plan().marks[RESUME_ROW] = s.send(state, pcm_in, PCM, 0);
            s.call(state, 0x104, DATA + 96, 1, 0, 0, 0, 0);
            s.finish(state);

            // Client 1 uses its own lanes while client 0's data lane is full.
            let mut s = Script {
                slot: CLIENTS[1],
                count: 0,
            };
            refuse(state, &mut s, b.ingress_send[1]);
            s.send(state, b.ingress_send[1][0], CTRL, 0);
            s.send(state, b.ingress_send[1][1], PCM, 0);
            s.receive(state, b.reply_recv[1], broker, TAG_REPLY);
            s.check(state, OUT + 64, data(b"RPLY"));
            s.call(state, 0x104, DATA + 96, 1, 0, 0, 0, 0);
            s.finish(state);

            message(state, BROKER, REPLY, TAG_REPLY, b"RPLY", &[]);
            message(state, BROKER, FACK, TAG_FACK, b"FACK", &[]);
            let mut s = Script {
                slot: BROKER,
                count: 0,
            };
            plan().marks[TABLE_FIRST] = s.call(state, 0x11, filler, SEND, 0, QUOTA, 0, 0);
            // Client 0 sends Flush only after its 17th data send saw Again and
            // the broker does not drain before this receive, so Flush arrives
            // while the data lane is full.
            plan().marks[BROKER_FLUSH] = s.call(
                state,
                0x21,
                b.ingress_recv[0][0],
                OUT,
                320,
                0,
                4,
                RETRY_AGAIN,
            );
            s.check(state, OUT, clients[0]);
            s.check(state, OUT + 8, TAG_FLUSH);
            s.receive(state, b.ingress_recv[1][0], clients[1], TAG_CTRL);
            plan().marks[OTHER_DATA] = s.call(
                state,
                0x21,
                b.ingress_recv[1][1],
                OUT,
                320,
                0,
                4,
                RETRY_AGAIN,
            );
            s.check(state, OUT, clients[1]);
            s.send(state, b.reply_send[1], REPLY, 0);
            // Flush: discard exactly the queued data, no retry, then empty.
            plan().marks[DRAIN_FIRST] = s.count;
            for _ in 0..QUEUE_CAPACITY {
                s.call(state, 0x21, b.ingress_recv[0][1], OUT, 320, 0, 4, 0);
            }
            s.call(state, 0x21, b.ingress_recv[0][1], OUT, 320, AGAIN, 0, 0);
            s.send(state, b.reply_send[0], FACK, 0);
            plan().marks[BROKER_RESUME] = s.call(
                state,
                0x21,
                b.ingress_recv[0][1],
                OUT,
                320,
                0,
                4,
                RETRY_AGAIN,
            );
            // Every capless delivery above happened with the table still full.
            plan().marks[TABLE_LAST] = s.call(state, 0x11, filler, SEND, 0, QUOTA, 0, 0);
            plan().exit_row = s.call(state, 2, 0, 0, 0, 0, 0, 0);
            s.finish(state);
            // Ingresses, reply endpoints and token roots; row 2's 14 handles,
            // two token roots, two token SENDs and the broker table filler.
            baseline(state, 8, 14 + 2 + 2 + filled);
        }

        /// One- and two-cap attachments of a transferable token to both of a
        /// client's ingresses, refused before any slot, node or queue change.
        fn refuse(state: &State, s: &mut Script, ingress: [u64; LANES]) {
            for handle in ingress {
                s.send(state, handle, ONE_CAP, ACCESS);
                s.send(state, handle, TWO_CAPS, ACCESS);
            }
        }

        fn row(p: &Plan, slot: usize, mark: usize) -> Row {
            p.rows[slot][p.marks[mark]]
        }
        fn is(row: Row, op: u64, arg0: u64, rax: i64) -> bool {
            row.op == op && row.arg0 == arg0 && row.rax == rax
        }

        /// Every expected row was already compared with the probe's result;
        /// this binds each marker to the rows and handles that prove it.
        pub fn judge(_state: &State, p: &Plan) {
            // The broker table was full before its first and after its last
            // receive; every ingress refused a one- and a two-cap attachment.
            let quota = |mark| {
                let r = row(p, BROKER, mark);
                r.op == 0x11 && r.arg1 == SEND && r.rax == QUOTA
            };
            if !quota(TABLE_FIRST)
                || p.marks[TABLE_FIRST] != 0
                || !quota(TABLE_LAST)
                || p.marks[TABLE_LAST] + 1 != p.exit_row
            {
                fail(b"FULL_TABLE");
            }
            for (i, client) in CLIENTS.into_iter().enumerate() {
                for lane in 0..LANES {
                    let refused = |at: u64| {
                        p.rows[client][..p.count[client]]
                            .iter()
                            .any(|r| is(*r, 0x20, p.ingress[i][lane], ACCESS) && r.arg1 == at)
                    };
                    if !refused(ONE_CAP) || !refused(TWO_CAPS) {
                        fail(b"FULL_TABLE_REFUSE");
                    }
                }
            }
            serial::write(b"H03:FULL:RECEIVER_TABLE:PASS\n");
            let c0 = CLIENTS[0];
            let [control, pcm_in] = p.ingress[0];
            // The saturating sends follow the four refusal rows directly.
            let again = p.marks[AGAIN_ROW];
            let saturated = again == 2 * LANES + QUEUE_CAPACITY
                && p.rows[c0][2 * LANES..again]
                    .iter()
                    .all(|r| is(*r, 0x20, pcm_in, 0));
            if !saturated || !is(row(p, c0, AGAIN_ROW), 0x20, pcm_in, AGAIN) {
                fail(b"FULL_SATURATED");
            }
            serial::write(b"H03:FULL:SATURATED:PASS\n");
            let two_caps = p.rows[c0][p.marks[REFUSE_ROW] + 1];
            if !is(row(p, c0, REFUSE_ROW), 0x20, pcm_in, ACCESS)
                || !is(two_caps, 0x20, pcm_in, ACCESS)
                || two_caps.arg1 != TWO_CAPS
            {
                fail(b"FULL_REFUSE");
            }
            serial::write(b"H03:FULL:REFUSE_ON_FULL:PASS\n");
            let first = p.marks[DRAIN_FIRST];
            if !is(row(p, c0, FLUSH_ROW), 0x20, control, 0)
                || !is(row(p, BROKER, BROKER_FLUSH), 0x21, p.recv[0][0], 0)
                || p.marks[BROKER_FLUSH] >= first
            {
                fail(b"FULL_CONTROL");
            }
            serial::write(b"H03:FULL:CONTROL_PROGRESS:PASS\n");
            if !is(row(p, BROKER, OTHER_DATA), 0x21, p.recv[1][1], 0)
                || p.marks[OTHER_DATA] >= first
            {
                fail(b"FULL_OTHER_CLIENT");
            }
            serial::write(b"H03:FULL:OTHER_CLIENT:PASS\n");
            let drained = p.rows[BROKER][first..first + QUEUE_CAPACITY]
                .iter()
                .all(|r| is(*r, 0x21, p.recv[0][1], 0));
            if !drained
                || !is(
                    p.rows[BROKER][first + QUEUE_CAPACITY],
                    0x21,
                    p.recv[0][1],
                    AGAIN,
                )
            {
                fail(b"FULL_DRAIN");
            }
            serial::write(b"H03:FULL:DRAINED:PASS\n");
            if !is(row(p, c0, RESUME_ROW), 0x20, pcm_in, 0)
                || !is(row(p, BROKER, BROKER_RESUME), 0x21, p.recv[0][1], 0)
                || p.marks[BROKER_RESUME] <= first + QUEUE_CAPACITY
            {
                fail(b"FULL_RESUME");
            }
            serial::write(b"H03:FULL:RESUMED:PASS\n");
        }
    }
    #[cfg(feature = "test-h03-audio-right")]
    fn c1() -> (u64, u64, i64) {
        #[cfg(not(feature = "test-h03-audio-pcm"))]
        return (0, 0, NOSYS);
        #[cfg(feature = "test-h03-audio-pcm")]
        {
            let result = if snd::attached() {
                0
            } else {
                Error::Invalid.code()
            };
            (pcm::OFFSET, pcm::LEN, result)
        }
    }

    #[cfg(feature = "test-h03-audio-pcm")]
    mod pcm {
        use super::super::super::h03_pcm::{submit, window, PCM_WINDOW};
        use super::*;
        use nieuw_os_virtio_snd::{
            pcm::PCM_WINDOW_LEN,
            queue::{Pattern, FIXTURE_PERIOD_BYTES, FIXTURE_PERIOD_FRAMES},
        };

        pub const DRAINED: u64 = DATA + 104;
        // Exercise the nonzero offset at the last valid whole period.
        pub const LEN: u64 = FIXTURE_PERIOD_BYTES as u64;
        pub const OFFSET: u64 = PCM_WINDOW_LEN - LEN;
        const _: () = assert!(LEN.is_multiple_of(8));

        pub fn prepare(state: &mut State, audio: u64) {
            if CLIENTS
                .into_iter()
                .any(|slot| window(&state.processes[slot]).is_some())
            {
                fail(b"PCM_CLIENT_WINDOW");
            }
            // Kernel preflight, independent of the ring-3 result checks.
            for args in [
                [audio, 0, 0, 0, 0, 0],
                [audio, 0, LEN - 4, 0, 0, 0],
                [audio, 1, LEN, 0, 0, 0],
                [audio, OFFSET + 4, LEN, 0, 0, 0],
                [audio, u64::MAX - 3, LEN, 0, 0, 0],
                [audio, OFFSET, LEN, 1, 0, 0],
            ] {
                if submit(state, BROKER, args) != (Error::Invalid.code(), 0) {
                    fail(b"PCM_RANGE");
                }
            }
            serial::write(b"H03:PCM:RANGE_REFUSED:PASS\n");

            // Seed only the broker's test page. The IPC probe has no new write op.
            for n in (0..FIXTURE_PERIOD_FRAMES).step_by(2) {
                let pair = data(&Pattern::A.frame(n)) | (data(&Pattern::A.frame(n + 1)) << 32);
                put(state, BROKER, PCM_WINDOW + OFFSET + u64::from(n) * 4, pair);
            }
        }
    }
}

/// Row 6: the broker's PCM window is mapped before the manifest audit.
/// Appended at the end so earlier panic locations stay unchanged.
#[inline(always)]
fn audit(state: &mut State) {
    #[cfg(feature = "test-h03-audio-pcm")]
    super::h03_pcm::map_window(state, BROKER);
    state.audit();
}

/// Row 6: `0xC0` stays above; `0xC1` goes to `h03_pcm::submit` in the pcm
/// profile, and every other number returns -2. Appended for the K3 note.
#[cfg(feature = "test-h03-audio-right")]
#[inline(always)]
fn route(_state: &mut State, _slot: usize, number: u64, _args: [u64; 6]) -> Option<(i64, u64)> {
    #[cfg(feature = "test-h03-audio-pcm")]
    if number == 0xC1 {
        return Some(super::h03_pcm::submit(_state, _slot, _args));
    }
    (number != 0xC0).then_some((Error::NoSys.code(), 0))
}

/// Row 6 broker exit in B2 order: reject and the bounded fence here
/// (`snd::exit_fence`), AUDIO Revoked by the exit cleanup, then the reclaim
/// from `poll` once the broker is Dead. Identities elsewhere; appended for
/// the K3 note.
#[cfg(feature = "test-h03-audio-ipc")]
#[inline(always)]
fn exit_fence() -> bool {
    #[cfg(feature = "test-h03-audio-pcm")]
    super::super::snd::exit_fence();
    true
}

#[cfg(feature = "test-h03-audio-ipc")]
#[inline(always)]
fn exit_reclaim(status: Status) -> Status {
    #[cfg(feature = "test-h03-audio-pcm")]
    if status == Status::Dead {
        super::super::snd::exit_reclaim();
    }
    status
}
