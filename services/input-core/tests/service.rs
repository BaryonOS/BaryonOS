//! Host capability/IPC model, not a kernel driver or native input execution.
use capability_core::{Cap, Engine, Message, SEND, TRANSFER};
use nieuw_os_input_core::{
    wire::{self, Operation, Request},
    Actor, ClientBinding, Configuration, Console, Error, Reply, Route, Service, QUEUE_CAPACITY,
};
use nieuw_os_sdk_runtime::{Handle, ReceiveEndpoint, Received};

const SERVICE: u64 = 10;
const EPOCH: u64 = 7;

struct Model {
    engine: Box<Engine>,
    service: Service,
    roots: [u64; 4],
    source_send: u64,
    control_send: u64,
    lifecycle_send: u64,
    app_send: [u64; 3],
    reply_roots: [u64; 2],
    reply_send: [u64; 2],
    source_id: u64,
    control_id: u64,
    lifecycle_id: u64,
    app_ids: [u64; 2],
}

fn endpoint(raw: u64) -> ReceiveEndpoint {
    ReceiveEndpoint::from_handle(Handle::from_raw(raw).unwrap())
}
fn number(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
fn request(operation: Operation, id: u64, arg0: u64, arg1: u64) -> Request {
    Request {
        operation,
        id,
        epoch: EPOCH,
        arg0,
        arg1,
    }
}

impl Model {
    fn new() -> Self {
        let mut engine = Box::new(Engine::new());
        for pid in [1, 2, 3, 4, 5, 6, SERVICE] {
            engine.register(pid).unwrap();
        }
        let roots = core::array::from_fn(|_| engine.create_endpoint(SERVICE).unwrap());
        let source_send = engine
            .bootstrap_delegate(SERVICE, roots[0], 1, SEND)
            .unwrap();
        let control_send = engine
            .bootstrap_delegate(SERVICE, roots[1], 2, SEND)
            .unwrap();
        let lifecycle_send = engine
            .bootstrap_delegate(SERVICE, roots[2], 3, SEND)
            .unwrap();
        let app_send = core::array::from_fn(|index| {
            engine
                .bootstrap_delegate(SERVICE, roots[3], 4 + index as u64, SEND)
                .unwrap()
        });
        let reply_roots =
            core::array::from_fn(|index| engine.create_endpoint(4 + index as u64).unwrap());
        let reply_send = core::array::from_fn(|index| {
            engine
                .bootstrap_delegate(4 + index as u64, reply_roots[index], SERVICE, SEND)
                .unwrap()
        });
        let configuration = Configuration {
            epoch: EPOCH,
            source: Actor {
                endpoint: endpoint(roots[0]),
                pid: 1,
            },
            compositor: Actor {
                endpoint: endpoint(roots[1]),
                pid: 2,
            },
            supervisor: Actor {
                endpoint: endpoint(roots[2]),
                pid: 3,
            },
            applications: endpoint(roots[3]),
            width: 800,
            height: 600,
        };
        let service = Service::new(
            configuration,
            &[
                ClientBinding { id: 101, pid: 4 },
                ClientBinding { id: 202, pid: 5 },
            ],
        )
        .unwrap();
        Self {
            engine,
            service,
            roots,
            source_send,
            control_send,
            lifecycle_send,
            app_send,
            reply_roots,
            reply_send,
            source_id: 0,
            control_id: 0,
            lifecycle_id: 0,
            app_ids: [0; 2],
        }
    }
    fn envelope(&mut self, pid: u64, send: u64, root: u64, payload: &[u8]) -> Received {
        let mut message = Message::new();
        message.tag = wire::TAG;
        message.len = payload.len() as u32;
        message.data[..payload.len()].copy_from_slice(payload);
        self.engine.send(pid, send, &message).unwrap();
        let delivered = self.engine.receive(SERVICE, root).unwrap();
        assert_eq!(delivered.sender_pid, pid);
        Received::from_bytes(delivered.encode(), u64::from(delivered.len)).unwrap()
    }
    fn call(&mut self, role: usize, pid: u64, send: u64, request: Request) -> Result<Reply, Error> {
        let received = self.envelope(pid, send, self.roots[role], &request.encode());
        self.service.handle(endpoint(self.roots[role]), &received)
    }
    fn sync(&mut self) -> Result<Reply, Error> {
        self.source_id += 1;
        self.call(
            0,
            1,
            self.source_send,
            request(Operation::Sync, self.source_id, 1, 0),
        )
    }
    fn sample(&mut self, status: u8, byte: u8) -> Result<Reply, Error> {
        self.source_id += 1;
        self.call(
            0,
            1,
            self.source_send,
            request(
                Operation::Sample,
                self.source_id,
                u64::from(status),
                u64::from(byte),
            ),
        )
    }
    fn key(&mut self, byte: u8) {
        self.sample(1, byte).unwrap();
    }
    fn mouse(&mut self, bytes: [u8; 3]) {
        for byte in bytes {
            self.sample(0x21, byte).unwrap();
        }
    }
    fn focus(&mut self, id: u64) -> Result<Reply, Error> {
        self.control_id += 1;
        self.call(
            1,
            2,
            self.control_send,
            request(Operation::Focus, self.control_id, id, 0),
        )
    }
    fn death(&mut self, operation: Operation, id: u64) -> Result<Reply, Error> {
        self.lifecycle_id += 1;
        self.call(
            2,
            3,
            self.lifecycle_send,
            request(operation, self.lifecycle_id, id, 0),
        )
    }
    fn app(&mut self, index: usize, operation: Operation, value: u64) -> Result<Reply, Error> {
        self.app_ids[index] += 1;
        self.call(
            3,
            4 + index as u64,
            self.app_send[index],
            request(operation, self.app_ids[index], value, 0),
        )
    }
    fn peek(&mut self, index: usize) -> Reply {
        self.app(index, Operation::Peek, 0).unwrap()
    }
    fn ack(&mut self, index: usize, reply: &Reply) {
        self.app(index, Operation::Ack, number(reply.payload(), 48))
            .unwrap();
    }
    fn start(&mut self) {
        self.sync().unwrap();
        self.focus(101).unwrap();
    }
    fn change(&mut self, bytes: [u8; 4]) -> Result<Reply, Error> {
        self.source_id += 1;
        let change = u64::from(u32::from_le_bytes(bytes));
        self.call(
            0,
            1,
            self.source_send,
            request(Operation::Change, self.source_id, change, 0),
        )
    }
    /// What the application gets next, apart from its cancellation.
    fn next(&mut self) -> Option<Reply> {
        let reply = self.peek(0);
        if number(reply.payload(), 24) == 1 {
            return None;
        }
        self.ack(0, &reply);
        Some(reply)
    }
    fn typed(&mut self) -> Option<(u8, u8, u8)> {
        let reply = self.next()?;
        Some((
            reply.payload()[41],
            reply.payload()[42],
            reply.payload()[44],
        ))
    }
}

const KEY_A: u8 = 4;
const SHIFT: u8 = 0xe1;

#[test]
fn only_the_four_kinds_of_change_with_valid_values_are_accepted() {
    let decode = |bytes: [u8; 8], arg1| {
        let change = u64::from_le_bytes(bytes);
        Request::decode(&request(Operation::Change, 1, change, arg1).encode(), EPOCH)
    };
    for good in [[1, 4, 1, 0], [2, 2, 0, 0], [3, 0x81, 0x7f, 0], [4, 0, 0, 0]] {
        let [a, b, c, d] = good;
        assert!(decode([a, b, c, d, 0, 0, 0, 0], 0).is_ok(), "{good:?}");
        assert!(decode([a, b, c, d, 0, 0, 0, 0], 1).is_err(), "{good:?}");
        assert!(decode([a, b, c, 1, 0, 0, 0, 0], 0).is_err(), "{good:?}");
        assert!(decode([a, b, c, d, 1, 0, 0, 0], 0).is_err(), "{good:?}");
    }
    for bad in [
        [0, 0, 0, 0],
        [5, 0, 0, 0],
        [1, 0, 1, 0],
        [1, 4, 2, 0],
        [2, 3, 1, 0],
        [2, 0, 2, 0],
        [4, 1, 0, 0],
        [4, 0, 1, 0],
    ] {
        let [a, b, c, d] = bad;
        assert!(decode([a, b, c, d, 0, 0, 0, 0], 0).is_err(), "{bad:?}");
    }
}

#[test]
fn only_the_source_sends_changes_and_only_after_it_started() {
    let mut m = Model::new();
    assert_eq!(m.change([1, KEY_A, 1, 0]), Err(Error::NotSynchronized));
    m.start();
    let change = u64::from(u32::from_le_bytes([1, KEY_A, 1, 0]));
    for (slot, sender, route) in [(3, 4, m.app_send[0]), (1, 2, m.control_send)] {
        assert_eq!(
            m.call(
                slot,
                sender,
                route,
                request(Operation::Change, 1, change, 0)
            ),
            Err(Error::WrongRole)
        );
    }
    let stolen_route = m
        .engine
        .bootstrap_delegate(SERVICE, m.roots[0], 4, SEND)
        .unwrap();
    let forged = request(Operation::Change, m.source_id + 1, change, 0);
    assert_eq!(m.call(0, 4, stolen_route, forged), Err(Error::Access));
    assert_eq!(m.service.queued(), 0);
    m.change([1, KEY_A, 1, 0]).unwrap();
    assert_eq!(m.typed(), Some((1, ui_core::PhysicalKey::A as u8, 0)));
}

#[test]
fn usb_and_ps2_devices_work_side_by_side() {
    let mut m = Model::new();
    m.start();
    m.change([1, SHIFT, 1, 0]).unwrap();
    m.key(0x1e);
    m.next().unwrap();
    let letter = m.typed().unwrap();
    assert_eq!((letter.0, letter.1), (1, ui_core::PhysicalKey::A as u8));
    assert_ne!(letter.2 & 1, 0, "Shift of the other keyboard counts");
    // A PS/2 mouse that only moves keeps the button that the USB mouse holds.
    m.change([2, 0, 1, 0]).unwrap();
    assert_eq!(m.next().unwrap().payload()[42..44], [1, 1]);
    m.mouse([8, 1, 0]);
    assert_eq!(m.next().unwrap().payload()[42..44], [1, 0]);
    m.change([2, 0, 0, 0]).unwrap();
    assert_eq!(m.next().unwrap().payload()[42..44], [0, 1]);
    // A PS/2 mouse that never releases its button cannot block the USB mouse.
    m.mouse([9, 0, 0]);
    assert_eq!(m.next().unwrap().payload()[42..44], [1, 1]);
    m.change([2, 0, 0, 0]).unwrap();
    assert_eq!(m.next().unwrap().payload()[42..44], [0, 1]);
}

fn change_a(m: &mut Model, usb: bool, down: bool) {
    if usb {
        m.change([1, KEY_A, u8::from(down), 0]).unwrap();
    } else {
        m.key(if down { 0x1e } else { 0x9e });
    }
}

// USB usage, translated PS/2 make code, lock flags in the high modifier byte.
const LOCK_KEYS: [(u8, u8, u8); 3] = [
    (0x39, 0x3a, 1), // Caps Lock
    (0x53, 0x45, 2), // Num Lock
    (0x47, 0x46, 4), // Scroll Lock
];

fn check_a_locks(m: &mut Model, usb: bool, expected: u8) {
    change_a(m, usb, true);
    let press = m.next().unwrap();
    assert_eq!(press.payload()[41..43], [1, ui_core::PhysicalKey::A as u8]);
    assert_eq!(press.payload()[45], expected);
    change_a(m, usb, false);
    assert_eq!(m.typed(), Some((3, ui_core::PhysicalKey::A as u8, 0)));
}

#[test]
fn shared_lock_keys_toggle_once_across_both_keyboards() {
    for (usage, scan, flag) in LOCK_KEYS {
        for usb_first in [false, true] {
            let mut m = Model::new();
            m.start();
            let change = |m: &mut Model, usb: bool, down: bool| {
                if usb {
                    m.change([1, usage, u8::from(down), 0]).unwrap();
                } else {
                    m.key(if down { scan } else { scan | 0x80 });
                }
            };
            change(&mut m, usb_first, true);
            assert_eq!(m.next().unwrap().payload()[45], flag);
            check_a_locks(&mut m, !usb_first, flag);
            change(&mut m, !usb_first, true);
            change(&mut m, usb_first, false);
            assert_eq!(m.typed(), None);
            check_a_locks(&mut m, usb_first, flag);
            change(&mut m, !usb_first, false);
            assert_eq!(m.next().unwrap().payload()[45], flag);
            change(&mut m, !usb_first, true);
            assert_eq!(m.next().unwrap().payload()[45], 0);
            check_a_locks(&mut m, usb_first, 0);
        }
    }
}

#[test]
fn shared_lock_keys_survive_decoder_sync() {
    for (usage, scan, flag) in LOCK_KEYS {
        for usb in [false, true] {
            let mut m = Model::new();
            m.start();
            for down in [true, false] {
                if usb {
                    m.change([1, usage, u8::from(down), 0]).unwrap();
                } else {
                    m.key(if down { scan } else { scan | 0x80 });
                }
                assert_eq!(m.next().unwrap().payload()[45], flag);
            }
            m.sync().unwrap();
            assert_eq!(m.next().unwrap().payload()[40], 3);
            check_a_locks(&mut m, !usb, flag);
        }
    }
}

#[test]
fn shared_lock_keys_ignore_old_ps2_makes_after_sync_until_break() {
    for (_, scan, flag) in LOCK_KEYS {
        let mut m = Model::new();
        m.start();
        m.key(scan);
        assert_eq!(m.next().unwrap().payload()[45], flag);
        m.key(scan | 0x80);
        assert_eq!(m.next().unwrap().payload()[45], flag);
        m.key(scan);
        assert_eq!(m.next().unwrap().payload()[45], 0);
        m.sync().unwrap();
        assert_eq!(m.next().unwrap().payload()[40], 3);
        m.key(scan);
        m.key(scan);
        assert_eq!(m.typed(), None);
        check_a_locks(&mut m, false, 0);
        m.key(scan | 0x80);
        assert_eq!(m.typed(), None);
        m.key(scan);
        assert_eq!(m.next().unwrap().payload()[45], flag);
        check_a_locks(&mut m, true, flag);
    }
}

#[test]
fn shared_key_is_released_only_by_the_last_keyboard() {
    let a = ui_core::PhysicalKey::A as u8;
    for usb_first in [false, true] {
        for usb_up_first in [false, true] {
            let mut m = Model::new();
            m.start();
            change_a(&mut m, usb_first, true);
            assert_eq!(m.typed(), Some((1, a, 0)));
            change_a(&mut m, !usb_first, true);
            assert_eq!(m.typed(), None);
            change_a(&mut m, usb_up_first, false);
            assert_eq!(m.typed(), None, "the other keyboard still holds A");
            change_a(&mut m, !usb_up_first, false);
            assert_eq!(m.typed(), Some((3, a, 0)));
            assert_eq!(m.typed(), None);
            change_a(&mut m, usb_first, true);
            assert_eq!(m.typed(), Some((1, a, 0)));
        }
    }
}

#[test]
fn shared_key_cannot_transfer_to_a_new_focus_on_partial_release() {
    for usb_first in [false, true] {
        let mut m = Model::new();
        m.start();
        change_a(&mut m, usb_first, true);
        change_a(&mut m, !usb_first, true);
        m.focus(202).unwrap();
        // Re-press on one keyboard while the other still holds the old focus's key.
        change_a(&mut m, usb_first, false);
        change_a(&mut m, usb_first, true);
        assert_eq!(number(m.peek(1).payload(), 24), 1);
        change_a(&mut m, usb_first, false);
        change_a(&mut m, !usb_first, false);
        assert_eq!(number(m.peek(1).payload(), 24), 1);
        change_a(&mut m, !usb_first, true);
        assert_eq!(
            m.peek(1).payload()[40..43],
            [1, 1, ui_core::PhysicalKey::A as u8]
        );
    }
}

#[test]
fn lost_ps2_break_allows_usb_but_never_transfers_a_repeat() {
    let a = ui_core::PhysicalKey::A as u8;
    for usb_held in [false, true] {
        let mut m = Model::new();
        m.start();
        change_a(&mut m, false, true);
        if usb_held {
            change_a(&mut m, true, true);
        }
        m.sync().unwrap();
        m.next().unwrap(); // cancellation
        if usb_held {
            change_a(&mut m, true, false);
        }
        for _ in 0..2 {
            change_a(&mut m, true, true);
            assert_eq!(m.typed(), Some((1, a, 0)));
            change_a(&mut m, false, true); // no old PS/2 make or repeat
            assert_eq!(m.typed(), None);
            change_a(&mut m, true, false);
            assert_eq!(m.typed(), Some((3, a, 0)));
        }
        change_a(&mut m, true, true);
        change_a(&mut m, false, false); // delayed break cannot release USB
        assert_eq!(m.typed(), Some((1, a, 0)));
        assert_eq!(m.typed(), None);
        change_a(&mut m, true, false);
        assert_eq!(m.typed(), Some((3, a, 0)));
        change_a(&mut m, false, true);
        assert_eq!(m.typed(), Some((1, a, 0)));
    }
}

#[test]
fn shared_key_stays_suppressed_across_decoder_reset() {
    let mut m = Model::new();
    m.start();
    change_a(&mut m, false, true);
    change_a(&mut m, true, true);
    m.focus(202).unwrap();
    m.sync().unwrap();
    let cancel = m.peek(1);
    m.ack(1, &cancel);
    change_a(&mut m, true, false);
    change_a(&mut m, false, true); // PS/2 typematic after reset
    assert_eq!(number(m.peek(1).payload(), 24), 1);
    change_a(&mut m, false, false);
    change_a(&mut m, true, true);
    assert_eq!(
        m.peek(1).payload()[40..43],
        [1, 1, ui_core::PhysicalKey::A as u8]
    );
}

#[test]
fn a_held_key_does_not_follow_the_focus_or_a_new_start() {
    for restart in [false, true] {
        let mut m = Model::new();
        m.start();
        m.change([1, SHIFT, 1, 0]).unwrap();
        m.change([1, KEY_A, 1, 0]).unwrap();
        if restart {
            m.sync().unwrap();
        } else {
            m.focus(202).unwrap();
            m.focus(101).unwrap();
        }
        m.next().unwrap(); // the cancellation
        assert_eq!(m.typed(), None);
        m.change([1, KEY_A, 1, 0]).unwrap();
        assert_eq!(m.typed(), None, "still the old press");
        // Shift is let go, and the next letter is small.
        m.change([1, SHIFT, 0, 0]).unwrap();
        m.change([1, KEY_A, 0, 0]).unwrap();
        assert_eq!(m.typed(), None);
        m.change([1, KEY_A, 1, 0]).unwrap();
        assert_eq!(m.typed(), Some((1, ui_core::PhysicalKey::A as u8, 0)));
    }
}

#[test]
fn lost_input_releases_usb_keys_and_buttons_but_not_a_held_ps2_key() {
    let mut m = Model::new();
    m.start();
    m.key(0x30); // B on the PS/2 keyboard
    m.change([1, SHIFT, 1, 0]).unwrap();
    m.change([2, 0, 1, 0]).unwrap();
    m.change([4, 0, 0, 0]).unwrap();
    let cancel = m.next().unwrap();
    assert_eq!(cancel.payload()[40..42], [3, 2]);
    assert_eq!(m.typed(), None);
    m.key(0x30);
    assert_eq!(m.typed(), None, "B is still held");
    m.change([1, SHIFT, 0, 0]).unwrap(); // nothing is held, so nothing happens
    assert_eq!(m.typed(), None);
    m.change([1, KEY_A, 1, 0]).unwrap();
    assert_eq!(m.typed(), Some((1, ui_core::PhysicalKey::A as u8, 0)));
    m.change([2, 0, 1, 0]).unwrap();
    assert_eq!(m.next().unwrap().payload()[42..44], [1, 1]);
}

#[test]
fn a_ps2_button_held_over_a_usb_click_is_no_new_press() {
    let mut m = Model::new();
    m.start();
    m.mouse([0x09, 0, 0]);
    m.next().unwrap();
    m.change([2, 0, 1, 0]).unwrap();
    assert_eq!(m.next().unwrap().payload()[42..44], [0, 1]);
    assert_eq!(m.next().unwrap().payload()[42..44], [1, 1]);
    m.change([2, 0, 0, 0]).unwrap();
    while m.next().is_some() {}
    m.mouse([0x09, 3, 0]); // still held
    assert_eq!(m.next().unwrap().payload()[42..44], [0, 0]);
    m.mouse([0x08, 0, 0]);
    m.mouse([0x09, 0, 0]);
    let pressed = std::iter::from_fn(|| m.next()).any(|r| r.payload()[42..44] == [1, 1]);
    assert!(pressed, "after its release it works again");
}

#[test]
fn usb_works_during_a_ps2_reset_and_its_end_cancels_nothing() {
    let mut m = Model::new();
    let sync = |m: &mut Model, profile| {
        m.source_id += 1;
        let sync = request(Operation::Sync, m.source_id, profile, 0);
        m.call(0, 1, m.source_send, sync).unwrap();
    };
    assert_eq!(m.change([1, KEY_A, 1, 0]), Err(Error::NotSynchronized));
    sync(&mut m, 0);
    m.focus(101).unwrap();
    while m.next().is_some() {}
    m.change([1, SHIFT, 1, 0]).unwrap();
    assert!(m.next().is_some());
    sync(&mut m, 1);
    // Shift is still down, and nothing was cancelled.
    m.change([1, KEY_A, 1, 0]).unwrap();
    let typed = m.typed().unwrap();
    assert_eq!(
        (typed.1, typed.2 != 0),
        (ui_core::PhysicalKey::A as u8, true)
    );
    m.key(0x30);
    assert!(m.next().is_some());
    // PS/2 samples stay closed until their own SYNC.
    sync(&mut m, 0);
    m.source_id += 1;
    let sample = request(Operation::Sample, m.source_id, 1, 0x30);
    assert_eq!(
        m.call(0, 1, m.source_send, sample).err(),
        Some(Error::NotSynchronized)
    );
    m.change([1, KEY_A, 0, 0]).unwrap();
}

#[test]
fn a_full_queue_does_not_leave_a_key_down() {
    let mut m = Model::new();
    m.start();
    for step in 0..16 {
        m.change([3, step, 1, 0]).unwrap();
    }
    assert_eq!(m.change([1, SHIFT, 1, 0]), Err(Error::QueueFull));
    m.sync().unwrap(); // as the source does after this answer
    m.change([1, SHIFT, 0, 0]).unwrap();
    m.change([1, KEY_A, 1, 0]).unwrap();
    m.next().unwrap(); // the cancellation
    assert_eq!(m.typed(), Some((1, ui_core::PhysicalKey::A as u8, 0)));
}

#[test]
fn usb_backslash_stays_down_until_both_usages_are_released() {
    let key = ui_core::PhysicalKey::Backslash as u8;
    for (first, second) in [(0x31, 0x32), (0x32, 0x31)] {
        for (up, last) in [(first, second), (second, first)] {
            let mut m = Model::new();
            m.start();
            m.change([1, first, 1, 0]).unwrap();
            assert_eq!(m.typed(), Some((1, key, 0)));
            for (usage, down) in [(first, 1), (second, 1), (second, 1), (up, 0), (up, 0)] {
                m.change([1, usage, down, 0]).unwrap();
                assert_eq!(m.typed(), None);
            }
            m.change([1, last, 0, 0]).unwrap();
            assert_eq!(m.typed(), Some((3, key, 0)));
            m.change([1, last, 0, 0]).unwrap();
            assert_eq!(m.typed(), None);
            m.change([1, first, 1, 0]).unwrap();
            assert_eq!(m.typed(), Some((1, key, 0)));
        }
    }
}

#[test]
fn the_pointer_moves_down_and_keys_without_a_place_do_nothing() {
    let mut m = Model::new();
    m.start();
    m.change([3, 5, 7, 0]).unwrap();
    assert_eq!(m.service.cursor(), (5, 7));
    let event = m.next().unwrap();
    assert_eq!(event.payload()[46..48], (-7i16).to_le_bytes());
    m.change([1, 0xa4, 1, 0]).unwrap();
    assert_eq!(m.typed(), None);
    // The key next to Enter has two usages and is one key.
    m.change([1, 0x32, 1, 0]).unwrap();
    assert_eq!(m.typed().unwrap().1, ui_core::PhysicalKey::Backslash as u8);
    // A lock key counts once for each press.
    for (down, caps) in [(1, true), (0, true), (1, false)] {
        m.change([1, 0x39, down, 0]).unwrap();
        assert_eq!(m.next().unwrap().payload()[45] & 1 != 0, caps);
    }
}

#[test]
fn fixed_wire_is_canonical_and_every_short_or_extra_input_is_rejected() {
    let expected = request(Operation::Sync, 9, 1, 0);
    let mut bytes = [0u8; 96];
    bytes[..8].copy_from_slice(&[b'I', b'N', b'P', b'1', 1, 0, 1, 0]);
    bytes[8] = 9;
    bytes[16] = 7;
    bytes[24] = 1;
    assert_eq!(expected.encode(), bytes);
    assert_eq!(Request::decode(&bytes, EPOCH), Ok(expected));
    for length in 0..wire::SIZE {
        assert_eq!(
            Request::decode(&bytes[..length], EPOCH),
            Err(Error::Malformed)
        );
    }
    let mut long = bytes.to_vec();
    long.push(0);
    assert_eq!(Request::decode(&long, EPOCH), Err(Error::Malformed));
    for offset in [0, 4, 6, 40, 71, 95] {
        let mut malformed = bytes;
        malformed[offset] ^= 0x40;
        assert_eq!(Request::decode(&malformed, EPOCH), Err(Error::Malformed));
    }
    assert_eq!(Request::decode(&bytes, EPOCH + 1), Err(Error::WrongEpoch));
    for bad in [
        request(Operation::Sync, 1, 2, 0),
        request(Operation::Sample, 1, 256, 0),
        request(Operation::Peek, 1, 101, 0),
        request(Operation::Ack, 1, 0, 0),
    ] {
        assert_eq!(Request::decode(&bad.encode(), EPOCH), Err(Error::Malformed));
    }
}

#[test]
fn authority_engine_sender_and_ingress_cannot_be_replaced_by_application_payload() {
    let mut m = Model::new();
    m.start();
    for operation in [
        Operation::Sync,
        Operation::Sample,
        Operation::Focus,
        Operation::ClientDead,
    ] {
        let (a, b) = match operation {
            Operation::Sync => (1, 0),
            Operation::Sample => (1, 0x1e),
            _ => (101, 0),
        };
        let result = m.call(3, 4, m.app_send[0], request(operation, 1, a, b));
        assert_eq!(result, Err(Error::WrongRole));
    }
    // Even a mistakenly delegated protected endpoint still checks kernel PID.
    let misdelegated = m
        .engine
        .bootstrap_delegate(SERVICE, m.roots[0], 4, SEND)
        .unwrap();
    assert_eq!(
        m.call(0, 4, misdelegated, request(Operation::Sample, 2, 1, 0x1e)),
        Err(Error::Access)
    );
    // A third process sharing application SEND cannot claim either binding.
    assert_eq!(
        m.call(3, 6, m.app_send[2], request(Operation::Peek, 1, 0, 0)),
        Err(Error::Access)
    );
    let mut forged = Message::new();
    forged.sender_pid = 1;
    assert!(m.engine.send(4, m.app_send[0], &forged).is_err());
    assert_eq!(m.service.queued(), 0);
    m.key(0x1e);
    let reply = m.peek(0);
    assert_eq!(reply.route(), Route::Client(101));
    assert_eq!(&reply.payload()[40..46], &[1, 1, 29, 0, 0, 0]); // Physical A press.
    assert_eq!(number(reply.payload(), 32), 101);
}

#[test]
fn negative_reply_stays_on_authenticated_route_with_no_success_or_event_payload() {
    let mut m = Model::new();
    let received = m.envelope(
        4,
        m.app_send[0],
        m.roots[3],
        &request(Operation::Focus, 1, 202, 0).encode(),
    );
    assert_eq!(
        m.service.handle(endpoint(m.roots[3]), &received),
        Err(Error::WrongRole)
    );
    let rejected = m
        .service
        .error_reply(endpoint(m.roots[3]), &received, Error::WrongRole)
        .unwrap();
    assert_eq!(rejected.route(), Route::Client(101));
    assert_eq!(number(rejected.payload(), 24), 7);
    assert_eq!(number(rejected.payload(), 32), 101);
    assert!(rejected.payload()[40..].iter().all(|byte| *byte == 0));
    let intruder = m.envelope(
        6,
        m.app_send[2],
        m.roots[3],
        &request(Operation::Peek, 1, 0, 0).encode(),
    );
    assert_eq!(
        m.service
            .error_reply(endpoint(m.roots[3]), &intruder, Error::Access),
        Err(Error::Access)
    );
}

#[test]
fn focus_change_invalidates_prepared_reply_and_suppresses_old_held_key() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    let old = m.peek(0);
    assert!(m.service.reply_is_current(&old));
    m.focus(202).unwrap();
    assert!(!m.service.reply_is_current(&old));
    let cancel = m.peek(0);
    assert_eq!(&cancel.payload()[40..42], &[3, 1]);
    assert_eq!(number(cancel.payload(), 56), number(old.payload(), 56));
    m.key(0x1e); // physical repeat remains owned by the old focus
    assert_eq!(number(m.peek(1).payload(), 24), 1);
    m.key(0x9e);
    m.key(0x1e);
    let fresh = m.peek(1);
    assert_eq!(fresh.payload()[40], 1);
    assert!(number(fresh.payload(), 56) > number(old.payload(), 56));
    m.ack(0, &cancel); // acknowledging A's cancel cannot remove B's key
    assert_eq!(m.service.queued(), 1);
}

#[test]
fn offered_input_is_not_consumed_by_real_ipc_queue_backpressure() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    let reply = m.peek(0);
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.engine
            .send(SERVICE, m.reply_send[0], &Message::new())
            .unwrap();
    }
    let mut message = Message::new();
    message.tag = wire::TAG;
    message.len = wire::SIZE as u32;
    message.data[..wire::SIZE].copy_from_slice(reply.payload());
    assert_eq!(
        m.engine.send(SERVICE, m.reply_send[0], &message),
        Err(capability_core::Error::Again)
    );
    assert_eq!(m.service.queued(), 1);
    let again = m.peek(0);
    assert_eq!(number(again.payload(), 48), number(reply.payload(), 48));
    for _ in 0..capability_core::QUEUE_CAPACITY {
        m.engine.receive(4, m.reply_roots[0]).unwrap();
    }
    assert!(m.service.reply_is_current(&again));
    m.engine.send(SERVICE, m.reply_send[0], &message).unwrap();
    let delivered = m.engine.receive(4, m.reply_roots[0]).unwrap();
    assert_eq!(delivered.sender_pid, SERVICE);
    assert_eq!(&delivered.data[..wire::SIZE], reply.payload());
    m.ack(0, &again);
    assert_eq!(m.service.queued(), 0);
}

#[test]
fn application_counter_exhaustion_stops_only_its_own_requests() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    m.call(
        3,
        4,
        m.app_send[0],
        request(Operation::Peek, u64::MAX, 0, 0),
    )
    .unwrap();
    assert_eq!(m.app(0, Operation::Peek, 0), Err(Error::StaleRequest));
    assert!(!m.service.is_halted());
    assert!(m.service.is_online());
    m.focus(202).unwrap();
    m.key(0x9e);
    m.key(0x1e);
    let other = m.peek(1);
    assert_eq!(other.route(), Route::Client(202));
    assert_eq!(other.payload()[40], 1);
}

#[test]
fn empty_is_an_observation_and_does_not_hide_a_later_cancellation() {
    let mut m = Model::new();
    m.start();
    let empty = m.peek(0);
    assert_eq!(number(empty.payload(), 24), 1);
    m.key(0x1e);
    m.focus(202).unwrap();
    // Empty says nothing about present focus or authorization. Only actual
    // event/cancel replies carry a generation/sequence requiring invalidation.
    assert!(m.service.reply_is_current(&empty));
    let cancel = m.peek(0);
    assert_eq!(cancel.payload()[40], 3);
    assert!(m.service.reply_is_current(&cancel));
}

#[test]
fn stale_ack_cannot_remove_a_new_cancel_or_event() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    let old = m.peek(0);
    m.focus(202).unwrap();
    assert_eq!(
        m.app(0, Operation::Ack, number(old.payload(), 48)),
        Err(Error::StaleAck)
    );
    let cancel = m.peek(0);
    m.ack(0, &cancel);
    assert_eq!(
        m.app(0, Operation::Ack, number(cancel.payload(), 48)),
        Err(Error::StaleAck)
    );
    m.key(0x9e);
    m.key(0x1e);
    let b = m.peek(1);
    assert_eq!(
        m.app(0, Operation::Ack, number(b.payload(), 48)),
        Err(Error::StaleAck)
    );
    assert_eq!(m.service.queued(), 1);
}

#[test]
fn queue_overflow_has_priority_cancellation_and_no_stuck_repeat() {
    let mut m = Model::new();
    m.start();
    for _ in 0..QUEUE_CAPACITY {
        m.key(0x1e);
    }
    assert_eq!(m.sample(1, 0x1e), Err(Error::QueueFull));
    assert_eq!(m.service.queued(), 0);
    assert!(m.service.is_online());
    let cancel = m.peek(0);
    assert_eq!(&cancel.payload()[40..42], &[3, 3]);
    m.key(0x1e);
    assert_eq!(m.service.queued(), 0);
    m.ack(0, &cancel);
    m.key(0x9e);
    m.key(0x1e);
    assert_eq!(&m.peek(0).payload()[40..42], &[1, 1]);
}

#[test]
fn source_gap_and_controller_fault_require_explicit_authenticated_resync() {
    let mut m = Model::new();
    m.start();
    m.key(0x2a);
    m.source_id += 1; // one byte was lost before the next received sample
    assert_eq!(m.sample(1, 0x1e), Err(Error::StreamLost));
    assert!(!m.service.is_online());
    assert_eq!(m.sample(1, 0x1e), Err(Error::NotSynchronized));
    let before = m.peek(0);
    assert_eq!(&before.payload()[40..42], &[3, 2]);
    m.sync().unwrap();
    assert!(!m.service.reply_is_current(&before));
    let cancel = m.peek(0);
    m.ack(0, &cancel);
    m.key(0x2a); // reset decoder sees make; known old held Shift stays suppressed
    m.key(0x1e);
    let typed = m.peek(0);
    assert_eq!(&typed.payload()[44..46], &[0, 0]);
    assert_eq!(m.sample(0xc1, 0x1e), Err(Error::ControllerFault));
    assert!(!m.service.is_online());
}

#[test]
fn held_without_focus_survives_resync_and_real_break_rearms_immediately() {
    for repeat in [false, true] {
        let mut m = Model::new();
        m.sync().unwrap();
        m.key(0x1d);
        m.focus(101).unwrap();
        m.sync().unwrap();
        let cancel = m.peek(0);
        m.ack(0, &cancel);
        if repeat {
            m.key(0x1d);
        }
        m.key(0x1e);
        let typed = m.peek(0);
        assert_eq!(&typed.payload()[44..46], &[0, 0]);
        m.ack(0, &typed);
        m.key(0x9d);
        m.key(0x1d);
        let control = m.peek(0);
        assert_eq!(control.payload()[42], 28);
        assert_eq!(&control.payload()[44..46], &[4, 0]);
    }
}

#[test]
fn ps2_mouse_bytes_translate_real_deltas_buttons_and_bounded_coordinates() {
    let mut m = Model::new();
    m.start();
    m.mouse([0x29, 5, 254]); // right 5, down 2, left button pressed
    let mouse = m.peek(0);
    assert_eq!(&mouse.payload()[40..44], &[2, 0, 1, 1]);
    assert_eq!(
        i16::from_le_bytes(mouse.payload()[44..46].try_into().unwrap()),
        5
    );
    assert_eq!(
        i16::from_le_bytes(mouse.payload()[46..48].try_into().unwrap()),
        -2
    );
    assert_eq!(m.service.cursor(), (5, 2));
    m.ack(0, &mouse);
    m.focus(202).unwrap();
    m.mouse([0x09, 3, 0]); // left stays physically held across focus
    let next = m.peek(1);
    assert_eq!(&next.payload()[42..44], &[0, 0]);
    assert_eq!(m.service.cursor(), (8, 2));
}

#[test]
fn client_death_removes_focus_and_cannot_be_reversed_by_replayed_requests() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    let old = m.peek(0);
    m.death(Operation::ClientDead, 101).unwrap();
    assert_eq!(m.service.focus(), None);
    assert!(!m.service.reply_is_current(&old));
    assert_eq!(m.app(0, Operation::Peek, 0), Err(Error::ActorDead));
    assert_eq!(m.focus(101), Err(Error::ActorDead));
    m.focus(202).unwrap();
    m.key(0x1e);
    assert_eq!(number(m.peek(1).payload(), 24), 1);
    m.key(0x9e);
    m.key(0x1e);
    assert_eq!(m.peek(1).payload()[40], 1);
}

#[test]
fn source_and_compositor_death_are_permanent_for_the_bootstrap_lifetime() {
    for operation in [Operation::SourceDead, Operation::CompositorDead] {
        let mut m = Model::new();
        m.start();
        m.key(0x1e);
        let old = m.peek(0);
        m.death(operation, 0).unwrap();
        assert!(!m.service.reply_is_current(&old));
        assert_eq!(m.service.focus(), None);
        let cancel = m.peek(0);
        assert_eq!(cancel.payload()[40], 3);
        if operation == Operation::SourceDead {
            assert_eq!(m.sync(), Err(Error::ActorDead));
        } else {
            assert_eq!(m.focus(101), Err(Error::ActorDead));
        }
    }
}

#[test]
fn replayed_focus_or_lifecycle_and_old_epoch_cannot_modify_current_authority() {
    let mut m = Model::new();
    m.start();
    m.focus(202).unwrap();
    let current = m.service.focus();
    assert_eq!(
        m.call(1, 2, m.control_send, request(Operation::Focus, 1, 101, 0)),
        Err(Error::StaleRequest)
    );
    assert_eq!(m.service.focus(), current);
    let wrong_epoch = Request {
        epoch: EPOCH - 1,
        ..request(Operation::Sample, m.source_id + 1, 1, 0x1e)
    };
    assert_eq!(
        m.call(0, 1, m.source_send, wrong_epoch),
        Err(Error::WrongEpoch)
    );
    m.key(0x1e);
    assert_eq!(m.service.queued(), 1);
    m.death(Operation::ClientDead, 101).unwrap();
    assert_eq!(
        m.call(
            2,
            3,
            m.lifecycle_send,
            request(Operation::ClientDead, 1, 202, 0)
        ),
        Err(Error::StaleRequest)
    );
    assert_eq!(m.service.focus(), current);
    let reply = m.peek(1);
    assert!(m.service.reply_is_current(&reply));
}

#[test]
fn malformed_mouse_packet_stops_stream_and_resync_does_not_inherit_modifier() {
    let mut m = Model::new();
    m.start();
    m.key(0x2a);
    assert_eq!(m.sample(0x21, 0), Err(Error::DecodeFault));
    assert!(!m.service.is_online());
    m.sync().unwrap();
    let cancel = m.peek(0);
    m.ack(0, &cancel);
    m.key(0x1e);
    let typed = m.peek(0);
    assert_eq!(&typed.payload()[44..46], &[0, 0]);
}

#[test]
fn unexpected_delegated_caps_are_rejected_and_adapter_can_close_them_without_leak() {
    let mut m = Model::new();
    let transferable = m
        .engine
        .derive(4, m.reply_roots[0], SEND | TRANSFER)
        .unwrap();
    let before = m.engine.stats().handles;
    let mut message = Message::new();
    message.tag = wire::TAG;
    message.len = wire::SIZE as u32;
    message.data[..wire::SIZE].copy_from_slice(&request(Operation::Peek, 1, 0, 0).encode());
    message.cap_count = 1;
    message.caps[0] = Cap {
        handle: transferable,
        rights: SEND,
    };
    m.engine.send(4, m.app_send[0], &message).unwrap();
    let delivered = m.engine.receive(SERVICE, m.roots[3]).unwrap();
    let received = Received::from_bytes(delivered.encode(), u64::from(delivered.len)).unwrap();
    assert_eq!(
        m.service.handle(endpoint(m.roots[3]), &received),
        Err(Error::UnexpectedCaps)
    );
    for index in 0..received.cap_count() {
        m.engine
            .close(SERVICE, received.cap(index).unwrap().handle.raw())
            .unwrap();
    }
    assert_eq!(m.engine.stats().handles, before);
    assert!(m.engine.check_invariants());
}

#[test]
fn malformed_or_stale_samples_do_not_inject_extra_input_and_memory_is_bounded() {
    let mut m = Model::new();
    m.start();
    m.key(0x1e);
    let same = request(Operation::Sample, m.source_id, 1, 0x1e);
    assert_eq!(m.call(0, 1, m.source_send, same), Err(Error::StaleRequest));
    assert_eq!(m.service.queued(), 1);
    let mut bad = same.encode();
    bad[95] = 1;
    let received = m.envelope(1, m.source_send, m.roots[0], &bad);
    assert_eq!(
        m.service.handle(endpoint(m.roots[0]), &received),
        Err(Error::Malformed)
    );
    assert_eq!(m.service.queued(), 1);
    println!("bounded Service bytes={}", core::mem::size_of::<Service>());
    assert!(core::mem::size_of::<Service>() <= 8192);
    assert_eq!(
        m.call(
            0,
            1,
            m.source_send,
            request(Operation::Sample, u64::MAX, 1, 0x1e)
        ),
        Err(Error::CounterExhausted)
    );
    assert!(m.service.is_halted());
    assert_eq!(m.service.focus(), None);
}

#[test]
fn configuration_rejects_aliased_roles_duplicate_clients_and_zero_geometry() {
    let m = Model::new();
    let endpoint0 = endpoint(m.roots[0]);
    let good = Configuration {
        epoch: EPOCH,
        source: Actor {
            endpoint: endpoint0,
            pid: 1,
        },
        compositor: Actor {
            endpoint: endpoint(m.roots[1]),
            pid: 2,
        },
        supervisor: Actor {
            endpoint: endpoint(m.roots[2]),
            pid: 3,
        },
        applications: endpoint(m.roots[3]),
        width: 800,
        height: 600,
    };
    for c in [
        Configuration { epoch: 0, ..good },
        Configuration { width: 0, ..good },
        Configuration {
            applications: endpoint0,
            ..good
        },
    ] {
        assert!(matches!(
            Service::new(c, &[ClientBinding { id: 101, pid: 4 }]),
            Err(Error::Configuration)
        ));
    }
    assert!(matches!(
        Service::new(
            good,
            &[
                ClientBinding { id: 101, pid: 4 },
                ClientBinding { id: 101, pid: 5 }
            ]
        ),
        Err(Error::Configuration)
    ));
    assert!(matches!(
        Service::new(
            good,
            &[
                ClientBinding { id: 101, pid: 4 },
                ClientBinding { id: 202, pid: 4 }
            ]
        ),
        Err(Error::Configuration)
    ));
}

/// The second client is the process that asks for every secret.
fn with_entry() -> Model {
    let mut m = Model::new();
    m.service = m.service.with_entry(202).unwrap();
    m.sync().unwrap();
    m
}
fn events(m: &mut Model, index: usize) -> Vec<(u64, u8)> {
    let mut found = Vec::new();
    loop {
        let reply = m.peek(index);
        if number(reply.payload(), 24) == 1 {
            return found;
        }
        found.push((number(reply.payload(), 48), reply.payload()[42]));
        m.ack(index, &reply);
    }
}

#[test]
fn only_the_side_with_the_console_gets_input_or_chooses_who_gets_it() {
    let mut m = with_entry();
    let refused = |m: &mut Model, index| m.app(index, Operation::Peek, 0).unwrap_err();
    for number in 1..3 {
        m.service.console(number, Console::Nobody).unwrap();
        m.key(0x1e);
        m.key(0x9e);
        assert_eq!(m.focus(101), Err(Error::WrongRole));
        assert_eq!(
            (refused(&mut m, 0), refused(&mut m, 1)),
            (Error::Access, Error::Access)
        );
    }
    m.service.console(2, Console::Entry).unwrap();
    assert_eq!(m.focus(101), Err(Error::WrongRole));
    m.key(0x1e);
    assert_eq!(refused(&mut m, 0), Error::Access);
    assert_eq!(events(&mut m, 1).len(), 1);
    m.key(0x9e);
    m.service.console(3, Console::Desktop).unwrap();
    assert_eq!(refused(&mut m, 1), Error::Access);
    assert!(events(&mut m, 0).is_empty(), "nothing of before the change");
    m.key(0x1e);
    assert!(
        events(&mut m, 0).is_empty(),
        "the compositor chose nobody yet"
    );
    m.focus(101).unwrap();
    m.key(0x30);
    assert_eq!(events(&mut m, 0).len(), 1);
}

#[test]
fn what_is_held_during_a_change_reaches_the_other_side_only_after_a_release() {
    const A: u8 = ui_core::PhysicalKey::A as u8;
    for (usb, to) in [
        (false, Console::Desktop),
        (true, Console::Desktop),
        (false, Console::Entry),
        (true, Console::Entry),
    ] {
        let mut m = with_entry();
        let (first, index) = match to {
            Console::Desktop => (Console::Entry, 0),
            _ => (Console::Desktop, 1),
        };
        m.service.console(1, first).unwrap();
        if first == Console::Desktop {
            m.focus(101).unwrap();
        }
        change_a(&mut m, usb, true);
        m.mouse([9, 0, 0]);
        m.service.console(2, Console::Nobody).unwrap();
        // The source still brings what it had: this key goes down during the change.
        m.key(0x30);
        m.service.console(2, to).unwrap();
        if to == Console::Desktop {
            m.focus(101).unwrap();
        }
        // A PS/2 keyboard repeats them by itself.
        for _ in 0..3 {
            m.key(0x30);
            if !usb {
                m.key(0x1e);
            }
        }
        m.mouse([9, 0, 0]);
        m.key(0xb0);
        change_a(&mut m, usb, false);
        m.mouse([8, 0, 0]);
        assert!(events(&mut m, index).is_empty(), "{usb} {to:?}");
        change_a(&mut m, usb, true);
        assert_eq!(events(&mut m, index).last().unwrap().1, A);
    }
}

#[test]
fn a_keyboard_that_is_unplugged_with_a_key_held_gives_nothing_to_the_other_side() {
    let mut m = with_entry();
    m.service.console(1, Console::Entry).unwrap();
    m.change([1, KEY_A, 1, 0]).unwrap();
    m.service.console(2, Console::Desktop).unwrap();
    m.focus(101).unwrap();
    m.change([4, 0, 0, 0]).unwrap();
    assert!(events(&mut m, 0)
        .iter()
        .all(|(_, key)| *key != ui_core::PhysicalKey::A as u8));
    m.change([1, KEY_A, 1, 0]).unwrap();
    assert_eq!(events(&mut m, 0).len(), 1);
}

#[test]
fn the_desktop_cannot_count_what_was_typed_on_the_sign_in_page() {
    let after = |letters: usize, read: bool| {
        let mut m = with_entry();
        m.service.console(1, Console::Entry).unwrap();
        for _ in 0..letters {
            m.key(0x1e);
            m.key(0x9e);
            m.mouse([8, 5, 5]);
            if read {
                events(&mut m, 1);
            }
        }
        m.service.console(2, Console::Desktop).unwrap();
        m.focus(101).unwrap();
        m.mouse([8, 1, 0]);
        *m.peek(0).payload()
    };
    assert_eq!(after(0, true), after(9, true));
    // Also when so much came that the queue was full.
    assert_eq!(after(0, true), after(40, false));
}

#[test]
fn a_desktop_that_reads_nothing_cannot_hold_ctrl_alt_delete_off() {
    let mut m = with_entry();
    m.service.console(1, Console::Desktop).unwrap();
    m.focus(101).unwrap();
    for full in 0..40 {
        for _ in 0..full {
            m.mouse([8, 1, 0]);
        }
        for byte in [0x1d, 0x1d, 0x38, 0x38, 0xe0, 0x53] {
            m.key(byte);
        }
        assert!(m.service.take_attention(), "{full}");
        for byte in [0xe0, 0xd3, 0xb8, 0x9d] {
            m.key(byte);
        }
    }
}

#[test]
fn a_delete_that_went_down_before_ctrl_and_alt_works_again_after_its_release() {
    let mut m = with_entry();
    m.service.console(1, Console::Desktop).unwrap();
    m.focus(101).unwrap();
    for byte in [0xe0, 0x53, 0x1d, 0x38, 0xe0, 0xd3, 0xb8, 0x9d] {
        m.key(byte);
    }
    events(&mut m, 0);
    m.key(0xe0);
    m.key(0x53);
    assert_eq!(events(&mut m, 0).len(), 1);
}

#[test]
fn ctrl_alt_delete_is_noticed_on_every_side_and_no_client_gets_the_delete() {
    let mut m = with_entry();
    for (number, console) in [
        (1, Console::Desktop),
        (2, Console::Nobody),
        (2, Console::Entry),
    ] {
        m.service.console(number, console).unwrap();
        if console == Console::Desktop {
            m.focus(101).unwrap();
            for byte in [0xe0, 0x53] {
                m.key(byte);
            }
            assert!(!m.service.take_attention(), "Delete alone");
            for byte in [0xe0, 0xd3, 0x1d, 0x38] {
                m.key(byte);
            }
            events(&mut m, 0);
        }
        // Control and Alt stay down during both changes.
        for byte in [0xe0, 0x53, 0xe0, 0x53] {
            m.key(byte);
        }
        assert!(m.service.take_attention(), "{console:?}");
        assert!(!m.service.take_attention());
        assert_eq!(m.service.queued(), 0);
        for byte in [0xe0, 0xd3] {
            m.key(byte);
        }
        assert_eq!(m.service.queued(), 0);
    }
}

#[test]
fn an_old_number_never_gives_input_again() {
    let mut m = with_entry();
    m.service.console(5, Console::Entry).unwrap();
    m.key(0x1e);
    assert_eq!(
        m.service.console(5, Console::Desktop),
        Err(Error::CounterExhausted)
    );
    assert!(m.service.is_halted());
    let mut m = with_entry();
    assert_eq!(
        m.service.console(1 << 32, Console::Entry),
        Err(Error::CounterExhausted)
    );
    assert!(Model::new().service.console(1, Console::Entry).is_err());
}
