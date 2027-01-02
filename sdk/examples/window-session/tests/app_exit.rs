//! Pure policy regressions used by the real native init for apps that end on
//! their own. They do not replace the native app-exit run.
use nieuw_os_input_core::{
    wire::{Operation, Request},
    CancelReason, Event,
};
use nieuw_os_sdk_runtime::process::ProcessStatus;
use nieuw_os_window_session::app_exit::{
    close_request, compositor_stop_complete, kind, next_stop, CloseRequests, Refusal, Stop,
    APP_CLOSE_REQUEST, STOP_REFUSED,
};
use nieuw_os_window_session::{apps::MAX_APPS, boot::CONTROL, input::Queue};

#[test]
fn close_requests_require_current_compositor_exact_shape_and_active_phase() {
    for apps in 2..=MAX_APPS {
        for slot in 0..apps {
            let payload = [APP_CLOSE_REQUEST, slot as u8];
            assert_eq!(
                close_request(Some(apps), CONTROL, &payload, apps, true),
                Some(slot)
            );
            for sender in (0..apps + 3).map(Some).chain([None]) {
                if sender != Some(apps) {
                    assert_eq!(close_request(sender, CONTROL, &payload, apps, true), None);
                }
            }
            assert_eq!(
                close_request(Some(apps), CONTROL + 1, &payload, apps, true),
                None
            );
            assert_eq!(
                close_request(Some(apps), CONTROL, &payload, apps, false),
                None
            );
        }
        for payload in [
            &[][..],
            &[APP_CLOSE_REQUEST],
            &[APP_CLOSE_REQUEST, apps as u8],
            &[APP_CLOSE_REQUEST, 0, 0],
            &[11, 0],
            &[5, 0],
        ] {
            assert_eq!(
                close_request(Some(apps), CONTROL, payload, apps, true),
                None
            );
        }
    }
}

fn request(op: Operation, id: u64, sequence: u64) -> [u8; nieuw_os_input_core::wire::SIZE] {
    Request {
        operation: op,
        id,
        epoch: 7,
        arg0: sequence,
        arg1: 0,
    }
    .encode()
}
fn sequence(reply: &[u8]) -> u64 {
    u64::from_le_bytes(reply[48..56].try_into().unwrap())
}

#[test]
fn close_waits_for_actual_input_ack_and_for_its_reply_to_leave_the_compositor() {
    let mut queue = Queue::new(42, 1, 7).unwrap();
    queue.push(Event::Cancel(CancelReason::Resync)).unwrap();
    let mut closing = CloseRequests::default();
    closing.request(0).unwrap();
    assert!(!closing.take_ready(0, &queue, false, true));
    let offer = queue.handle(42, &request(Operation::Peek, 1, 0)).unwrap();
    assert!(!closing.take_ready(0, &queue, false, true));
    let reply = queue
        .handle(42, &request(Operation::Ack, 2, sequence(&offer)))
        .unwrap();
    assert_eq!(u64::from_le_bytes(reply[24..32].try_into().unwrap()), 0);
    assert!(!closing.take_ready(0, &queue, true, true));
    assert!(closing.has_pending());
    assert!(closing.take_ready(0, &queue, false, true));
    assert!(!closing.has_pending());
    assert!(!closing.take_ready(0, &queue, false, true));
}

#[test]
fn superseded_offer_does_not_open_close_barrier_and_ended_apps_clear_requests() {
    let mut queue = Queue::new(42, 1, 7).unwrap();
    queue.push(Event::Cancel(CancelReason::Resync)).unwrap();
    let old = queue.handle(42, &request(Operation::Peek, 1, 0)).unwrap();
    let mut closing = CloseRequests::default();
    closing.request(0).unwrap();
    queue.cancel(CancelReason::FocusLost).unwrap();
    queue
        .handle(42, &request(Operation::Ack, 2, sequence(&old)))
        .unwrap();
    assert!(!closing.take_ready(0, &queue, false, true));
    assert!(!closing.take_ready(0, &queue, false, false));
    assert!(!closing.has_pending());
    assert!(closing.request(MAX_APPS).is_err());
}

#[test]
fn only_exit_code_zero_is_a_clean_end() {
    assert_eq!(kind(ProcessStatus::Running), None);
    assert_eq!(kind(ProcessStatus::Exited(0)), Some(0));
    assert_eq!(kind(ProcessStatus::Exited(1)), Some(1));
    assert_eq!(kind(ProcessStatus::Faulted(14)), Some(1));
    assert_eq!(kind(ProcessStatus::Killed), Some(1));
}

#[test]
fn stop_asks_live_apps_in_order_and_skips_ended_ones() {
    // Both live: app 0 first, app 1 only after app 0 is done.
    assert_eq!(next_stop(0, 0, Some(true), 2, 0, 0), Stop::Ask(0));
    assert_eq!(next_stop(0, 1, Some(true), 2, 0, 0), Stop::Wait);
    assert_eq!(next_stop(1, 1, Some(true), 2, 0, 0), Stop::Ask(1));
    assert_eq!(next_stop(1, 3, Some(true), 2, 0, 0), Stop::Wait);
    assert_eq!(next_stop(3, 3, Some(true), 2, 0, 0), Stop::Done);
    // App 0 ended before the stop: app 1 is asked at once.
    assert_eq!(next_stop(1, 0, Some(true), 2, 0, 0), Stop::Ask(1));
    // Both ended: nothing to wait for.
    assert_eq!(next_stop(3, 0, Some(true), 2, 0, 0), Stop::Done);
}

#[test]
fn an_app_that_is_left_behind_does_not_stop_the_others() {
    use nieuw_os_sdk_runtime::app_control::CONTROL_TICKS;
    use nieuw_os_window_session::app_exit::next_app;
    // What init does after a second request: who is late counts as gone.
    let (mut left, mut asked, mut checked, mut order) = (0u8, 0u8, None, Vec::new());
    loop {
        match next_stop(left, asked, checked, 3, 1 << 2, 0) {
            Stop::Check => checked = Some(false),
            Stop::Ask(i) => asked |= 1 << i,
            Stop::Done => break,
            _ => {
                let late = next_stop(left, asked, checked, 3, 1 << 2, CONTROL_TICKS);
                assert_eq!(late, Stop::Refuse);
                let i = next_app(left, checked, 3, 1 << 2).unwrap();
                left |= 1 << i;
                order.push(i);
            }
        }
    }
    // Files did not even answer the first question.
    assert_eq!((order, asked), (vec![0, 2, 1], 0b110));
}

#[test]
fn an_app_with_a_document_is_asked_before_files() {
    // Sheets, place 3, refuses while Files still runs.
    assert_eq!(next_stop(0, 0, Some(true), 5, 1 << 3, 0), Stop::Ask(3));
    assert_eq!(next_stop(0, 1 << 3, Some(true), 5, 1 << 3, 0), Stop::Wait);
    // It ended: Files is next, and then the others in order.
    assert_eq!(
        next_stop(1 << 3, 1 << 3, Some(true), 5, 1 << 3, 0),
        Stop::Ask(0)
    );
    assert_eq!(
        next_stop(0b1001, 0b1001, Some(true), 5, 1 << 3, 0),
        Stop::Ask(1)
    );
    assert_eq!(
        next_stop(0b11111, 0b11111, Some(true), 5, 1 << 3, 0),
        Stop::Done
    );
}

#[test]
fn no_app_ends_before_files_has_nothing_to_ask() {
    let sheets = 1 << 3;
    assert_eq!(next_stop(0, 0, None, 5, sheets, 900), Stop::Check);
    assert_eq!(next_stop(0, 0, Some(false), 5, sheets, 199), Stop::Wait);
    assert_eq!(next_stop(0, 0, Some(false), 5, sheets, 200), Stop::Refuse);
    assert_eq!(next_stop(0, 0, Some(true), 5, sheets, 900), Stop::Ask(3));
    // Without Files nobody can be asked, also when it ended meanwhile.
    assert_eq!(next_stop(1, 0, None, 5, sheets, 900), Stop::Ask(3));
    assert_eq!(next_stop(1, 0, Some(false), 5, sheets, 900), Stop::Ask(3));
}

#[test]
fn a_silent_or_late_exit_cannot_complete_an_expired_stop() {
    assert_eq!(next_stop(0, 1, Some(true), 2, 0, 199), Stop::Wait);
    assert_eq!(next_stop(0, 1, Some(true), 2, 0, 200), Stop::Refuse);
    assert_eq!(next_stop(1, 1, Some(true), 2, 0, 200), Stop::Refuse);
    assert_eq!(next_stop(3, 3, Some(true), 2, 0, 201), Stop::Refuse);
    assert_eq!(next_stop(1, 0, Some(true), 2, 0, 0), Stop::Ask(1));
    assert_eq!(next_stop(3, 2, Some(true), 2, 0, 199), Stop::Done);
}

#[test]
fn final_stop_must_reach_the_compositor_or_observe_its_end() {
    use nieuw_os_sdk_runtime::Error;
    assert_eq!(
        compositor_stop_complete(true, || panic!("delivery is sufficient")),
        Ok(true)
    );
    assert_eq!(
        compositor_stop_complete(false, || Ok(ProcessStatus::Running)),
        Ok(false)
    );
    assert_eq!(
        compositor_stop_complete(false, || Err(Error::InvalidReturn)),
        Err(Error::InvalidReturn)
    );
    for state in [
        ProcessStatus::Exited(0),
        ProcessStatus::Exited(2),
        ProcessStatus::Faulted(14),
        ProcessStatus::Killed,
    ] {
        assert_eq!(compositor_stop_complete(false, || Ok(state)), Ok(true));
    }
}

#[test]
fn keyring_lock_waits_for_elapsed_time_instead_of_counting_yields() {
    use nieuw_os_sdk_runtime::Error;
    use nieuw_os_window_session::app_exit::lock_for_shutdown;
    let mut calls = 0;
    let result = lock_for_shutdown(
        || {
            calls += 1;
            if calls <= 1200 {
                Err(Error::Kernel(-8))
            } else {
                Ok(())
            }
        },
        || Ok(42),
        || Ok(()),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(calls, 1201);
}

#[test]
fn keyring_lock_does_not_retry_late_or_after_a_terminal_error() {
    use nieuw_os_sdk_runtime::Error;
    use nieuw_os_window_session::app_exit::lock_for_shutdown;
    let busy = Error::Kernel(-8);
    for last in [201, 202, 0] {
        let mut ticks = [1, last].into_iter();
        let mut calls = 0;
        let result = lock_for_shutdown(
            || {
                calls += 1;
                Err(busy)
            },
            || Ok(ticks.next().unwrap()),
            || Ok(()),
        );
        assert_eq!(result, Err(busy));
        assert_eq!(calls, 1);
    }
    let denied = Error::InvalidRights;
    assert_eq!(
        lock_for_shutdown(|| Err(denied), || Ok(0), || panic!()),
        Err(denied)
    );
    assert_eq!(
        lock_for_shutdown(|| Err(busy), || Ok(0), || Err(denied)),
        Err(denied)
    );
    assert_eq!(
        lock_for_shutdown(|| panic!(), || Err(denied), || panic!()),
        Err(denied)
    );
}

#[test]
fn session_action_waits_for_the_last_letter_before_focus_cancellation() {
    use nieuw_os_window_session::app_exit::Delivery;
    use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};
    let mut queue = Queue::new(42, 1, 7).unwrap();
    queue
        .push(Event::Key(KeyboardEvent {
            key: PhysicalKey::J,
            modifiers: Default::default(),
            action: KeyAction::Press,
        }))
        .unwrap();
    let mut closing = CloseRequests::default();
    assert_eq!(
        closing.before_session_action(10, &queue, false),
        Delivery::Wait
    );
    let offer = queue.handle(42, &request(Operation::Peek, 1, 0)).unwrap();
    assert_eq!(
        closing.before_session_action(11, &queue, false),
        Delivery::Wait
    );
    queue
        .handle(42, &request(Operation::Ack, 2, sequence(&offer)))
        .unwrap();
    assert_eq!(
        closing.before_session_action(12, &queue, true),
        Delivery::Wait
    );
    assert_eq!(
        closing.before_session_action(13, &queue, false),
        Delivery::Deliver
    );
    queue.cancel(CancelReason::FocusLost).unwrap();
    // A non-polling client cannot arm a delayed stop or strand the next offer.
    assert_eq!(
        closing.before_session_action(500, &queue, false),
        Delivery::Wait
    );
    assert_eq!(
        closing.before_session_action(520, &queue, false),
        Delivery::Refuse
    );
    // The notice about it stays until the app took its input.
    assert!(closing.app_is_busy(&queue, false) && closing.app_is_busy(&queue, false));
    queue.retire();
    assert!(!closing.app_is_busy(&queue, false));
    assert_eq!(
        closing.before_session_action(521, &queue, false),
        Delivery::Deliver
    );
}

#[test]
fn an_old_answer_to_a_stop_never_reaches_a_later_one() {
    let sent = |refusal: &mut Refusal, room: bool| {
        let mut message = Vec::new();
        let nothing_waits = refusal.send(|bytes| {
            message.extend_from_slice(bytes);
            room
        });
        assert_eq!(nothing_waits, room || message.is_empty());
        message
    };
    let mut refusal = Refusal::default();
    assert!(sent(&mut refusal, true).is_empty());
    refusal.waits();
    assert_eq!(sent(&mut refusal, false), [STOP_REFUSED, 2]);
    assert_eq!(sent(&mut refusal, true), [STOP_REFUSED, 2]);
    assert!(sent(&mut refusal, true).is_empty());
    // Files asks about unsaved text. The queue is full, so the answer stays owed.
    assert_eq!(next_stop(0, 0, Some(true), 2, 0, 0), Stop::Ask(0));
    refusal.declined();
    assert_eq!(sent(&mut refusal, false), [STOP_REFUSED, 1]);
    // The person asks again and now both apps end.
    refusal.clear();
    assert!(sent(&mut refusal, true).is_empty());
    assert_eq!(next_stop(0, 0, Some(true), 2, 0, 0), Stop::Ask(0));
    assert_eq!(next_stop(1, 1, Some(true), 2, 0, 0), Stop::Ask(1));
    assert_eq!(next_stop(3, 3, Some(true), 2, 0, 0), Stop::Done);
    assert!(sent(&mut refusal, true).is_empty());
    // An answer goes once, and the last one counts.
    refusal.declined();
    refusal.timed_out();
    assert_eq!(sent(&mut refusal, true), [STOP_REFUSED]);
    assert!(sent(&mut refusal, true).is_empty());
}

#[test]
fn a_delayed_app_ignores_only_the_stop_that_init_refused() {
    use nieuw_os_sdk_runtime::app_control::{self as stop, stop_request, CONTROL_TICKS};

    let sent = 0x0102_0304_0506_0708;
    let request = stop_request(sent);
    assert_eq!(request, [5, 8, 7, 6, 5, 4, 3, 2, 1]);
    let first = stop::sent(&request[1..]).unwrap();
    let now = sent + CONTROL_TICKS;
    assert_eq!(next_stop(0, 1, Some(true), 1, 0, now - first), Stop::Refuse);
    assert!(!stop::current(first, now));
    assert!(stop::current(first, now - 1));
    let retry = stop_request(now - 1);
    assert!(stop::current(stop::sent(&retry[1..]).unwrap(), now));
    assert!(!stop::current(first, first - 1));
    for len in 0..8 {
        assert_eq!(stop::sent(&request[1..1 + len]), None);
    }
    assert_eq!(stop::sent(&request), None);
}
