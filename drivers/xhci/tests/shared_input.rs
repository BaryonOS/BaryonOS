//! Independent boot interfaces sharing the same input queue.
use nieuw_os_usb_core::boot::{KeyboardState, MouseState};
use nieuw_os_usb_core::boot_session::Changes;
use nieuw_os_xhci_probe::input::{Queue, Record, BUTTON, KEY, MOVE, RELEASE_ALL};

const SHIFT_A: [u8; 8] = [2, 0, 4, 0, 0, 0, 0, 0];

fn drain(queue: &mut Queue) -> Vec<Record> {
    std::iter::from_fn(|| queue.pop()).collect()
}

#[test]
fn shared_keys_and_modifiers_survive_one_keyboard_detaching() {
    let mut queue = Queue::NEW;
    let mut first = KeyboardState::new();
    let mut second = KeyboardState::new();
    queue.change(Changes::Keyboard(first.update(&SHIFT_A).unwrap()), false);
    queue.change(Changes::Keyboard(second.update(&SHIFT_A).unwrap()), false);
    assert_eq!(drain(&mut queue), [[KEY, 0xe1, 1, 0], [KEY, 4, 1, 0]]);
    queue.change(Changes::Keyboard(first.clear()), false);
    assert_eq!(queue.pop(), None);
    queue.change(Changes::Keyboard(second.update(&[0; 8]).unwrap()), false);
    assert_eq!(drain(&mut queue), [[KEY, 4, 0, 0], [KEY, 0xe1, 0, 0]]);
}

#[test]
fn backslash_keeps_the_first_usage_across_loss_and_detach() {
    for (first, other) in [(0x31, 0x32), (0x32, 0x31)] {
        let mut queue = Queue::NEW;
        let mut a = KeyboardState::new();
        let mut b = KeyboardState::new();
        let initial = [0, 0, first, 0, 0, 0, 0, 0];
        let alias = [0, 0, other, 0, 0, 0, 0, 0];
        queue.change(Changes::Keyboard(a.update(&initial).unwrap()), false);
        assert_eq!(drain(&mut queue), [[KEY, first, 1, 0]]);
        queue.lose();
        queue.change(Changes::Keyboard(b.update(&alias).unwrap()), false);
        assert_eq!(drain(&mut queue), [RELEASE_ALL]);
        queue.change(Changes::Keyboard(a.clear()), false);
        assert_eq!(queue.pop(), None);
        queue.change(Changes::Keyboard(b.clear()), false);
        assert_eq!(drain(&mut queue), [[KEY, first, 0, 0]]);

        queue.change(Changes::Keyboard(b.update(&alias).unwrap()), false);
        queue.change(Changes::Keyboard(b.clear()), false);
        assert_eq!(drain(&mut queue), [[KEY, other, 1, 0], [KEY, other, 0, 0]]);
    }
}

#[test]
fn changing_backslash_usage_in_one_report_does_not_revive_a_lost_press() {
    for (first, other) in [(0x31, 0x32), (0x32, 0x31)] {
        let mut queue = Queue::NEW;
        let mut keyboard = KeyboardState::new();
        let initial = [0, 0, first, 0, 0, 0, 0, 0];
        let alias = [0, 0, other, 0, 0, 0, 0, 0];
        queue.change(Changes::Keyboard(keyboard.update(&initial).unwrap()), false);
        queue.lose();
        queue.change(Changes::Keyboard(keyboard.update(&alias).unwrap()), false);
        assert_eq!(drain(&mut queue), [RELEASE_ALL]);
        queue.change(Changes::Keyboard(keyboard.clear()), false);
        assert_eq!(drain(&mut queue), [[KEY, first, 0, 0]]);
        queue.change(Changes::Keyboard(keyboard.update(&alias).unwrap()), false);
        assert_eq!(drain(&mut queue), [[KEY, other, 1, 0]]);
    }
}

#[test]
fn both_mice_move_while_one_button_is_shared_until_the_last_detach() {
    let mut queue = Queue::NEW;
    let mut first = MouseState::new();
    let mut second = MouseState::new();
    queue.change(Changes::Mouse(first.update(&[1, 0, 0]).unwrap()), false);
    queue.change(Changes::Mouse(second.update(&[1, 3, 0]).unwrap()), false);
    queue.change(Changes::Mouse(first.update(&[0, 0, 255]).unwrap()), false);
    assert_eq!(
        drain(&mut queue),
        [[BUTTON, 0, 1, 0], [MOVE, 3, 0, 0], [MOVE, 0, 255, 0]]
    );
    queue.change(Changes::Mouse(second.clear()), false);
    assert_eq!(drain(&mut queue), [[BUTTON, 0, 0, 0]]);
}

#[test]
fn a_shared_hold_is_not_replayed_after_input_loss() {
    let mut queue = Queue::NEW;
    let mut first = KeyboardState::new();
    let mut second = KeyboardState::new();
    queue.change(Changes::Keyboard(first.update(&SHIFT_A).unwrap()), false);
    queue.change(Changes::Keyboard(second.update(&SHIFT_A).unwrap()), false);
    queue.lose();
    queue.change(Changes::Keyboard(first.clear()), false);
    queue.change(Changes::Keyboard(second.update(&SHIFT_A).unwrap()), false);
    assert_eq!(drain(&mut queue), [RELEASE_ALL]);
    queue.change(Changes::Keyboard(second.clear()), false);
    assert_eq!(drain(&mut queue), [[KEY, 4, 0, 0], [KEY, 0xe1, 0, 0]]);
    queue.change(Changes::Keyboard(first.update(&SHIFT_A).unwrap()), false);
    assert_eq!(drain(&mut queue), [[KEY, 0xe1, 1, 0], [KEY, 4, 1, 0]]);
}

#[test]
fn shared_key_takes_no_extra_space_when_the_new_key_exactly_fits() {
    let mut queue = Queue::NEW;
    let mut first = KeyboardState::new();
    let mut second = KeyboardState::new();
    let mut mouse = MouseState::new();
    queue.change(
        Changes::Keyboard(first.update(&[0, 0, 4, 0, 0, 0, 0, 0]).unwrap()),
        false,
    );
    for _ in 0..126 {
        queue.change(Changes::Mouse(mouse.update(&[0, 1, 0]).unwrap()), false);
    }
    queue.change(
        Changes::Keyboard(second.update(&[0, 0, 4, 5, 0, 0, 0, 0]).unwrap()),
        false,
    );
    assert_eq!(queue.pop(), Some([KEY, 4, 1, 0]));
    for _ in 0..126 {
        assert_eq!(queue.pop(), Some([MOVE, 1, 0, 0]));
    }
    assert_eq!(queue.pop(), Some([KEY, 5, 1, 0]));
    assert_eq!(queue.pop(), None);
}
