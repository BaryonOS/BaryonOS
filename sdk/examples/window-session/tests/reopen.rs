//! Opening a closed or stopped app again, on the side of the compositor.
use nieuw_os_graphics::{text::labels::UI, Rect};
use nieuw_os_input_core::Event;
use nieuw_os_surface_protocol::RESIZE_EPOCH;
use nieuw_os_window_session::{
    clipboard::Broker,
    scene::{AckDecision, Damage, Scene, MAX_PIXELS},
    shell::{Command, Page},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const OLD: u32 = 0x11_2233;
const EPOCH: u64 = 90;

struct Desk {
    scene: Scene,
    damage: Damage,
    backing: Vec<u32>,
}
impl Desk {
    fn new(scale: u32) -> Self {
        let (width, height) = if scale == 1 {
            (1280, 720)
        } else {
            (1600, 1000)
        };
        Self {
            scene: Scene::new(width, height, scale, [17, 29]).unwrap(),
            damage: Damage::new(width, height).unwrap(),
            backing: vec![OLD; MAX_PIXELS],
        }
    }
    fn press(&mut self, key: PhysicalKey) -> Command {
        let scene = &mut self.scene;
        let event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        let command = scene
            .shell
            .key(event, scene.width, scene.height, scene.scale)
            .command;
        scene.shell.key(
            KeyboardEvent {
                action: KeyAction::Release,
                ..event
            },
            scene.width,
            scene.height,
            scene.scale,
        );
        command
    }
    fn choose_in_menu(&mut self, index: usize) -> Command {
        self.scene.shell.open(Page::Launcher);
        for _ in 0..index {
            self.press(PhysicalKey::Down);
        }
        self.press(PhysicalKey::Enter)
    }
    fn close(&mut self, index: usize) {
        self.scene.close_leaf(index, &mut self.damage).unwrap();
    }
    fn stop(&mut self, index: usize) {
        self.scene.retire_leaf(index, &mut self.damage).unwrap();
        self.scene.app_stopped(index);
    }
    /// A key as main offers it, `now` in hundredths of a second.
    fn types(&mut self, key: PhysicalKey, now: u64) {
        let key = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        self.acts(Event::Key(key), now);
        if !self.scene.focused_visible() {
            self.scene.stopped_key(key);
        }
    }
    fn acts(&mut self, event: Event, now: u64) {
        let decision = self.scene.accept_acknowledged_input(
            now,
            Some(event),
            &mut self.damage,
            [&mut None, &mut None],
            &mut [],
            &mut Broker::new(),
        );
        assert!(matches!(decision, Ok(AckDecision::Forward(_))));
    }
    fn request(&mut self) -> Option<[u8; 2]> {
        self.scene.compact(&mut self.backing);
        self.scene.take_open_request(&mut self.damage)
    }
    fn reopen(&mut self, index: usize, epoch: u64) -> bool {
        self.scene
            .reopen(index, epoch, &mut self.backing, &mut self.damage)
            .is_ok()
    }
    fn picture(&self) -> Vec<u32> {
        let (width, height) = (self.scene.width, self.scene.height);
        let mut screen = vec![0; (width * height) as usize];
        self.scene
            .render_reference(Rect::new(0, 0, width, height), &mut screen, &self.backing)
            .unwrap();
        screen
    }
}

#[test]
fn a_closed_app_opens_from_the_menu_and_can_close_again() {
    for scale in [1, 2] {
        let mut desk = Desk::new(scale);
        let place = desk.scene.windows[1].body;
        for turn in 0..3 {
            desk.close(1);
            assert_eq!(desk.choose_in_menu(1), Command::Open(1));
            desk.scene.ask_open(1);
            assert_eq!(desk.request(), Some([25, 1]));
            assert_eq!(desk.request(), None);
            assert!(desk.scene.shell.closed[1]);
            // Asking again while it starts does nothing.
            desk.scene.ask_open(1);
            assert_eq!(desk.request(), None);
            assert!(desk.reopen(1, EPOCH + turn));
            assert!(!desk.scene.shell.closed[1] && !desk.scene.is_retired(1));
            assert_eq!(desk.scene.shell.page(), Page::Desktop);
            assert_eq!(desk.scene.focused, 1);
            assert!(desk.scene.focused_visible());
            assert_eq!(desk.scene.windows[1].body, place);
            assert_eq!(desk.scene.windows[1].geometry.epoch, EPOCH + turn);
        }
    }
}

#[test]
fn nothing_of_the_earlier_picture_shows() {
    let mut desk = Desk::new(1);
    desk.close(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    assert!(desk.reopen(1, EPOCH));
    let window = desk.scene.windows[1];
    let area = (window.body.width * window.body.height) as usize;
    let pixels = &desk.backing[window.offset..window.offset + area];
    assert!(pixels.iter().all(|pixel| *pixel != OLD));
    // The other app keeps its own.
    let peer = desk.scene.windows[0];
    assert_eq!(desk.backing[peer.offset], OLD);
}

#[test]
fn an_epoch_that_was_used_before_is_refused() {
    let mut desk = Desk::new(1);
    desk.close(1);
    for epoch in [0, 29, 29 + RESIZE_EPOCH, 29 + 7 * RESIZE_EPOCH] {
        desk.scene.ask_open(1);
        desk.request();
        assert!(!desk.reopen(1, epoch), "{epoch}");
    }
    assert!(desk.scene.shell.closed[1]);
    // It may be lower: the kernel makes it new, not later.
    assert!(desk.reopen(1, 5));
    // Without a request nothing starts.
    assert!(!desk.reopen(0, EPOCH));
}

#[test]
fn a_stopped_app_offers_to_open_again_by_pointer_and_by_key() {
    for scale in [1, 2] {
        for by_key in [false, true] {
            let mut desk = Desk::new(scale);
            desk.stop(1);
            desk.scene.select(1).unwrap();
            let body = desk.scene.windows[1].body;
            if by_key {
                desk.scene.stopped_key(KeyboardEvent {
                    key: PhysicalKey::Enter,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                });
            } else {
                let at = |x: u32, y: u32| (body.x as u32 + x * scale, body.y as u32 + y * scale);
                let (x, y) = at(24, 30);
                assert_eq!(desk.scene.mouse(x, y, true, true), Ok(None));
                assert_eq!(desk.request(), None);
                let (x, y) = at(24, 100);
                assert_eq!(desk.scene.mouse(x, y, true, true), Ok(None));
            }
            let before = desk.picture();
            assert_eq!(desk.request(), Some([25, 1]));
            assert_ne!(desk.picture(), before);
            assert!(desk.reopen(1, EPOCH));
            assert!(desk.scene.focused_visible());
        }
    }
}

#[test]
fn files_and_sheets_are_offered_again() {
    for index in [0, 3] {
        for stopped in [false, true] {
            let mut desk = Desk::new(1);
            desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37]).unwrap();
            if stopped {
                desk.stop(index);
            } else {
                desk.close(index);
            }
            desk.scene.ask_open(index);
            assert_eq!(desk.request(), Some([25, index as u8]));
        }
    }
}

#[test]
fn a_screen_reader_finds_the_button_and_the_reason() {
    use nieuw_os_window_session::scene::sem1;
    let mut desk = Desk::new(1);
    let find = |desk: &Desk, id: u32| {
        let mut nodes = [ui_core::semantics::Node::default(); sem1::MAX_SHELL_NODES];
        let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
        let node = nodes[..count].iter().find(|node| node.id == id);
        node.map(|node| (node.label.to_string(), node.description.map(str::to_string)))
    };
    assert_eq!(find(&desk, sem1::OPEN_AGAIN + 1), None);
    desk.stop(1);
    let (label, _) = find(&desk, sem1::OPEN_AGAIN + 1).unwrap();
    assert_eq!(label, UI.app_open_again());
    let (_, reason) = find(&desk, sem1::FRAME + 1).unwrap();
    assert_eq!(reason.as_deref(), Some(UI.app_stopped()));
    desk.scene.ask_open(1);
    desk.request().unwrap();
    assert_eq!(find(&desk, sem1::OPEN_AGAIN + 1), None);
}

#[test]
fn an_app_that_still_runs_is_never_started_twice() {
    let mut desk = Desk::new(1);
    desk.scene.ask_open(0);
    assert_eq!(desk.request(), None);
    // The compositor refused its picture, but init did not report an end.
    desk.scene.retire_leaf(0, &mut desk.damage).unwrap();
    desk.scene.ask_open(0);
    assert_eq!(desk.request(), None);
    desk.scene.ask_open(9);
    assert_eq!(desk.request(), None);
}

#[test]
fn a_lock_wins_and_the_window_waits_behind_it() {
    let mut desk = Desk::new(1);
    desk.close(1);
    desk.scene.ask_open(1);
    desk.scene.shell.lock();
    assert_eq!(desk.request(), None);
    // The lock came after the request: init may have started the app already.
    let mut desk = Desk::new(1);
    desk.close(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    desk.scene.shell.lock();
    assert!(desk.reopen(1, EPOCH));
    assert_eq!(desk.scene.shell.page(), Page::Lock);
    // A lock that came first: nothing started, and nobody is told that it failed.
    let mut held = Desk::new(1);
    held.close(1);
    held.scene.ask_open(1);
    held.request().unwrap();
    held.scene.shell.lock();
    held.scene.open_refused(1, 1, &mut held.damage);
    assert!(!held.scene.is_starting(1));
    assert_eq!(held.scene.shell.notice(), "");
    // An app that never draws keeps nobody out at the sign-in.
    assert_eq!(desk.scene.shown_frame(1, None), Some(1));
    assert_eq!(desk.scene.shown_frame(0, None), None);
    for _ in 0..3 {
        desk.press(PhysicalKey::Enter);
    }
    assert!(!desk.scene.finish_unlock(false, [Some(1), None]));
    assert!(desk.scene.finish_unlock(false, [Some(1), Some(1)]));
}

#[test]
fn a_refusal_says_why_and_can_be_repeated() {
    let mut desk = Desk::new(1);
    desk.close(1);
    for (outcome, text) in [(1, UI.app_not_started()), (2, UI.app_too_often())] {
        assert_eq!(desk.choose_in_menu(1), Command::Open(1));
        desk.scene.ask_open(1);
        assert_eq!(desk.request(), Some([25, 1]));
        assert_eq!(desk.scene.shell.notice(), UI.app_starting());
        desk.scene.open_refused(1, outcome, &mut desk.damage);
        assert_eq!(desk.scene.shell.notice(), text);
        assert!(desk.scene.shell.closed[1]);
        assert_eq!(desk.scene.shell.page(), Page::Launcher);
    }
    // An answer without a request changes nothing.
    desk.scene.open_refused(0, 1, &mut desk.damage);
    assert!(!desk.scene.is_retired(0));
}

#[test]
fn a_refusal_leaves_a_stopped_window_as_large_as_it_was() {
    let mut desk = Desk::new(1);
    desk.scene.select(1).unwrap();
    let start = desk.scene.windows[1].body;
    let button = desk.scene.maximize_button(1);
    let (x, y) = (button.x as u32 + 4, button.y as u32 + 4);
    desk.scene.mouse(x, y, true, true).unwrap();
    desk.scene.mouse(x, y, false, false).unwrap();
    desk.scene.take_size_request(|_| true).unwrap();
    desk.scene.bind_size(1, 29 + RESIZE_EPOCH).unwrap();
    desk.scene.finish_size(1, &mut desk.damage);
    let large = desk.scene.windows[1].body;
    assert_ne!(large, start);
    desk.stop(1);
    for outcome in [1, 2] {
        desk.scene.ask_open(1);
        assert_eq!(desk.request(), Some([25, 1]));
        assert_eq!(desk.scene.windows[1].body.width, start.width);
        desk.scene.open_refused(1, outcome, &mut desk.damage);
        assert_eq!(desk.scene.windows[1].body, large);
        // Its room is its own.
        let area = |b: Rect| (b.width * b.height) as usize;
        let (mine, peer) = (desk.scene.windows[1], desk.scene.windows[0]);
        assert!(
            mine.offset >= peer.offset + area(peer.body)
                || mine.offset + area(mine.body) <= peer.offset
        );
        assert!(mine.offset + area(mine.body) <= MAX_PIXELS);
    }
    desk.scene.ask_open(1);
    desk.request().unwrap();
    assert!(desk.reopen(1, EPOCH));
    assert_eq!(desk.scene.coming_body(1), large);
}

#[test]
fn a_start_that_works_leaves_another_message_alone() {
    let mut desk = Desk::new(1);
    desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37]).unwrap();
    desk.close(1);
    desk.close(2);
    assert_eq!(desk.choose_in_menu(1), Command::Open(1));
    desk.scene.ask_open(1);
    desk.request().unwrap();
    // Meanwhile another app is refused, and the person still reads why.
    desk.scene.ask_open(2);
    desk.request().unwrap();
    desk.scene.open_refused(2, 1, &mut desk.damage);
    assert!(desk.reopen(1, EPOCH));
    assert_eq!(desk.scene.shell.page(), Page::Launcher);
    assert_eq!(desk.scene.shell.notice(), UI.app_not_started());
}

#[test]
fn the_room_of_a_closed_window_can_be_taken_by_another() {
    let mut desk = Desk::new(1);
    desk.close(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    let mine = desk.scene.windows[1];
    let peer = desk.scene.windows[0];
    let area = |b: Rect| (b.width * b.height) as usize;
    assert!(
        mine.offset >= peer.offset + area(peer.body)
            || mine.offset + area(mine.body) <= peer.offset
    );
    assert!(mine.offset + area(mine.body) <= MAX_PIXELS);
}

#[test]
fn a_page_that_the_person_opened_meanwhile_stays() {
    let mut desk = Desk::new(1);
    desk.close(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    desk.scene.shell.open(Page::Settings);
    assert!(desk.reopen(1, EPOCH));
    assert_eq!(desk.scene.shell.page(), Page::Settings);
    assert_eq!(desk.scene.focused, 0);
}

#[test]
fn every_state_fits_the_smallest_window() {
    use nieuw_os_graphics::{Font, Size, Weight};
    for scale in [1, 2] {
        let bold = Font::new(Size::Body, Weight::Semibold, scale == 2);
        let small = Font::new(Size::Small, Weight::Regular, scale == 2);
        let room = (nieuw_os_window_session::window_size::MIN.0 - 32) * scale;
        for text in [UI.app_stopped(), UI.app_starting(), UI.app_not_started()] {
            assert!(bold.measure(text) <= room, "{text}");
        }
        for text in [UI.app_too_often(), UI.app_no_room()] {
            assert!(bold.measure(text) <= room, "{text} {}", bold.measure(text));
        }
        assert!(small.measure(UI.app_loss()) <= room);
    }
}

#[test]
fn a_window_comes_back_with_the_size_it_had() {
    use nieuw_os_window_session::window_size::MIN;
    let mut desk = Desk::new(1);
    desk.scene.select(1).unwrap();
    let start = desk.scene.windows[1].body;
    let half = {
        let button = desk.scene.maximize_button(1);
        let (x, y) = (button.x as u32 + 4, button.y as u32 + 4);
        desk.scene.mouse(x, y, true, true).unwrap();
        desk.scene.mouse(x, y, false, false).unwrap();
        desk.scene.coming_body(1)
    };
    assert_ne!(half, start);
    assert!(half.width > MIN.0);
    let request = desk.scene.take_size_request(|_| true).unwrap();
    assert_eq!(request[1], 1);
    let geometry = desk.scene.bind_size(1, 29 + RESIZE_EPOCH).unwrap();
    assert_eq!(u32::from(geometry.assigned.width), half.width);
    desk.scene.finish_size(1, &mut desk.damage);
    assert_eq!(desk.scene.windows[1].body, half);

    desk.close(1);
    desk.scene.ask_open(1);
    assert_eq!(desk.request(), Some([25, 1]));
    // The app starts at its first size. Its last one follows by the usual route.
    assert!(desk.reopen(1, EPOCH));
    let body = desk.scene.windows[1].body;
    assert_eq!((body.width, body.height), (start.width, start.height));
    assert_eq!(desk.scene.coming_body(1), half);
    assert_eq!(desk.scene.take_size_request(|_| false), None);
    assert!(desk.scene.take_size_request(|_| true).is_some());
    desk.scene.bind_size(1, EPOCH + RESIZE_EPOCH).unwrap();
    desk.scene.finish_size(1, &mut desk.damage);
    assert_eq!(desk.scene.windows[1].body, half);
}

#[test]
fn a_started_process_replaces_only_its_own_slot() {
    use nieuw_os_window_session::boot::Bootstrap;
    let handle = |n: u64| (1 << 32) | n;
    let mut words = [0u64; 128];
    for (at, value) in [
        (32, u64::from_le_bytes(*b"WINCOMP1")),
        (40, 1),
        (48, handle(1)),
        (56, handle(2)),
        (64, handle(3)),
        (72, handle(4)),
        (80, 1),
        (88, 1),
        (96, handle(5)),
        (104, handle(6)),
        (112, handle(7)),
        (120, 2),
        (128, 3),
        (136, 1),
    ] {
        words[at / 8] = value;
    }
    for index in 0..2u64 {
        let at = (160 + index as usize * 64) / 8;
        words[at..at + 6].copy_from_slice(&[
            index + 10,
            handle(index * 2 + 8),
            handle(index * 2 + 9),
            index + 100,
            index + 200,
            index + 1,
        ]);
    }
    let mut boot = Bootstrap::decode(&words).unwrap();
    let good = [20, handle(30), handle(31), 300, 400, 2, 0, 2];
    let start = words;
    for (word, value) in [
        (0, 0),                      // no process
        (0, 11),                     // the process that ended
        (0, 10),                     // the other app
        (0, 2),                      // init
        (1, handle(8)),              // a reply of the other app
        (1, handle(31)),             // both replies the same
        (3, 101),                    // the picture of the process that ended
        (3, 101 + 3 * RESIZE_EPOCH), // the same after three sizes
        (4, 201),
        (5, 1), // the input number of the other app
        (6, 1),
        (7, 0),
        (7, 1), // another slot
    ] {
        let mut bad = good;
        bad[word] = value;
        assert!(
            boot.take_started(&mut words, 1, bad).is_err(),
            "{word} {value}"
        );
        assert_eq!(words, start);
        assert_eq!(boot.apps[1].pid, 11);
    }
    boot.take_started(&mut words, 1, good).unwrap();
    assert_eq!((boot.apps[0].pid, boot.apps[1].pid), (10, 20));
    assert_eq!(
        (boot.apps[1].surface_epoch, boot.apps[1].input_epoch),
        (300, 400)
    );
    // A second time needs another process again.
    assert!(boot.take_started(&mut words, 1, good).is_err());
    assert!(boot.take_started(&mut words, 5, good).is_err());
}

#[test]
fn a_closed_app_gives_way_to_the_app_used_before_it() {
    let mut desk = Desk::new(1);
    desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37]).unwrap();
    for index in [3, 1, 2] {
        desk.scene.select(index).unwrap();
    }
    for (closed, front) in [(2, 1), (1, 3), (3, 0)] {
        desk.close(closed);
        assert_eq!(desk.scene.focused, front);
    }
}

#[test]
fn a_minimised_app_gives_way_to_the_app_used_before_it() {
    let mut desk = Desk::new(1);
    desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37]).unwrap();
    for index in [3, 1, 2] {
        desk.scene.select(index).unwrap();
    }
    for (minimised, front) in [(2, 1), (1, 3), (3, 0)] {
        desk.scene.minimize(minimised, &mut desk.damage).unwrap();
        assert_eq!(desk.scene.focused, front);
    }
}

#[test]
fn a_stopped_window_that_was_moved_comes_back_there() {
    let mut desk = Desk::new(1);
    desk.scene.select(1).unwrap();
    desk.stop(1);
    let body = desk.scene.windows[1].body;
    let (x, y) = (body.x as u32 + 60, body.y as u32 - 12);
    desk.scene.mouse(x, y, true, true).unwrap();
    desk.scene.mouse(x + 30, y + 20, false, true).unwrap();
    desk.scene.mouse(x + 30, y + 20, false, false).unwrap();
    let moved = desk.scene.windows[1].body;
    assert_ne!((body.x, body.y), (moved.x, moved.y));
    desk.scene.ask_open(1);
    assert_eq!(desk.request(), Some([25, 1]));
    assert!(desk.reopen(1, EPOCH));
    let body = desk.scene.windows[1].body;
    assert_eq!((body.x, body.y), (moved.x, moved.y));
    assert_eq!(desk.scene.coming_body(1), moved);
}

#[test]
fn an_app_that_opens_late_takes_no_keys_from_what_the_person_does_now() {
    for page in [Page::Desktop, Page::Search] {
        for acts in [false, true] {
            let mut desk = Desk::new(1);
            desk.close(1);
            desk.scene.shell.open(page);
            desk.scene.ask_open(1);
            desk.request().unwrap();
            if acts {
                desk.types(PhysicalKey::A, 100);
            }
            assert!(desk.reopen(1, EPOCH));
            assert_eq!(desk.scene.focused, usize::from(!acts));
            let stays = if acts { page } else { Page::Desktop };
            assert_eq!(desk.scene.shell.page(), stays);
            assert!(desk.scene.visible(1) || acts && page == Page::Search);
        }
    }
}

#[test]
fn a_stopped_app_does_not_start_from_keys_that_were_meant_for_it() {
    let mut desk = Desk::new(1);
    desk.close(0);
    desk.scene.select(1).unwrap();
    desk.types(PhysicalKey::A, 1000);
    desk.stop(1);
    assert_eq!(desk.scene.focused, 1);
    for (key, now) in [
        (PhysicalKey::Space, 1020),
        (PhysicalKey::Enter, 1110),
        (PhysicalKey::Enter, 1209),
    ] {
        desk.types(key, now);
        assert_eq!(desk.request(), None);
    }
    desk.types(PhysicalKey::Enter, 1309);
    assert_eq!(desk.request(), Some([25, 1]));
}

#[test]
fn another_app_that_stops_later_leaves_that_pause_in_place() {
    let mut desk = Desk::new(1);
    desk.scene.select(1).unwrap();
    desk.types(PhysicalKey::A, 1000);
    desk.scene.retire_leaf(0, &mut desk.damage).unwrap();
    desk.stop(1);
    desk.scene.app_stopped(0);
    assert_eq!(desk.scene.focused, 1);
    desk.types(PhysicalKey::Enter, 1050);
    assert_eq!(desk.request(), None);
    desk.types(PhysicalKey::Enter, 1150);
    assert_eq!(desk.request(), Some([25, 1]));
}

#[test]
fn the_message_of_a_stopped_app_goes_when_it_runs_again() {
    let mut desk = Desk::new(1);
    desk.stop(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    assert!(desk.scene.notification_is_present());
    assert!(desk.reopen(1, EPOCH));
    assert!(!desk.scene.notification_is_present());
    // A start that fails keeps it.
    desk.stop(1);
    desk.scene.ask_open(1);
    desk.request().unwrap();
    desk.scene.open_refused(1, 1, &mut desk.damage);
    assert!(desk.scene.notification_is_present());
}

#[test]
fn an_app_that_opens_late_stays_behind_an_open_panel() {
    let alt = |key, action, left_alt| KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers {
            left_alt,
            ..Default::default()
        },
    };
    for switcher in [false, true] {
        let mut desk = Desk::new(1);
        desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31]).unwrap();
        desk.close(1);
        let front = desk.scene.focused;
        if switcher {
            let tab = alt(PhysicalKey::Tab, KeyAction::Press, true);
            desk.scene.switcher_key(tab, &mut desk.damage).unwrap();
            assert!(desk.scene.switcher_is_open());
        } else {
            let n = alt(PhysicalKey::N, KeyAction::Press, true);
            desk.scene.palette_key(n, &mut desk.damage).unwrap();
            assert!(desk.scene.overlay_is_open());
        }
        // Without the panel this request would bring the app to the front.
        desk.scene.ask_open(1);
        desk.request().unwrap();
        assert!(desk.reopen(1, EPOCH));
        assert_eq!(desk.scene.focused, front);
        assert_eq!(desk.scene.switcher_is_open(), switcher);
        assert_eq!(desk.scene.overlay_is_open(), !switcher);
    }
}

#[test]
fn an_app_starts_only_when_a_large_window_can_still_go_back() {
    let (mut starts, mut refusals) = (0, 0);
    for width in (1280..=1920).step_by(20) {
        let mut desk = Desk::new(1);
        desk.scene = Scene::with_apps(width, width * 9 / 16, 1, &[17, 29, 31, 37]).unwrap();
        desk.damage = Damage::new(width, width * 9 / 16).unwrap();
        desk.close(1);
        desk.scene.select(0).unwrap();
        let normal = desk.scene.windows[0].body;
        let press = |desk: &mut Desk, epoch: u64| {
            let button = desk.scene.maximize_button(0);
            let (x, y) = (button.x as u32 + 4, button.y as u32 + 4);
            desk.scene.mouse(x, y, true, true).unwrap();
            desk.scene.mouse(x, y, false, false).unwrap();
            desk.scene.compact(&mut desk.backing);
            let asked = desk.scene.take_size_request(|_| true).is_some();
            if asked {
                desk.scene.bind_size(0, epoch).unwrap();
                desk.scene.finish_size(0, &mut desk.damage);
            }
            asked
        };
        if !press(&mut desk, 17 + RESIZE_EPOCH) {
            continue;
        }
        assert_ne!(desk.scene.windows[0].body, normal);
        desk.scene.ask_open(1);
        if desk.request().is_none() {
            refusals += 1;
            continue;
        }
        starts += 1;
        assert!(desk.reopen(1, EPOCH));
        assert!(press(&mut desk, 17 + 2 * RESIZE_EPOCH), "{width}");
        assert_eq!(desk.scene.windows[0].body, normal, "{width}");
    }
    assert!(starts > 0 && refusals > 0, "{starts} {refusals}");
}

#[test]
fn files_reopens_at_the_initial_size_on_a_full_product_desktop() {
    let mut desk = Desk::new(1);
    desk.scene = Scene::with_apps(1920, 1080, 1, &[17, 29, 41, 53, 65]).unwrap();
    desk.damage = Damage::new(1920, 1080).unwrap();
    let original = desk.scene.windows[0].body;
    desk.close(0);
    assert_eq!(desk.choose_in_menu(0), Command::Open(0));
    desk.scene.ask_open(0);
    assert_eq!(desk.request(), Some([25, 0]));
    assert!(desk.reopen(0, EPOCH));
    assert_eq!(desk.scene.windows[0].body, original);
}

#[test]
fn files_stays_closed_without_the_document_service_link() {
    let mut desk = Desk::new(1);
    desk.close(0);
    assert_eq!(desk.choose_in_menu(0), Command::None);
    desk.scene.ask_open(0);
    assert_eq!(desk.request(), None);
}
