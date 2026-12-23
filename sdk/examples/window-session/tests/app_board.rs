//! The on-screen keyboard that types into the app in front.
use nieuw_os_graphics::Rect;
use nieuw_os_input_core::{
    wire::{Operation, Request},
    CancelReason, Event,
};
use nieuw_os_window_session::{
    apps::MAX_APPS,
    clipboard::Broker,
    input::Queue,
    keyboard::{Key, Keyboard},
    scene::{sem1, AckDecision, Damage, Scene},
    shell::{Command, Page},
};
use ui_core::{
    semantics::Node, us_character, KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons,
    MouseEvent, PhysicalKey,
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
        }
    }
    fn event(&mut self, event: Event) -> Command {
        let decision = self
            .scene
            .accept_acknowledged_input(
                1,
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
        let (w, h, s) = (self.scene.width, self.scene.height, self.scene.scale);
        let effect = match event {
            Event::Key(key) if self.scene.palette_key(key, &mut self.damage).unwrap() => {
                return Command::None
            }
            Event::Key(key) => self.scene.shell.key(key, w, h, s),
            Event::Mouse { x, y, .. } if self.scene.veld_owns_pointer(x, y) => {
                return Command::None
            }
            Event::Mouse { input, x, y } => {
                let left = input.buttons.left();
                let down = left && input.changed.left();
                self.scene.shell.mouse((x, y), down, left, w, h, s)
            }
            _ => panic!(),
        };
        if let Command::Type(key, shift) = effect.command {
            self.scene.type_into_front(key, shift, &mut self.queues);
        }
        self.settle();
        effect.command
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
fn a_key_is_whole_or_does_not_exist() {
    let mut desk = Desk::new(SIZES[1]);
    desk.open();
    let front = desk.scene.focused;
    let a = desk.cap(Key::Text('a'));
    // The app reads nothing: 16 places, of which one is already taken.
    desk.queues[front].push(Event::PointerLeave).unwrap();
    for _ in 0..20 {
        desk.tap(a);
    }
    let keys = desk.keys(front);
    assert_eq!(keys, whole(PhysicalKey::A, false).repeat(7));
    // It can go on afterwards.
    desk.tap(a);
    assert_eq!(desk.keys(front), whole(PhysicalKey::A, false));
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
    }
}
