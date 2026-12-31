use super::PersonalPins;
use crate::settings::{Settings, Target};
use nieuw_os_sdk_runtime::{
    preferences::{Binding, Frame, Transport, BEGIN, COMMIT, OK, PART, READ, SIZE, STAGED, TAG},
    Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use std::{cell::RefCell, rc::Rc, vec::Vec};

struct Store {
    binding: Option<Binding>,
    value: Vec<u8>,
    revision: u64,
    staged: Vec<u8>,
    requests: Vec<u8>,
    reply: Option<Received>,
    lose_ack: bool,
}

struct Port(Rc<RefCell<Store>>);

impl Transport for Port {
    fn binding(&mut self) -> Option<Binding> {
        self.0.borrow().binding
    }
    fn now(&mut self) -> Result<u64, Error> {
        Ok(0)
    }
}

impl nieuw_os_sdk_runtime::Transport for Port {
    fn send(&mut self, endpoint: SendEndpoint, message: &Outgoing) -> Result<(), Error> {
        let mut store = self.0.borrow_mut();
        let binding = store.binding.unwrap();
        assert_eq!(endpoint, binding.send);
        let request = Frame::decode(&message.as_bytes()[64..64 + SIZE]).unwrap();
        assert_eq!(request.epoch, binding.sequence);
        store.requests.push(request.op);
        let mut reply = Frame {
            status: STAGED,
            data: &[],
            ..request
        };
        if request.op == READ {
            reply.status = OK;
            reply.total = store.value.len() as u64;
            reply.revision = store.revision;
            reply.data = &store.value;
        } else {
            assert_eq!(request.expected, store.revision);
            match request.op {
                BEGIN => store.staged.clear(),
                PART => store.staged.extend_from_slice(request.data),
                COMMIT => {
                    assert_eq!(request.total, store.staged.len() as u64);
                    store.value = core::mem::take(&mut store.staged);
                    store.revision += 1;
                    reply.status = OK;
                    reply.revision = store.revision;
                }
                _ => panic!("unexpected operation"),
            }
        }
        let mut bytes = *Outgoing::new(TAG, &reply.encode().unwrap())?.as_bytes();
        bytes[..8].copy_from_slice(&binding.peer_pid.to_le_bytes());
        store.reply = Some(Received::from_bytes(bytes, SIZE as u64)?);
        Ok(())
    }
    fn receive(&mut self, endpoint: ReceiveEndpoint) -> Result<Received, Error> {
        let mut store = self.0.borrow_mut();
        assert_eq!(endpoint, store.binding.unwrap().receive);
        if store.lose_ack && store.requests.last() == Some(&COMMIT) {
            store.reply = None;
            store.lose_ack = false;
            return Err(Error::Kernel(-5));
        }
        store.reply.take().ok_or(Error::Kernel(-8))
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), Error> {
        Ok(())
    }
}

/// Theme, text size, reduced motion and the screen timer.
const DEFAULTS: [u8; 4] = [77, 79, 78, 91];
fn binding(user: u64) -> Binding {
    let handle = |n: u64| Handle::from_raw((1 << 32) | n).unwrap();
    Binding {
        sequence: user * 2,
        peer_pid: 7,
        send: SendEndpoint::from_handle(handle(user * 2 - 1)),
        receive: ReceiveEndpoint::from_handle(handle(user * 2)),
        user,
        key: (1 << 32) | user,
        packed: 0,
        auth_epoch: user,
    }
}

struct Harness {
    store: Rc<RefCell<Store>>,
    pins: PersonalPins<Port>,
    settings: Settings,
}

impl Harness {
    fn new(value: &[u8]) -> Self {
        let store = Rc::new(RefCell::new(Store {
            binding: Some(binding(1)),
            value: value.to_vec(),
            revision: if value.is_empty() { 0 } else { 4 },
            staged: Vec::new(),
            requests: Vec::new(),
            reply: None,
            lose_ack: false,
        }));
        Self {
            pins: PersonalPins::new(Port(store.clone())),
            settings: Settings::new(),
            store,
        }
    }

    fn turn(&mut self) {
        let current = self.store.borrow().binding;
        self.pins.turn(&mut self.settings, current);
    }

    fn settle(&mut self) {
        for _ in 0..16 {
            self.turn();
        }
    }

    fn toggle_theme(&mut self) {
        self.settings.select(0);
        for action in [Target::Quick, Target::EditPins, Target::Pin(0)] {
            self.settings.quick_action(action);
        }
    }
}

#[test]
fn ordered_pins_round_trip_once_at_the_loaded_revision_and_clear_on_lock() {
    for (initial, loaded, edited, revision) in [
        (&b""[..], &[77, 79, 78, 91][..], &[79, 78, 91][..], 1),
        (&b"PIN1NM"[..], &[78, 77][..], &[78][..], 5),
    ] {
        let mut h = Harness::new(initial);
        h.settle();
        assert_eq!(h.settings.pins(), loaded);
        // The usual choice is only shown: nothing is stored for the person.
        assert_eq!(h.store.borrow().requests, [READ]);
        h.toggle_theme();
        assert_eq!(h.settings.pins(), edited);
        h.settle();
        {
            let store = h.store.borrow();
            assert_eq!(store.requests, [READ, BEGIN, PART, COMMIT]);
            assert_eq!(store.value, [b"PIN1", edited].concat());
            assert_eq!(store.revision, revision);
        }
        h.store.borrow_mut().binding = None;
        h.turn();
        assert_eq!(h.settings.pins(), DEFAULTS);
    }
}

#[test]
fn a_person_who_removed_every_pin_does_not_get_the_usual_ones_back() {
    let mut h = Harness::new(b"PIN1M");
    h.settle();
    h.toggle_theme();
    h.settle();
    assert_eq!(h.store.borrow().value, b"PIN1");
    h.store.borrow_mut().binding = None;
    h.turn();
    h.store.borrow_mut().binding = Some(binding(1));
    h.settle();
    assert_eq!(h.settings.pin_state, crate::settings::PinState::Ready);
    assert!(h.settings.pins().is_empty());
}

#[test]
fn replacing_the_binding_abandons_a_pending_save_before_loading_the_next_user() {
    let mut h = Harness::new(b"PIN1N");
    h.settle();
    h.toggle_theme();
    for _ in 0..4 {
        h.turn();
        if h.store.borrow().requests.contains(&BEGIN) {
            break;
        }
    }
    {
        let mut store = h.store.borrow_mut();
        assert_eq!(store.requests, [READ, BEGIN]);
        store.binding = Some(binding(2));
        store.value = b"PIN1O".to_vec();
        store.revision = 8;
        store.reply = None;
    }
    h.turn();
    assert!(h.settings.pins().is_empty());
    h.settle();
    assert_eq!(h.settings.pins(), &[79]);
    assert_eq!(h.store.borrow().requests, [READ, BEGIN, READ]);
}

#[test]
fn unsupported_duplicate_and_power_actions_are_never_rewritten_as_defaults() {
    for value in [
        b"PIN2M".as_slice(),
        b"PIN1MM",
        b"PIN1S",
        b"PIN1\xff",
        b"PIN1M\xff",
    ] {
        let mut h = Harness::new(value);
        h.settle();
        assert!(h.settings.pins().is_empty());
        assert_eq!(h.settings.pin_state, crate::settings::PinState::Failed);
        assert_eq!(h.store.borrow().requests, [READ]);
        // The only available action is an explicit reload. A following pin
        // press before the read completes must not start a write.
        h.toggle_theme();
        h.settle();
        let store = h.store.borrow();
        assert_eq!(store.requests, [READ, READ]);
        assert_eq!(store.value, value);
    }
}

#[test]
fn an_uncertain_commit_is_read_back_only_after_explicit_reload() {
    let mut h = Harness::new(b"");
    h.settle();
    h.store.borrow_mut().lose_ack = true;
    h.toggle_theme();
    h.settle();
    assert_eq!(h.settings.pin_state, crate::settings::PinState::Failed);
    assert_eq!(h.store.borrow().requests, [READ, BEGIN, PART, COMMIT]);
    assert!(h.settings.pins().is_empty());
    h.settings.quick_action(Target::EditPins);
    h.settle();
    assert_eq!(h.store.borrow().requests, [READ, BEGIN, PART, COMMIT, READ]);
    assert_eq!(h.settings.pins(), [79, 78, 91]);
    assert_eq!(h.settings.pin_state, crate::settings::PinState::Ready);
}

#[test]
fn edits_during_a_write_use_the_new_revision_and_never_lose_the_latest_order() {
    let mut h = Harness::new(b"");
    h.settle();
    h.toggle_theme();
    h.turn();
    h.settings.quick_action(Target::Pin(1));
    h.settings.quick_action(Target::Pin(0));
    h.settle();
    let store = h.store.borrow();
    assert_eq!(store.value, [&b"PIN1"[..], &[79, 91, 77]].concat());
    assert_eq!(store.revision, 2);
    assert_eq!(
        store.requests,
        [READ, BEGIN, PART, COMMIT, BEGIN, PART, COMMIT]
    );
}

#[test]
fn guest_and_locked_shell_do_not_query_a_personal_binding() {
    let mut shell = crate::shell::Shell::new(false);
    let mut h = Harness::new(b"PIN1M");
    for _ in 0..2 {
        for _ in 0..8 {
            assert!(!shell.update_personal_pins(&mut h.pins, Some(binding(1))));
        }
        assert_eq!(shell.settings().pins(), DEFAULTS);
        assert!(h.store.borrow().requests.is_empty());
        shell.lock();
    }
}
