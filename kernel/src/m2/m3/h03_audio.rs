//! H03-T3b TEST-only trusted boot bindings for the VM-SND-1 audio broker.
//! This proves only fixture creation and authority separation. The ring-3
//! broker, message oracle and PCM output are later slices.
use super::*;
use capability_core::{Cap, Error, Message, RECV, SEND};

const BROKER: usize = 0;
const CLIENTS: [usize; 2] = [1, 2];
const LANES: usize = 2; // Private control and data for each client.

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
    state.spawn_process_from(CLIENTS[1], SDK_APP_ELF);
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
        || before.handles != 12
        || before.queued_messages != 0
        || !engine.check_invariants()
    {
        fail(b"ENGINE_STATE");
    }
    serial::write(b"H03:BOOTSTRAP:PASS\n");
    serial::exit(0x10)
}

pub fn poll(_state: &mut State) -> Option<*const u64> {
    fail(b"UNEXPECTED_POLL")
}

pub fn observe_exit(_state: &mut State, _slot: usize, _counter: u64) {
    fail(b"UNEXPECTED_EXIT")
}

pub fn observe_fault(_state: &mut State, _slot: usize, _context: &[u64; 22], _counter: u64) {
    fail(b"UNEXPECTED_FAULT")
}
