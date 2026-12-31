//! Real Queue offer/ACK contracts, not fabricated clipboard action grants.
//! These host tests do not replace native input, focus or crash acceptance.
use nieuw_os_input_client::clipboard::{
    Header, Operation, Reply, Request, Status, MAX_PAYLOAD, MAX_TEXT,
};
use nieuw_os_input_core::{wire, CancelReason, Event};
use nieuw_os_window_session::{
    clipboard::{clear_gesture, copy_gesture, Broker, ClearAction, ClearChord},
    input::{Queue, CAPACITY},
    scene::{Damage, Scene},
    shell::Page,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const PIDS: [u64; 2] = [42, 43];
const EPOCH: u64 = 17;
fn queues() -> [Queue; 2] {
    core::array::from_fn(|i| Queue::new(PIDS[i], i as u64 + 1, EPOCH).unwrap())
}
fn key(physical: PhysicalKey) -> KeyboardEvent {
    KeyboardEvent {
        key: physical,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..KeyboardModifiers::default()
        },
    }
}
fn input(
    queue: &mut Queue,
    index: usize,
    operation: wire::Operation,
    id: u64,
    arg0: u64,
) -> [u8; wire::SIZE] {
    queue
        .handle(
            PIDS[index],
            &wire::Request {
                operation,
                id,
                epoch: EPOCH,
                arg0,
                arg1: 0,
            }
            .encode(),
        )
        .unwrap()
}
fn offer(
    queue: &mut Queue,
    index: usize,
    key: KeyboardEvent,
    operation: Operation,
    id: u64,
) -> Header {
    queue.push(Event::Key(key)).unwrap();
    let bytes = input(queue, index, wire::Operation::Peek, id, 0);
    Header {
        operation,
        request: id + 1,
        epoch: EPOCH,
        sequence: u64::from_le_bytes(bytes[48..56].try_into().unwrap()),
        generation: u64::from_le_bytes(bytes[56..64].try_into().unwrap()),
    }
}
fn ack(queue: &mut Queue, index: usize, header: Header) {
    input(
        queue,
        index,
        wire::Operation::Ack,
        header.request + 1,
        header.sequence,
    );
}
fn copy(broker: &mut Broker, queues: &mut [Queue; 2], text: &str) {
    broker.clear(queues).unwrap();
    let header = offer(&mut queues[0], 0, key(PhysicalKey::C), Operation::Copy, 1);
    let pending = broker.accept(0, 0, PIDS[0], &queues[0], Request { header, text });
    assert_eq!(broker.reply(&pending, 0, &queues[0]).status, Status::Ok);
    ack(&mut queues[0], 0, header);
}
fn status(
    broker: &mut Broker,
    queue: &Queue,
    index: usize,
    focused: usize,
    sender: u64,
    header: Header,
) -> Status {
    let request = Request {
        header,
        text: if header.operation == Operation::Copy {
            "wrong"
        } else {
            ""
        },
    };
    let pending = broker.accept(index, focused, sender, queue, request);
    broker.reply(&pending, focused, queue).status
}

#[test]
fn cross_app_copy_paste_requires_two_real_gestures_and_one_use_per_offer() {
    let mut queues = queues();
    let mut broker = Broker::new();
    copy(&mut broker, &mut queues, "2+3");
    queues[0].cancel(CancelReason::FocusLost).unwrap();
    broker.revoke(&queues).unwrap();
    let header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
    let pending = broker.accept(1, 1, PIDS[1], &queues[1], Request { header, text: "" });
    let response = broker.reply(&pending, 1, &queues[1]);
    let mut bytes = [0; MAX_PAYLOAD];
    let length = response.encode(&mut bytes).unwrap();
    let decoded = Reply::decode(&bytes[..length]).unwrap();
    assert_eq!(decoded.header, header);
    assert_eq!(decoded.status, Status::Ok);
    assert_eq!(decoded.text, "2+3");
    assert_eq!(
        status(
            &mut broker,
            &queues[1],
            1,
            1,
            PIDS[1],
            Header {
                request: header.request + 1,
                ..header
            }
        ),
        Status::Used
    );
    ack(&mut queues[1], 1, header);
    assert_eq!(broker.reply(&pending, 1, &queues[1]).status, Status::Denied);
    assert!(broker.reply(&pending, 1, &queues[1]).text.is_empty());
}

#[test]
fn pointer_leave_never_authorizes_clipboard_or_changes_focus_generation() {
    let mut queues = queues();
    let generation = queues[0].generation();
    queues[0].push(Event::PointerLeave).unwrap();
    let bytes = input(&mut queues[0], 0, wire::Operation::Peek, 1, 0);
    assert_eq!(bytes[40], 4);
    assert!(bytes[41..48].iter().chain(&bytes[64..]).all(|b| *b == 0));
    for operation in [Operation::Copy, Operation::Paste] {
        let header = Header {
            operation,
            request: 2,
            epoch: EPOCH,
            sequence: 1,
            generation,
        };
        assert!(!queues[0].authorizes_clipboard(PIDS[0], header));
        assert!(!queues[0].authorizes_clipboard(PIDS[1], header));
    }
    assert_eq!(queues[0].generation(), generation);
    input(&mut queues[0], 0, wire::Operation::Ack, 2, 1);
    assert!(!queues[0].has_pending());
}

#[test]
fn sender_focus_role_epoch_sequence_generation_and_offered_state_are_authority() {
    for wrong in 0..10 {
        let mut queues = queues();
        let mut broker = Broker::new();
        copy(&mut broker, &mut queues, "private-selection");
        let mut header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
        let mut sender = PIDS[1];
        let mut focused = 1;
        let mut index = 1;
        match wrong {
            0 => sender = PIDS[0],
            1 => focused = 0,
            2 => index = 2,
            3 => header.epoch += 1,
            4 => header.sequence += 1,
            5 => header.generation += 1,
            6 => header.operation = Operation::Copy,
            7 => ack(&mut queues[1], 1, header),
            8 => queues[1].retire(),
            9 => header.request = 0,
            _ => unreachable!(),
        }
        assert_eq!(
            status(&mut broker, &queues[1], index, focused, sender, header),
            Status::Denied
        );
    }
    let mut queues = queues();
    let mut broker = Broker::new();
    queues[0].push(Event::Key(key(PhysicalKey::V))).unwrap();
    let header = Header {
        operation: Operation::Paste,
        request: 1,
        epoch: EPOCH,
        sequence: 1,
        generation: 1,
    };
    assert_eq!(
        status(&mut broker, &queues[0], 0, 0, PIDS[0], header),
        Status::Denied
    );
}

#[test]
fn noncanonical_paste_body_cannot_release_data_or_reuse_the_claimed_gesture() {
    let mut queues = queues();
    let mut broker = Broker::new();
    copy(&mut broker, &mut queues, "private-selection");
    let header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
    let pending = broker.accept(
        1,
        1,
        PIDS[1],
        &queues[1],
        Request {
            header,
            text: "untrusted",
        },
    );
    let reply = broker.reply(&pending, 1, &queues[1]);
    assert_eq!(reply.status, Status::InvalidText);
    assert!(reply.text.is_empty());
    assert_eq!(
        status(&mut broker, &queues[1], 1, 1, PIDS[1], header),
        Status::Used
    );
}

#[test]
fn only_a_real_cut_press_can_issue_one_copy_and_never_a_paste() {
    let mut broker = Broker::new();
    for variant in 0..7 {
        let mut queues = queues();
        let mut event = key(PhysicalKey::X);
        match variant {
            0 => event.action = KeyAction::Repeat,
            1 => event.action = KeyAction::Release,
            2 => event.modifiers.left_control = false,
            3 => event.modifiers.left_shift = true,
            4 => event.modifiers.left_alt = true,
            5 => event.modifiers.left_super = true,
            _ => {}
        }
        assert_eq!(copy_gesture(event), variant == 6);
        let header = offer(&mut queues[0], 0, event, Operation::Copy, 1);
        let paste = Header {
            operation: Operation::Paste,
            ..header
        };
        assert_eq!(
            status(&mut broker, &queues[0], 0, 0, PIDS[0], paste),
            Status::Denied
        );
        let result = status(&mut broker, &queues[0], 0, 0, PIDS[0], header);
        if variant == 6 {
            assert_eq!(result, Status::Ok);
            assert_eq!(
                status(&mut broker, &queues[0], 0, 0, PIDS[0], header),
                Status::Used
            );
        } else {
            assert_eq!(result, Status::Denied);
        }
    }
}

#[test]
fn action_labels_repeat_release_shift_alt_and_super_cannot_create_a_clipboard_grant() {
    for variant in 0..7 {
        let mut queues = queues();
        let mut broker = Broker::new();
        let mut event = key(PhysicalKey::V);
        match variant {
            0 => event.action = KeyAction::Repeat,
            1 => event.action = KeyAction::Release,
            2 => event.modifiers.left_control = false,
            3 => event.modifiers.left_shift = true,
            4 => event.modifiers.left_alt = true,
            5 => event.modifiers.left_super = true,
            6 => event.key = PhysicalKey::C,
            _ => unreachable!(),
        }
        let header = offer(&mut queues[0], 0, event, Operation::Paste, 1);
        assert_eq!(
            status(&mut broker, &queues[0], 0, 0, PIDS[0], header),
            Status::Denied
        );
    }
    assert!(copy_gesture(key(PhysicalKey::C)));
    assert!(!copy_gesture(key(PhysicalKey::V)));
    let mut clear = key(PhysicalKey::Delete);
    assert!(!clear_gesture(clear));
    clear.modifiers.left_shift = true;
    assert!(clear_gesture(clear));
    let mut chord = ClearChord::default();
    assert_eq!(chord.key(clear), ClearAction::Clear);
    clear.action = KeyAction::Repeat;
    assert!(!clear_gesture(clear));
    assert_eq!(chord.key(clear), ClearAction::Consumed);
    clear.action = KeyAction::Release;
    assert!(!clear_gesture(clear));
    assert_eq!(chord.key(clear), ClearAction::Consumed);
}

#[test]
fn consumed_clear_delete_never_turns_into_app_delete_after_modifiers_are_released() {
    let mut chord = ClearChord::default();
    let mut delete = key(PhysicalKey::Delete);
    delete.modifiers.left_shift = true;
    assert_eq!(chord.key(delete), ClearAction::Clear);
    for modifier in [PhysicalKey::LeftControl, PhysicalKey::LeftShift] {
        let event = KeyboardEvent {
            key: modifier,
            action: KeyAction::Release,
            modifiers: KeyboardModifiers::default(),
        };
        assert_eq!(chord.key(event), ClearAction::Pass);
    }
    delete.modifiers = KeyboardModifiers::default();
    delete.action = KeyAction::Repeat;
    assert_eq!(chord.key(delete), ClearAction::Consumed);
    // Focus changes and source cancellation leave the chord instance in place.
    assert_eq!(chord.key(delete), ClearAction::Consumed);
    delete.action = KeyAction::Release;
    assert_eq!(chord.key(delete), ClearAction::Consumed);
    delete.action = KeyAction::Press;
    assert_eq!(chord.key(delete), ClearAction::Pass);
}

#[test]
fn every_delayed_paste_retry_revalidates_without_retaining_plaintext() {
    for cancellation in 0..6 {
        let mut queues = queues();
        let mut broker = Broker::new();
        copy(&mut broker, &mut queues, "private-selection");
        let header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
        let pending = broker.accept(1, 1, PIDS[1], &queues[1], Request { header, text: "" });
        let before = broker.reply(&pending, 1, &queues[1]).outgoing().unwrap();
        assert_eq!(&before.as_bytes()[128..145], b"private-selection");
        assert!(!format!("{pending:?}").contains("private-selection"));
        drop(before); // an EAGAIN attempt retains only `pending`, never this body.
        let mut focused = 1;
        match cancellation {
            0 => focused = 0,
            1 => queues[1].cancel(CancelReason::FocusLost).unwrap(),
            2 => queues[1].cancel(CancelReason::SourceLost).unwrap(),
            3 => {
                for _ in 0..=CAPACITY {
                    queues[1]
                        .push(Event::Key(key(PhysicalKey::Digit2)))
                        .unwrap();
                }
            }
            4 => broker.clear(&queues).unwrap(),
            // The key itself still reaches the app, without its right.
            5 => queues[1].leave(CancelReason::FocusLost).unwrap(),
            _ => unreachable!(),
        }
        let reply = broker.reply(&pending, focused, &queues[1]);
        assert_eq!(reply.status, Status::Denied);
        assert!(reply.text.is_empty());
        let retry = reply.outgoing().unwrap();
        assert!(retry.as_bytes()[128..].iter().all(|b| *b == 0));
    }
}

#[test]
fn explicit_clear_revokes_already_queued_gestures_but_new_paste_observes_empty() {
    let mut queues = queues();
    let mut broker = Broker::new();
    copy(&mut broker, &mut queues, "5");
    let old = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
    broker.clear(&queues).unwrap();
    assert_eq!(
        status(&mut broker, &queues[1], 1, 1, PIDS[1], old),
        Status::Used
    );
    ack(&mut queues[1], 1, old);
    let new = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 4);
    assert_eq!(
        status(&mut broker, &queues[1], 1, 1, PIDS[1], new),
        Status::Empty
    );
}

#[test]
fn oversized_or_malformed_new_copy_never_silently_pastes_the_previous_item() {
    for malformed in [false, true] {
        let mut queues = queues();
        let mut broker = Broker::new();
        copy(&mut broker, &mut queues, "old private item");
        broker.clear(&queues).unwrap(); // actual next Ctrl+C, before app inspects bytes.
        let header = offer(&mut queues[0], 0, key(PhysicalKey::C), Operation::Copy, 4);
        if malformed {
            let request = Request {
                header,
                text: "new",
            };
            let mut bytes = [0; MAX_PAYLOAD];
            let length = request.encode(&mut bytes).unwrap();
            bytes[64] = 0xff;
            assert!(Request::decode(&bytes[..length]).is_err());
        } else {
            let oversized = "é".repeat(MAX_TEXT / 2 + 1);
            let pending = broker.accept(
                0,
                0,
                PIDS[0],
                &queues[0],
                Request {
                    header,
                    text: &oversized,
                },
            );
            assert_eq!(
                broker.reply(&pending, 0, &queues[0]).status,
                Status::TooLong
            );
        }
        ack(&mut queues[0], 0, header);
        let paste = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
        assert_eq!(
            status(&mut broker, &queues[1], 1, 1, PIDS[1], paste),
            Status::Empty
        );
    }
}

#[test]
fn exact_utf8_boundary_is_preserved_and_a_fresh_compositor_has_no_history() {
    let text = "é".repeat(MAX_TEXT / 2);
    let mut queues = queues();
    let mut broker = Broker::new();
    copy(&mut broker, &mut queues, &text);
    let header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
    let pending = broker.accept(1, 1, PIDS[1], &queues[1], Request { header, text: "" });
    assert_eq!(broker.reply(&pending, 1, &queues[1]).text, text);
    let mut fresh = Broker::new();
    let pending = fresh.accept(1, 1, PIDS[1], &queues[1], Request { header, text: "" });
    assert_eq!(fresh.reply(&pending, 1, &queues[1]).status, Status::Empty);
}

#[test]
fn leaf_retirement_revokes_its_offered_gesture_without_revoking_the_peer() {
    let mut queues = queues();
    let dead = offer(&mut queues[0], 0, key(PhysicalKey::C), Operation::Copy, 1);
    let peer = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
    assert!(queues[0].authorizes_clipboard(PIDS[0], dead));
    assert!(queues[1].authorizes_clipboard(PIDS[1], peer));
    queues[0].retire();
    queues[0].retire();
    assert!(!queues[0].has_pending());
    assert!(!queues[0].authorizes_clipboard(PIDS[0], dead));
    assert!(queues[1].authorizes_clipboard(PIDS[1], peer));
    assert!(queues[1].has_pending());
}

#[test]
fn last_active_app_has_its_own_one_use_offer_and_revocation_watermark() {
    let mut broker = Broker::new();
    let mut initial = queues();
    copy(&mut broker, &mut initial, "2+3");
    let mut leaf = Queue::new(77, 8, EPOCH).unwrap();
    leaf.push(Event::Key(key(PhysicalKey::V))).unwrap();
    let bytes = leaf
        .handle(
            77,
            &wire::Request {
                operation: wire::Operation::Peek,
                id: 1,
                epoch: EPOCH,
                arg0: 0,
                arg1: 0,
            }
            .encode(),
        )
        .unwrap();
    let header = Header {
        operation: Operation::Paste,
        request: 2,
        epoch: EPOCH,
        sequence: u64::from_le_bytes(bytes[48..56].try_into().unwrap()),
        generation: u64::from_le_bytes(bytes[56..64].try_into().unwrap()),
    };
    for (index, focus, pid) in [(7, 0, 77), (7, 7, 42), (8, 8, 77)] {
        let pending = broker.accept(index, focus, pid, &leaf, Request { header, text: "" });
        assert_eq!(broker.reply(&pending, focus, &leaf).status, Status::Denied);
    }
    let pending = broker.accept(7, 7, 77, &leaf, Request { header, text: "" });
    let reply = broker.reply(&pending, 7, &leaf);
    assert_eq!(reply.status, Status::Ok);
    assert_eq!(reply.text, "2+3");
    let duplicate = broker.accept(7, 7, 77, &leaf, Request { header, text: "" });
    assert_eq!(broker.reply(&duplicate, 7, &leaf).status, Status::Used);
    leaf.cancel(CancelReason::FocusLost).unwrap();
    assert_eq!(broker.reply(&pending, 7, &leaf).status, Status::Denied);
    let oversized: [Queue; 9] =
        core::array::from_fn(|i| Queue::new(100 + i as u64, i as u64 + 1, EPOCH).unwrap());
    assert!(broker.revoke(&oversized).is_err());
}

#[test]
fn copied_text_outlasts_every_cover_but_a_sign_in_page() {
    for page in [
        Page::Search,
        Page::Launcher,
        Page::Settings,
        Page::Session,
        Page::Lock,
        Page::Users,
        Page::Auth,
        Page::Unlocking,
    ] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut queues = queues();
        let mut broker = Broker::new();
        copy(&mut broker, &mut queues, "2+3");
        // An offer from before the cover pastes nothing after it.
        let old = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, 1);
        for page in [page, Page::Desktop] {
            scene.shell.open(page);
            scene
                .revoke_cover_input(
                    &mut damage,
                    [&mut None, &mut None],
                    &mut queues,
                    &mut broker,
                )
                .unwrap();
        }
        let (queue, sender) = (&queues[1], PIDS[1]);
        assert_ne!(status(&mut broker, queue, 1, 1, sender, old), Status::Ok);
        ack(&mut queues[1], 1, old);
        // The app reads first that it lost the focus.
        let mut id = 4;
        while queues[1].has_pending() {
            let seen = input(&mut queues[1], 1, wire::Operation::Peek, id, 0);
            let sequence = u64::from_le_bytes(seen[48..56].try_into().unwrap());
            input(&mut queues[1], 1, wire::Operation::Ack, id + 1, sequence);
            id += 2;
        }
        let header = offer(&mut queues[1], 1, key(PhysicalKey::V), Operation::Paste, id);
        let pending = broker.accept(1, 1, sender, &queues[1], Request { header, text: "" });
        let reply = broker.reply(&pending, 1, &queues[1]);
        let signs_in = matches!(
            page,
            Page::Lock | Page::Users | Page::Auth | Page::Unlocking
        );
        assert_eq!(reply.text, if signs_in { "" } else { "2+3" }, "{page:?}");
    }
}

/// The kinds of event that app 1 still gets. `id` is the first free request.
fn drain(queue: &mut Queue, mut id: u64) -> Vec<u8> {
    let mut taken = Vec::new();
    while queue.has_pending() {
        let seen = input(queue, 1, wire::Operation::Peek, id, 0);
        taken.push(seen[40]);
        let sequence = u64::from_le_bytes(seen[48..56].try_into().unwrap());
        input(queue, 1, wire::Operation::Ack, id + 1, sequence);
        id += 2;
    }
    taken
}

/// A slow app gets what was typed before Search or the menu opened; a lock drops it.
#[test]
fn text_typed_just_before_a_cover_reaches_the_app_unless_the_screen_locks() {
    for page in [
        Page::Search,
        Page::Launcher,
        Page::Settings,
        Page::Session,
        Page::Lock,
        Page::Users,
        Page::Auth,
        Page::Unlocking,
        Page::Question,
        Page::Installer,
    ] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut queues = queues();
        let mut broker = Broker::new();
        queues[1].push(Event::Key(key(PhysicalKey::N))).unwrap();
        // The page comes, and goes again before the app reads anything.
        for page in [page, Page::Desktop] {
            scene.shell.open(page);
            scene
                .revoke_cover_input(
                    &mut damage,
                    [&mut None, &mut None],
                    &mut queues,
                    &mut broker,
                )
                .unwrap();
        }
        let taken = drain(&mut queues[1], 10);
        let kept = matches!(
            page,
            Page::Search | Page::Launcher | Page::Settings | Page::Session
        );
        // The kinds of event: the key (1) when it is kept, and the end of the input (3).
        let expected: &[u8] = if kept { &[1, 3] } else { &[3] };
        assert_eq!(taken, expected, "{page:?}");
    }
}

/// The disk stays busy, so the stop ends on the Session page, outside the handling of input.
#[test]
fn text_typed_just_before_a_refused_stop_reaches_the_app() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let (mut queues, mut broker) = (queues(), Broker::new());
    let (mut capture, mut hover) = (Some(1), Some(0));
    scene.shell.open(Page::Desktop);
    queues[1].push(Event::Key(key(PhysicalKey::N))).unwrap();
    scene.ask_stop(9, 0);
    for now in [0, 500, 501] {
        let owners = [&mut capture, &mut hover];
        scene
            .revoke_new_cover(&mut damage, owners, &mut queues, &mut broker)
            .unwrap();
        let owners = [&mut capture, &mut hover];
        let due = scene.stop_due(0, now, &mut damage, owners, &mut queues, &mut broker);
        assert_eq!(due, Ok(None));
    }
    assert_eq!(scene.shell.page(), Page::Session);
    assert_eq!((capture, hover), (None, None));
    assert_eq!(drain(&mut queues[1], 10), [1, 3]);
}

/// What waits behind Search does not outlast a lock or a question that follows it.
#[test]
fn text_kept_behind_search_ends_at_every_stricter_page() {
    // None: the lock of a computer that nobody uses.
    for next in [
        Some(Page::Lock),
        Some(Page::Question),
        Some(Page::Capability),
        Some(Page::Installer),
        None,
    ] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut queues = queues();
        let mut broker = Broker::new();
        scene.shell.open(Page::Desktop);
        for page in [Page::Desktop, Page::Search] {
            scene.shell.open(page);
            scene
                .revoke_cover_input(
                    &mut damage,
                    [&mut None, &mut None],
                    &mut queues,
                    &mut broker,
                )
                .unwrap();
            if page == Page::Desktop {
                let _ = drain(&mut queues[1], 10);
                queues[1].push(Event::Key(key(PhysicalKey::N))).unwrap();
            }
        }
        let owners = [&mut None, &mut None];
        if let Some(page) = next {
            scene.shell.open(page);
            scene
                .revoke_new_cover(&mut damage, owners, &mut queues, &mut broker)
                .unwrap();
        } else {
            let mut locked = false;
            for now in [0, u64::MAX / 2] {
                locked = scene
                    .lock_if_idle(
                        now,
                        &mut damage,
                        [&mut None, &mut None],
                        &mut queues,
                        &mut broker,
                    )
                    .unwrap();
            }
            assert!(locked);
        }
        assert_eq!(drain(&mut queues[1], 100), [3], "{next:?}");
    }
}

#[test]
fn first_sign_in_revokes_input_without_announcing_an_empty_clipboard() {
    use nieuw_os_window_session::clipboard::Notice;
    for page in [Page::Users, Page::Unlocking] {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut queues = queues();
        let mut broker = Broker::new();
        scene.shell = nieuw_os_window_session::shell::Shell::new(true);
        scene.shell.open(Page::Welcome);
        assert_eq!(scene.shell.page(), Page::Welcome);
        scene
            .revoke_new_cover(
                &mut damage,
                [&mut None, &mut None],
                &mut queues,
                &mut broker,
            )
            .unwrap();
        let old = offer(&mut queues[0], 0, key(PhysicalKey::C), Operation::Copy, 1);
        queues[1].push(Event::Key(key(PhysicalKey::N))).unwrap();
        scene.shell.open(page);
        scene
            .revoke_new_cover(
                &mut damage,
                [&mut None, &mut None],
                &mut queues,
                &mut broker,
            )
            .unwrap();
        assert_eq!(broker.notice(), Notice::None, "{page:?}");
        assert_eq!(drain(&mut queues[1], 10), [3]);
        assert_eq!(
            status(&mut broker, &queues[0], 0, 0, PIDS[0], old),
            Status::Denied
        );
    }
}

/// Search already covers the apps, so the lock is no new cover for them.
#[test]
fn a_lock_from_another_cover_clears_copied_text() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut queues = queues();
    let mut broker = Broker::new();
    copy(&mut broker, &mut queues, "2+3");
    for (page, cleared) in [(Page::Search, false), (Page::Lock, true)] {
        scene.shell.open(page);
        scene
            .revoke_new_cover(
                &mut damage,
                [&mut None, &mut None],
                &mut queues,
                &mut broker,
            )
            .unwrap();
        assert_eq!(
            broker.notice() == nieuw_os_window_session::clipboard::Notice::Cleared,
            cleared
        );
    }
}

/// An app that was quick to acknowledge got the same cancellation twice (#1724).
#[test]
fn a_cover_cancels_the_input_of_each_app_once() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    let mut queues = queues();
    let mut broker = Broker::new();
    let mut id = 10;
    let mut cancelled = |queues: &mut [Queue]| {
        let mut count = [0; 2];
        for (index, count) in count.iter_mut().enumerate() {
            while queues[index].has_pending() {
                let seen = input(&mut queues[index], index, wire::Operation::Peek, id, 0);
                let sequence = u64::from_le_bytes(seen[48..56].try_into().unwrap());
                input(
                    &mut queues[index],
                    index,
                    wire::Operation::Ack,
                    id + 1,
                    sequence,
                );
                id += 2;
                *count += 1;
            }
        }
        count
    };
    // A turn on the desktop, without a cover.
    scene.shell.open(Page::Desktop);
    scene
        .revoke_new_cover(
            &mut damage,
            [&mut None, &mut None],
            &mut queues,
            &mut broker,
        )
        .unwrap();
    cancelled(&mut queues);
    // The input handler revokes at once; the next turn finds the same cover.
    scene.shell.open(Page::Launcher);
    scene
        .revoke_cover_input(
            &mut damage,
            [&mut None, &mut None],
            &mut queues,
            &mut broker,
        )
        .unwrap();
    assert_eq!(cancelled(&mut queues), [1, 1]);
    // Only a page that no input handler revoked still cancels in its turn.
    for (page, count) in [
        (Page::Launcher, [0, 0]),
        (Page::Desktop, [0, 0]),
        (Page::Search, [1, 1]),
        (Page::Search, [0, 0]),
        (Page::Lock, [1, 1]),
    ] {
        scene.shell.open(page);
        scene
            .revoke_new_cover(
                &mut damage,
                [&mut None, &mut None],
                &mut queues,
                &mut broker,
            )
            .unwrap();
        assert_eq!(cancelled(&mut queues), count, "{page:?}");
    }
}
