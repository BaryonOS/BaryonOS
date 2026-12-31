//! The on-screen keyboard that types into the app in front.
use nieuw_os_graphics::Rect;
use nieuw_os_input_core::{
    wire::{Operation, Request},
    CancelReason, Event,
};
use nieuw_os_surface_protocol::RESIZE_EPOCH;
use nieuw_os_window_session::{
    apps::MAX_APPS,
    clipboard::Broker,
    input::{Queue, CAPACITY},
    keyboard::{Key, Keyboard},
    scene::{sem1, AckDecision, Damage, Scene, MAX_PIXELS},
    shell::{Command, Page},
};
use ui_core::{
    semantics::{Node, States},
    us_character, KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent,
    PhysicalKey,
};

const SIZES: [(u32, u32, u32); 4] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
];

type Raw = [u8; 6];

struct Desk {
    scene: Scene,
    damage: Damage,
    queues: Vec<Queue>,
    capture: Option<usize>,
    hover: Option<usize>,
    clipboard: Broker,
    held: bool,
    ids: [u64; 2],
    now: u64,
    backing: Vec<u32>,
    /// The apps that got a mouse event, in order.
    heard: Vec<usize>,
}
impl Desk {
    fn new((width, height, scale): (u32, u32, u32)) -> Self {
        let mut scene = Scene::new(width, height, scale, [17, 29]).unwrap();
        scene.shell.open(Page::Desktop);
        Self {
            scene,
            damage: Damage::new(width, height).unwrap(),
            queues: vec![Queue::new(17, 1, 7).unwrap(), Queue::new(29, 1, 7).unwrap()],
            capture: None,
            hover: None,
            clipboard: Broker::new(),
            held: false,
            ids: [0; 2],
            now: 1,
            backing: vec![0; MAX_PIXELS],
            heard: Vec::new(),
        }
    }
    fn event(&mut self, event: Event) -> Command {
        let decision = self
            .scene
            .accept_acknowledged_input(
                self.now,
                Some(event),
                &mut self.damage,
                [&mut self.capture, &mut self.hover],
                &mut self.queues,
                &mut self.clipboard,
            )
            .unwrap();
        let AckDecision::Forward(event) = decision else {
            return Command::None;
        };
        if let Event::Mouse { x, y, .. } = event {
            self.scene.update_pointer(x, y, &mut self.damage);
        }
        let (w, h, s) = (self.scene.width, self.scene.height, self.scene.scale);
        let effect = match event {
            Event::Key(key) if self.scene.palette_key(key, &mut self.damage).unwrap() => {
                return Command::None
            }
            Event::Key(key) => self.scene.shell.key(key, w, h, s),
            Event::Mouse { input, x, y } if self.scene.veld_owns_pointer(x, y) => {
                self.scene_mouse(input, x, y);
                self.settle();
                return Command::None;
            }
            Event::Mouse { input, x, y } => {
                let left = input.buttons.left();
                let down = left && input.changed.left();
                let effect = self.scene.shell.mouse((x, y), down, left, w, h, s);
                if !effect.consumed {
                    self.scene_mouse(input, x, y);
                }
                effect
            }
            _ => panic!(),
        };
        if let Command::Type(key, modifiers) = effect.command {
            self.scene.type_into_front(key, modifiers, &mut self.queues);
        }
        self.settle();
        effect.command
    }
    fn scene_mouse(&mut self, input: MouseEvent, x: u32, y: u32) {
        let left = input.buttons.left();
        let down = left && input.changed.left();
        self.heard
            .extend(self.scene.mouse(x, y, down, left).unwrap());
    }
    /// The app side of every change that is asked: it draws and finishes at once.
    fn follow(&mut self) {
        for _ in 0..4 {
            if self.ask().is_some() {
                self.bind();
                self.scene.finish_size(self.scene.focused, &mut self.damage);
            }
            self.now += 1;
            self.settle();
        }
    }
    fn ask(&mut self) -> Option<[u8; 6]> {
        self.scene.compact(&mut self.backing);
        let asked = self.scene.take_size_request(|_| true);
        asked.map(|message| message[..].try_into().unwrap())
    }
    fn bind(&mut self) {
        let index = self.scene.focused;
        let epoch = self.scene.windows[index].geometry.epoch + RESIZE_EPOCH;
        self.scene.bind_size(index, epoch).unwrap();
    }
    fn click(&mut self, key: Key) {
        let at = self.cap(key);
        self.tap(at);
    }
    fn settle(&mut self) {
        let held = self.capture.is_some();
        self.scene.settle_board(held, &mut self.damage);
    }
    fn pointer(&mut self, at: Rect, held: bool) -> Command {
        let left = MouseButtons::checked(1).unwrap();
        let none = MouseButtons::checked(0).unwrap();
        let changed = if self.held == held { none } else { left };
        self.held = held;
        self.event(Event::Mouse {
            input: MouseEvent {
                dx: 0,
                dy: 0,
                buttons: if held { left } else { none },
                changed,
                x_overflow: false,
                y_overflow: false,
            },
            x: at.x as u32 + at.width / 2,
            y: at.y as u32 + at.height / 2,
        })
    }
    fn tap(&mut self, at: Rect) -> Command {
        self.pointer(at, true);
        self.pointer(at, false)
    }
    fn physical(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) -> Command {
        self.event(Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers,
        }))
    }
    fn board(&self) -> Option<Keyboard> {
        let (w, h, s) = (self.scene.width, self.scene.height, self.scene.scale);
        self.scene.shell.keyboard(w, h, s)
    }
    #[track_caller]
    fn cap(&self, key: Key) -> Rect {
        let board = self.board().expect("the board is open");
        let at = board.keys().find(|(k, _)| *k == key);
        at.expect("the layout has this key").1
    }
    fn open(&mut self) {
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = self.scene.sem1_nodes(&mut nodes).unwrap();
        let button = nodes[..count].iter().find(|n| n.id == sem1::KEYBOARD);
        let b = button.unwrap().bounds;
        self.tap(Rect::new(b.x as i32, b.y as i32, b.width, b.height));
        assert_eq!(self.scene.shell.page(), Page::Desktop);
        assert!(self.board().unwrap().is_for_app());
    }
    /// What the app reads from its queue: the kind, the action, the key and, after a
    /// byte without meaning, every modifier.
    fn read(&mut self, index: usize) -> Vec<Raw> {
        let pid = [17, 29][index];
        let mut events = Vec::new();
        loop {
            let mut ask = |queue: &mut Queue, operation, arg0| {
                self.ids[index] += 1;
                let request = Request {
                    operation,
                    id: self.ids[index],
                    epoch: 7,
                    arg0,
                    arg1: 0,
                };
                queue.handle(pid, &request.encode()).unwrap()
            };
            let offer = ask(&mut self.queues[index], Operation::Peek, 0);
            if offer[40] == 0 {
                return events;
            }
            let sequence = u64::from_le_bytes(offer[48..56].try_into().unwrap());
            ask(&mut self.queues[index], Operation::Ack, sequence);
            events.push(offer[40..46].try_into().unwrap());
        }
    }
    fn keys(&mut self, index: usize) -> Vec<Raw> {
        let mut events = self.read(index);
        events.retain(|event| event[0] == 1);
        events
    }
}
#[test]
fn app_navigation_is_reachable_on_every_layout_and_never_added_to_other_boards() {
    use nieuw_os_graphics::text::labels::UI;
    use nieuw_os_window_session::keyboard::Layout;
    let navigation = [
        (Key::Up, PhysicalKey::Up, UI.move_up()),
        (Key::Down, PhysicalKey::Down, UI.move_down()),
        (Key::Tab, PhysicalKey::Tab, UI.tab_key()),
        (Key::Escape, PhysicalKey::Escape, UI.escape_key()),
    ];
    for size @ (w, h, s) in SIZES {
        let mut search = Desk::new(size);
        let button = nieuw_os_window_session::orbit::Orbit::new(w, h, s).keyboard;
        let point = (button.x as u32 + 1, button.y as u32 + 1);
        search.scene.shell.mouse(point, true, true, w, h, s);
        search.scene.shell.mouse(point, false, false, w, h, s);
        assert_eq!(search.scene.shell.page(), Page::Search);
        let mut desk = Desk::new(size);
        desk.open();
        let front = desk.scene.focused;
        desk.click(Key::Shift);
        desk.click(Key::Tab);
        assert_eq!(desk.keys(front), whole(PhysicalKey::Tab, true));
        for mode in [Layout::Abc, Layout::Numbers, Layout::Symbols] {
            match mode {
                Layout::Abc => (),
                Layout::Numbers => {
                    desk.click(Key::Numbers);
                }
                Layout::Symbols => {
                    desk.click(Key::Symbols);
                }
            }
            if mode != Layout::Abc {
                let key = if mode == Layout::Numbers {
                    Key::Numbers
                } else {
                    Key::Symbols
                };
                search.click(key);
            }
            let board = search.board().unwrap();
            assert!(!board.is_for_app());
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
            for (index, (key, _, name)) in navigation.into_iter().enumerate() {
                for other in [
                    board,
                    board.private(true),
                    board.private(true).for_app(true),
                ] {
                    assert!(other.keys().all(|(k, _)| k != key));
                }
                let rect = desk.cap(key);
                assert!(rect.width >= 44 * s);
                let node = nodes[..count]
                    .iter()
                    .find(|n| n.id == sem1::KEY + 13 + index as u32)
                    .unwrap();
                assert_eq!(node.label, name);
                assert_eq!(
                    (
                        node.bounds.x,
                        node.bounds.y,
                        node.bounds.width,
                        node.bounds.height
                    ),
                    (rect.x as u32, rect.y as u32, rect.width, rect.height)
                );
            }
            for (key, physical, _) in navigation {
                desk.click(key);
                assert_eq!(desk.keys(front), whole(physical, false));
            }
        }
    }
}

/// The press and the release of a key, with left Shift or with no modifier at all.
fn whole(key: PhysicalKey, shift: bool) -> [Raw; 2] {
    [1, 3].map(|action| [1, action, key as u8, 0, u8::from(shift), 0])
}

#[test]
fn every_cap_types_what_it_shows_into_the_app_in_front() {
    for size in SIZES {
        let mut desk = Desk::new(size);
        desk.open();
        let front = desk.scene.focused;
        let mut typed = std::collections::BTreeSet::new();
        for layout in [Key::Abc, Key::Shift, Key::Numbers, Key::Symbols] {
            let caps: Vec<_> = {
                if layout != Key::Abc {
                    let at = desk.cap(layout);
                    assert_eq!(desk.tap(at), Command::None);
                }
                desk.board().unwrap().keys().map(|(key, _)| key).collect()
            };
            for key in caps {
                let Key::Text(ch) = key else { continue };
                if layout == Key::Shift && desk.board().unwrap().keys().all(|(k, _)| k != key) {
                    let at = desk.cap(Key::Shift);
                    desk.tap(at);
                }
                let at = desk.cap(key);
                desk.tap(at);
                let (physical, shift) = key.physical().unwrap();
                assert_eq!(desk.keys(front), whole(physical, shift), "{ch}");
                assert_eq!(us_character(physical, shift, false), Some(ch as u8));
                typed.insert(ch);
            }
        }
        // Everything that a physical US keyboard types, and nothing else.
        assert_eq!(typed, (' '..='~').collect());
        for (key, physical) in [
            (Key::Backspace, PhysicalKey::Backspace),
            (Key::Left, PhysicalKey::Left),
            (Key::Right, PhysicalKey::Right),
            (Key::Search, PhysicalKey::Enter),
        ] {
            let at = desk.cap(key);
            desk.tap(at);
            assert_eq!(desk.keys(front), whole(physical, false));
        }
        assert_eq!(desk.scene.focused, front);
        assert!(desk.keys(1 - front).is_empty());
    }
}

#[test]
fn app_modifiers_combine_once_and_can_be_deselected() {
    for size in SIZES {
        let mut desk = Desk::new(size);
        desk.open();
        let front = desk.scene.focused;
        for key in [Key::Control, Key::Alt, Key::Super, Key::Shift] {
            desk.click(key);
            assert!(desk.board().unwrap().active(key));
        }
        assert!(desk.keys(front).is_empty());
        desk.click(Key::Text('A'));
        // Both press and release carry left Shift, Ctrl, Alt and Super.
        assert_eq!(
            desk.keys(front),
            [1, 3].map(|action| [1, action, PhysicalKey::A as u8, 0, 0x55, 0])
        );
        desk.click(Key::Text('a'));
        assert_eq!(desk.keys(front), whole(PhysicalKey::A, false));
        desk.click(Key::Control);
        desk.click(Key::Shift);
        desk.click(Key::Left);
        assert_eq!(
            desk.keys(front),
            [1, 3].map(|action| [1, action, PhysicalKey::Left as u8, 0, 5, 0])
        );
        desk.click(Key::Control);
        desk.click(Key::Control);
        desk.click(Key::Left);
        assert_eq!(desk.keys(front), whole(PhysicalKey::Left, false));
        assert!(desk.keys(1 - front).is_empty());
    }
}

#[test]
fn a_modified_backspace_never_repeats_as_plain_backspace() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    desk.click(Key::Control);
    let at = desk.cap(Key::Backspace);
    desk.pointer(at, true);
    for now in [1, 5000] {
        assert!(!desk.scene.shell.repeat_backspace(now));
    }
    desk.pointer(at, false);
    assert_eq!(
        desk.keys(desk.scene.focused),
        [1, 3].map(|action| [1, action, PhysicalKey::Backspace as u8, 0, 4, 0])
    );
}

#[test]
fn app_modifiers_end_with_the_board_or_a_focus_change() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    desk.click(Key::Super);
    desk.click(Key::Hide);
    desk.open();
    assert!(!desk.board().unwrap().active(Key::Super));
    desk.click(Key::Alt);
    let next = 1 - desk.scene.focused;
    desk.scene.select(next).unwrap();
    desk.settle();
    desk.click(Key::Text('a'));
    assert_eq!(desk.keys(next), whole(PhysicalKey::A, false));
}

#[test]
fn a_key_is_whole_or_does_not_exist() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let front = desk.scene.focused;
    let a = desk.cap(Key::Text('a'));
    // The app reads nothing, and one place is already taken.
    desk.queues[front].push(Event::PointerLeave).unwrap();
    for _ in 0..CAPACITY {
        desk.tap(a);
    }
    let keys = desk.keys(front);
    assert_eq!(keys, whole(PhysicalKey::A, false).repeat(CAPACITY / 2 - 1));
    // It can go on afterwards.
    desk.tap(a);
    assert_eq!(desk.keys(front), whole(PhysicalKey::A, false));
}

#[test]
fn a_held_backspace_does_not_pile_up_in_a_busy_app() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let front = desk.scene.focused;
    for _ in 0..2 {
        for _ in 0..CAPACITY {
            desk.scene
                .repeat_into_front(PhysicalKey::Backspace, &mut desk.queues);
        }
        // One, and the next one only after the app has taken it.
        assert_eq!(desk.keys(front), whole(PhysicalKey::Backspace, false));
    }
}

#[test]
fn a_key_that_is_pressed_never_reaches_another_app() {
    let alt_tab = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    type Change = fn(&mut Desk);
    let changes: [Change; 5] = [
        |d| d.scene.select(1 - d.scene.focused).unwrap(),
        |d| d.scene.shell.lock(),
        |d| d.scene.shell.open(Page::Session),
        |d| d.scene.retire_leaf(d.scene.focused, &mut d.damage).unwrap(),
        |d| d.scene.shell.hidden = [true; MAX_APPS],
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut desk = Desk::new(SIZES[1]);
        desk.open();
        let a = desk.cap(Key::Text('a'));
        desk.pointer(a, true);
        change(&mut desk);
        assert_eq!(desk.pointer(a, false), Command::None, "{n}");
        assert_eq!((desk.keys(0), desk.keys(1)), (vec![], vec![]), "{n}");
        // The other app comes to the front, or there is none.
        assert_eq!(desk.board().is_some(), matches!(n, 0 | 3), "{n}");
    }
    // The switcher covers the apps: the board goes, and a tap there types nothing.
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let a = desk.cap(Key::Text('a'));
    desk.pointer(a, true);
    let tab = KeyboardEvent {
        key: PhysicalKey::Tab,
        action: KeyAction::Press,
        modifiers: alt_tab,
    };
    assert!(desk.scene.switcher_key(tab, &mut desk.damage).unwrap());
    desk.settle();
    assert!(desk.board().is_none());
    desk.pointer(a, false);
    assert_eq!((desk.keys(0), desk.keys(1)), (vec![], vec![]));
}

#[test]
fn a_cancel_after_a_key_leaves_nothing_pressed() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let front = desk.scene.focused;
    let a = desk.cap(Key::Text('a'));
    desk.tap(a);
    desk.queues[front].cancel(CancelReason::FocusLost).unwrap();
    let events = desk.read(front);
    assert!(matches!(events[..], [[3, ..]]), "{events:?}");
}

#[test]
fn the_board_stays_out_of_the_log_and_the_app_under_it_hears_nothing() {
    let mut desk = Desk::new(SIZES[1]);
    let front = desk.scene.focused;
    desk.open();
    for key in [Key::Text('a'), Key::Text('p'), Key::Backspace] {
        let at = desk.cap(key);
        desk.pointer(at, false);
        assert_eq!(desk.scene.reported_pointer(0), [0; 3]);
        desk.pointer(at, true);
        assert_eq!(desk.scene.reported_pointer(1), [0; 3]);
        let bounds = desk.scene.shell.pressed_key_bounds(1280, 720, 1);
        assert_eq!(bounds, Some(desk.board().unwrap().bounds()));
        assert_eq!(desk.scene.pointer_recipient(), None);
        desk.pointer(at, false);
        assert_eq!(desk.scene.reported_pointer(0), [0; 3]);
    }
    let events = desk.read(front);
    assert_eq!(events.len(), 6);
    assert!(events.iter().all(|event| event[0] == 1));
}

#[test]
fn the_window_makes_room_and_comes_back() {
    for size in SIZES {
        for index in 0..2 {
            let mut desk = Desk::new(size);
            desk.scene.select(index).unwrap();
            let before = desk.scene.windows[index].body;
            desk.open();
            let board = desk.board().unwrap().bounds();
            let _ = desk.scene.take_size_request(|_| true);
            let coming = desk.scene.coming_body(index);
            // On the smallest screen no app is as small as the room that is left.
            let above = coming.y + coming.height as i32 <= board.y;
            assert!(above || size.1 / size.2 == 500, "{size:?} {coming:?}");
            let hide = desk.cap(Key::Hide);
            desk.tap(hide);
            assert!(desk.board().is_none());
            assert_eq!(desk.scene.coming_body(index), before, "{size:?}");
        }
    }
}

#[test]
fn a_physical_key_closes_the_board_and_escape_does_nothing_else() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let escape = desk.physical(PhysicalKey::Escape, Default::default());
    assert_eq!(escape, Command::None);
    assert!(desk.board().is_none());
    assert!(desk.keys(desk.scene.focused).is_empty());
    desk.open();
    desk.physical(PhysicalKey::A, Default::default());
    assert!(desk.board().is_none());
}

#[test]
fn the_semantics_name_the_board_and_not_the_dock_under_it() {
    for size in SIZES {
        let mut desk = Desk::new(size);
        desk.open();
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
        let ids: Vec<_> = nodes[..count].iter().map(|n| n.id).collect();
        assert!(ids.contains(&sem1::KEYBOARD_TRAY) && !ids.contains(&sem1::POWER));
        let enter = nodes[..count].iter().find(|n| n.id == sem1::KEY + 9);
        assert_eq!(enter.unwrap().label, "Enter");
        desk.click(Key::Control);
        for selected in [true, false] {
            let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
            let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
            let ctrl = nodes[..count]
                .iter()
                .find(|n| n.id == sem1::KEY + 10)
                .unwrap();
            assert_eq!(ctrl.label, "Ctrl");
            assert_eq!(ctrl.states.contains(States::SELECTED), selected);
            if selected {
                desk.click(Key::Left);
            }
        }
    }
}

#[test]
fn a_held_backspace_ends_with_the_board() {
    // F3 is a key of the desktop itself and takes another path.
    for key in [PhysicalKey::A, PhysicalKey::Escape, PhysicalKey::F3] {
        let mut desk = Desk::new(SIZES[1]);
        desk.open();
        let at = desk.cap(Key::Backspace);
        desk.pointer(at, true);
        assert!(!desk.scene.shell.repeat_backspace(1));
        desk.physical(key, Default::default());
        assert!(desk.board().is_none());
        let repeats = |desk: &mut Desk| (2..5000).any(|t| desk.scene.shell.repeat_backspace(t));
        assert!(!repeats(&mut desk), "{key:?} with the button down");
        desk.pointer(at, false);
        assert!(!repeats(&mut desk), "{key:?} with the button up");
    }
}

#[test]
fn a_held_backspace_ends_when_the_pointer_jumps_to_the_header() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let at = desk.cap(Key::Backspace);
    desk.pointer(at, true);
    assert!(!desk.scene.shell.repeat_backspace(1));
    let notice = desk.scene.clipboard_notice_bounds();
    desk.pointer(notice, true);
    desk.pointer(notice, false);
    assert!(!(2..5000).any(|t| desk.scene.shell.repeat_backspace(t)));
}

#[test]
fn a_click_where_a_key_was_works_after_the_board_closed() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let front = desk.scene.focused;
    let at = desk.cap(Key::Text('t'));
    desk.tap(at);
    desk.physical(PhysicalKey::A, Default::default());
    assert!(desk.board().is_none());
    desk.heard.clear();
    desk.tap(at);
    assert_eq!(desk.heard, [front, front]);
}

#[test]
fn an_edge_dragged_over_the_board_ends_with_the_button() {
    let mut desk = Desk::new(SIZES[1]);
    desk.scene.select(1).unwrap();
    desk.open();
    let board = desk.board().unwrap().bounds();
    let frame = desk.scene.frame(1);
    let at = (frame.x as u32 + 1, frame.y as u32 + 60);
    assert!((at.1 as i32) < board.y);
    let before = desk.scene.coming_body(1);
    desk.scene.mouse(at.0, at.1, true, true).unwrap();
    let on = (at.0 - 40, board.y as u32 + 20);
    assert!(desk.scene.veld_owns_pointer(on.0, on.1));
    desk.scene.mouse(on.0, on.1, false, false).unwrap();
    // The button is up; a plain move elsewhere sizes nothing.
    assert!(!desk.scene.veld_owns_pointer(on.0, on.1));
    desk.scene.mouse(700, 200, false, false).unwrap();
    assert_eq!(desk.scene.coming_body(1).width, before.width + 40);
}

#[test]
fn a_window_goes_back_at_whatever_moment_the_board_closes() {
    for full in [false, true] {
        for moment in 0..4 {
            let mut desk = Desk::new(SIZES[1]);
            desk.scene.select(0).unwrap();
            let own = desk.scene.windows[0].body;
            let maximize = |desk: &mut Desk| {
                let at = desk.scene.maximize_button(0);
                desk.tap(at);
                desk.follow();
            };
            if full {
                maximize(&mut desk);
            }
            let before = desk.scene.windows[0].body;
            assert_eq!(before == own, !full);
            desk.open();
            // The app has heard nothing, was asked, draws, or is ready.
            if moment > 0 {
                desk.ask().unwrap();
            }
            if moment > 1 {
                desk.bind();
            }
            if moment > 2 {
                desk.scene.finish_size(0, &mut desk.damage);
            }
            desk.click(Key::Hide);
            if moment == 1 {
                desk.bind();
            }
            if matches!(moment, 1 | 2) {
                desk.settle();
                desk.scene.finish_size(0, &mut desk.damage);
            }
            desk.settle();
            desk.follow();
            assert_eq!(desk.scene.windows[0].body, before, "{full} {moment}");
            maximize(&mut desk);
            assert_eq!(desk.scene.windows[0].body == own, full, "{moment}");
        }
    }
}

#[test]
fn a_refused_way_back_is_asked_again_after_the_next_input() {
    let mut desk = Desk::new(SIZES[1]);
    let front = desk.scene.focused;
    let before = desk.scene.windows[front].body;
    desk.open();
    desk.follow();
    assert_ne!(desk.scene.windows[front].body, before);
    desk.click(Key::Hide);
    desk.ask().unwrap();
    desk.scene.refuse_size(front);
    // Not every turn: init would refuse for as long as it stops the session.
    desk.settle();
    assert_eq!(desk.ask(), None);
    desk.now += 1;
    desk.physical(PhysicalKey::LeftShift, Default::default());
    desk.follow();
    assert_eq!(desk.scene.windows[front].body, before);
}

#[test]
fn maximizing_above_the_board_remembers_the_own_size() {
    let mut desk = Desk::new(SIZES[1]);
    desk.scene.select(0).unwrap();
    let before = desk.scene.windows[0].body;
    desk.open();
    desk.follow();
    let at = desk.scene.maximize_button(0);
    desk.tap(at);
    desk.follow();
    desk.click(Key::Hide);
    desk.follow();
    assert!(desk.scene.windows[0].body.width > before.width);
    let at = desk.scene.maximize_button(0);
    desk.tap(at);
    desk.follow();
    assert_eq!(desk.scene.windows[0].body, before);
}

#[test]
fn a_press_that_began_on_the_board_never_reaches_an_app() {
    for escape in [false, true] {
        let mut desk = Desk::new(SIZES[1]);
        desk.open();
        desk.follow();
        let front = desk.scene.windows[desk.scene.focused].body;
        let inside = Rect::new(front.x + 40, front.y + 60, 2, 2);
        let a = desk.cap(Key::Text('a'));
        desk.pointer(a, true);
        if escape {
            desk.physical(PhysicalKey::Escape, Default::default());
        }
        for _ in 0..3 {
            desk.pointer(inside, true);
        }
        assert_eq!(desk.pointer(inside, false), Command::None);
        assert!(desk.heard.is_empty(), "{escape}");
        // The next press is the app's own.
        desk.tap(inside);
        assert_eq!(desk.heard, [desk.scene.focused; 2]);
    }
}

#[test]
fn the_log_stays_quiet_after_any_key_when_the_board_closes() {
    for key in [Key::Text('a'), Key::Search, Key::Backspace, Key::Left] {
        let mut desk = Desk::new(SIZES[1]);
        desk.open();
        desk.click(key);
        desk.physical(PhysicalKey::LeftShift, Default::default());
        assert!(desk.board().is_none());
        assert_eq!(desk.scene.reported_pointer(0), [0; 3], "{key:?}");
    }
}

#[test]
fn a_new_board_starts_with_small_letters() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    desk.click(Key::Shift);
    desk.click(Key::Hide);
    desk.open();
    desk.cap(Key::Text('a'));
}

#[test]
fn a_window_stays_put_while_its_close_button_is_pressed() {
    let mut desk = Desk::new(SIZES[1]);
    desk.scene.select(1).unwrap();
    desk.open();
    desk.follow();
    let before = desk.scene.windows[0].body;
    let close = desk.scene.close_button(0);
    desk.pointer(close, true);
    assert_eq!(desk.scene.focused, 0);
    assert_eq!(desk.scene.coming_body(0), before);
    assert_eq!(desk.scene.close_button(0), close);
}

#[test]
fn the_full_app_board_encodes_with_all_frames_reopen_actions_and_sticky_keys() {
    use nieuw_os_window_session::apps::{opens_again, APP_SLOTS};
    use PhysicalKey::{LeftAlt, LeftControl, LeftShift, LeftSuper};
    let mut desk = Desk::new((1280, 720, 1));
    desk.scene = Scene::with_apps(1280, 720, 1, &[17, 29, 31, 37, 41, 43]).unwrap();
    desk.scene.shell.open(Page::Desktop);
    desk.scene.shell.hidden.fill(false);
    let mut sticky = desk.scene.sticky();
    for key in [LeftShift, LeftControl, LeftAlt, LeftSuper] {
        for action in [KeyAction::Press, KeyAction::Release] {
            let down = action == KeyAction::Press;
            let modifiers = KeyboardModifiers {
                left_shift: down && key == LeftShift,
                left_control: down && key == LeftControl,
                left_alt: down && key == LeftAlt,
                left_super: down && key == LeftSuper,
                ..Default::default()
            };
            sticky.map(
                Event::Key(KeyboardEvent {
                    key,
                    action,
                    modifiers,
                }),
                true,
            );
        }
    }
    desk.scene.set_sticky(sticky, &mut desk.damage);
    let mut expected = 3 + APP_SLOTS.len() + 4 + 1 + 53;
    for app in 0..APP_SLOTS.len() {
        if opens_again(app, APP_SLOTS.len()) {
            desk.scene.retire_leaf(app, &mut desk.damage).unwrap();
            desk.scene.app_stopped(app);
            expected += 1;
        }
    }
    desk.open();
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    assert_eq!(desk.scene.sem1_nodes(&mut nodes), Ok(expected));
    use ui_core::semantics::{decode, Role, MAX_SNAPSHOT_BYTES};
    let mut bytes = vec![0; MAX_SNAPSHOT_BYTES];
    let length = desk.scene.sem1_encode(&mut bytes).unwrap();
    let mut decoded = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = decode(&bytes[..length], (1280, 720), &mut decoded).unwrap();
    assert_eq!(&decoded[..count], &nodes[..expected]);
    let node = |id| decoded[..count].iter().find(|node| node.id == id).unwrap();
    for (index, label) in ["Shift", "Ctrl", "Alt", "Super"].into_iter().enumerate() {
        let key = node(sem1::STICKY + index as u32);
        assert_eq!((key.role, key.label), (Role::Status, label));
    }
    for app in 0..APP_SLOTS.len() {
        let frame = node(sem1::FRAME + app as u32);
        assert_eq!(frame.role, Role::Window);
        if opens_again(app, APP_SLOTS.len()) {
            let reopen = node(sem1::OPEN_AGAIN + app as u32);
            assert_eq!((reopen.role, reopen.parent), (Role::Button, frame.id));
        }
    }
}
