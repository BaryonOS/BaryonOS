//! Another window size, on the side of the compositor.
use nieuw_os_graphics::{cursor::Role, Rect};
use nieuw_os_input_core::{wire, CancelReason, Event};
use nieuw_os_surface_protocol::{
    self as sur, Action, Error, Geometry, Header, Operation, Rectangle, RESIZE_EPOCH,
};
use nieuw_os_window_session::{
    input::Queue,
    scene::{Damage, Scene, MAX_PIXELS},
    shell::Page,
    surface::TrackedReceiver,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

const OLD: u32 = 0x11_2233;
const NEW: u32 = 0x44_5566;

struct Desk {
    scene: Scene,
    damage: Damage,
    backing: Vec<u32>,
    screen: Vec<u32>,
}
impl Desk {
    fn new(width: u32, height: u32, scale: u32) -> Self {
        Self::with_epochs(width, height, scale, &[17, 29])
    }
    fn with_epochs(width: u32, height: u32, scale: u32, epochs: &[u64]) -> Self {
        let scene = Scene::with_apps(width, height, scale, epochs).unwrap();
        let mut desk = Self {
            damage: Damage::new(width, height).unwrap(),
            backing: vec![0; MAX_PIXELS],
            screen: vec![0; (width * height) as usize],
            scene,
        };
        for index in 0..epochs.len() {
            let body = desk.scene.windows[index].body;
            desk.draw(index, body, OLD);
        }
        desk.damage.mark(Rect::new(0, 0, width, height));
        desk.repaint();
        desk
    }
    fn draw(&mut self, index: usize, body: Rect, color: u32) {
        let pixels = color.to_le_bytes().repeat(256);
        for y in (0..body.height).step_by(8) {
            for x in (0..body.width).step_by(32) {
                let rect = Rectangle {
                    x,
                    y,
                    width: (body.width - x).min(32) as u16,
                    height: (body.height - y).min(8) as u16,
                };
                let bytes = usize::from(rect.width) * usize::from(rect.height) * 4;
                self.scene
                    .copy_tile(index, rect, &pixels[..bytes], &mut self.backing)
                    .unwrap();
            }
        }
    }
    /// Paints what is marked and compares it with a complete new picture.
    #[track_caller]
    fn repaint(&mut self) {
        self.damage.track_title_controls(&self.scene);
        let width = self.scene.width as usize;
        while let Some(tile) = self.damage.next_tile() {
            let mut pixels = [0; 256];
            self.scene.render(tile, &mut pixels, &self.backing).unwrap();
            let columns = tile.width as usize;
            for (row, line) in pixels
                .chunks(columns)
                .take(tile.height as usize)
                .enumerate()
            {
                let start = (tile.y as usize + row) * width + tile.x as usize;
                self.screen[start..start + columns].copy_from_slice(line);
            }
        }
        let mut whole = vec![0; self.screen.len()];
        let all = Rect::new(0, 0, self.scene.width, self.scene.height);
        self.scene
            .render_reference(all, &mut whole, &self.backing)
            .unwrap();
        let wrong = (0..whole.len()).find(|&at| self.screen[at] != whole[at]);
        let wrong = wrong.map(|at| (at % width, at / width));
        assert_eq!(wrong, None, "an area that changed was not marked");
    }
    fn pixel(&self, x: i32, y: i32) -> u32 {
        self.screen[y as usize * self.scene.width as usize + x as usize]
    }
    fn key(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) {
        for action in [KeyAction::Press, KeyAction::Release] {
            let event = KeyboardEvent {
                key,
                action,
                modifiers,
            };
            assert!(self.scene.palette_key(event, &mut self.damage).unwrap());
        }
    }
    fn arrow(&mut self, key: PhysicalKey) {
        let modifiers = KeyboardModifiers {
            left_super: true,
            ..Default::default()
        };
        self.key(key, modifiers);
    }
    fn pointer(&mut self, x: i32, y: i32, down: bool, held: bool) -> Option<usize> {
        self.scene
            .mouse_with_damage(x as u32, y as u32, down, held, &mut self.damage)
            .unwrap()
    }
    /// The app side of one change: init passes it on and the app draws all of it.
    #[track_caller]
    fn follow(&mut self, index: usize) -> (u32, u32) {
        let (width, height) = self.asked(index);
        self.bind(index);
        self.fill(index, width, height);
        (width, height)
    }
    #[track_caller]
    fn asked(&mut self, index: usize) -> (u32, u32) {
        self.scene.compact(&mut self.backing);
        let message = self.scene.take_size_request(|_| true).expect("a request");
        assert_eq!(
            self.scene.take_size_request(|_| true),
            None,
            "one at a time"
        );
        let word = |at: usize| u32::from(u16::from_le_bytes([message[at], message[at + 1]]));
        assert_eq!((message.len(), usize::from(message[1])), (6, index));
        (word(2), word(4))
    }
    fn bind(&mut self, index: usize) -> Geometry {
        let epoch = self.scene.windows[index].geometry.epoch + RESIZE_EPOCH;
        assert_eq!(self.scene.bind_size(index, epoch + 1), None);
        let geometry = self.scene.bind_size(index, epoch).unwrap();
        assert_eq!(self.scene.bind_size(index, epoch), None, "once");
        geometry
    }
    fn fill(&mut self, index: usize, width: u32, height: u32) {
        let before = self.scene.windows[index].body;
        self.draw(index, Rect::new(0, 0, width, height), NEW);
        assert_eq!(self.scene.windows[index].body, before);
        self.scene.finish_size(index, &mut self.damage);
    }
    /// Every pixel of this window, in the store and nowhere else.
    #[track_caller]
    fn is_all(&self, index: usize, color: u32) {
        let window = self.scene.windows[index];
        let len = (window.body.width * window.body.height) as usize;
        let kept = &self.backing[window.offset..window.offset + len];
        assert!(kept.iter().all(|&p| p & 0xff_ffff == color), "{index}");
    }
    fn frame_is_on_the_desktop(&self, index: usize) {
        let frame = self.scene.frame(index);
        assert!(frame.x >= 0 && frame.x + frame.width as i32 <= self.scene.width as i32);
        assert!(frame.y >= 44 * self.scene.scale as i32);
        assert!(frame.y + frame.height as i32 <= self.scene.dock().y);
    }
}

#[test]
fn super_and_the_arrows_give_halves_quarters_all_and_the_old_size() {
    use PhysicalKey::{Down, Left, Right, Up};
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    let mut seen = Vec::new();
    for key in [Left, Up, Down, Down, Right, Up, Up, Down] {
        desk.arrow(key);
        // From the left to the right quarter only the position differs.
        if key != Right {
            desk.follow(0);
        }
        desk.repaint();
        desk.frame_is_on_the_desktop(0);
        seen.push(desk.scene.frame(0));
    }
    let [left, left_top, left_again, left_bottom, right_bottom, right, right_top, right_again] =
        seen[..]
    else {
        panic!()
    };
    assert_eq!((left.x, left.width), (0, 640));
    assert_eq!((right.x, right.width), (640, 640));
    assert_eq!((left, right), (left_again, right_again));
    assert_eq!((left_top.x, left_top.y), (left.x, left.y));
    assert_eq!(left_top.y + left_top.height as i32, left_bottom.y);
    assert_eq!(right_bottom.y, left_bottom.y);
    assert_eq!((right_top.x, right_top.y), (640, left.y));

    // All of the desktop, and back to the size from before the first place.
    desk.arrow(Up);
    desk.follow(0);
    desk.arrow(Up);
    desk.follow(0);
    assert_eq!(desk.scene.frame(0).width, 1280);
    desk.arrow(Down);
    desk.follow(0);
    desk.repaint();
    assert_eq!(desk.scene.windows[0].body, normal);
    assert_eq!(desk.pixel(normal.x + 5, normal.y + 5), NEW);
}

#[test]
fn super_f11_returns_to_the_tile_before_the_floating_size() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    desk.arrow(PhysicalKey::Left);
    desk.follow(0);
    let tile = desk.scene.windows[0].body;
    let modifiers = KeyboardModifiers {
        left_super: true,
        ..Default::default()
    };
    desk.key(PhysicalKey::F11, modifiers);
    desk.follow(0);
    assert_eq!(desk.scene.frame(0).width, 1280);
    desk.frame_is_on_the_desktop(0);
    desk.key(PhysicalKey::F11, modifiers);
    desk.follow(0);
    assert_eq!(desk.scene.focused, 0);
    assert_eq!(desk.scene.windows[0].body, tile);
    for _ in 0..2 {
        desk.arrow(PhysicalKey::Down);
        desk.follow(0);
    }
    assert_eq!(desk.scene.windows[0].body, normal);
}

#[test]
fn super_with_an_arrow_does_not_open_search_and_does_nothing_when_locked() {
    let mut desk = Desk::new(1280, 720, 1);
    let press = |desk: &mut Desk, key, action, left_super| {
        let key = KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers {
                left_super,
                ..Default::default()
            },
        };
        // The order of main.rs.
        if !desk.scene.palette_key(key, &mut desk.damage).unwrap() {
            desk.scene.shell.key(key, 1280, 720, 1);
        }
    };
    let chord = |desk: &mut Desk, arrow: Option<PhysicalKey>| {
        press(desk, PhysicalKey::LeftSuper, KeyAction::Press, true);
        if let Some(arrow) = arrow {
            press(desk, arrow, KeyAction::Press, true);
            press(desk, arrow, KeyAction::Release, true);
        }
        press(desk, PhysicalKey::LeftSuper, KeyAction::Release, false);
    };
    chord(&mut desk, Some(PhysicalKey::Left));
    assert_eq!(desk.scene.shell.page(), Page::Desktop);
    desk.asked(0);
    chord(&mut desk, None);
    assert_eq!(desk.scene.shell.page(), Page::Search);
    for page in [Page::Search, Page::Lock] {
        desk.scene.shell.open(page);
        chord(&mut desk, Some(PhysicalKey::Right));
        chord(&mut desk, Some(PhysicalKey::F11));
        assert_eq!(desk.scene.take_size_request(|_| true), None);
        assert_eq!(desk.scene.shell.page(), page);
    }
}

#[test]
fn the_old_picture_stays_until_the_new_one_is_whole_also_behind_a_lock() {
    for lock in [false, true] {
        let mut desk = Desk::new(1280, 720, 1);
        desk.arrow(PhysicalKey::Right);
        let old = desk.scene.windows[0].body;
        let (width, height) = desk.asked(0);
        desk.repaint();
        desk.bind(0);
        assert!(desk.scene.size_is_bound(0));
        // The app gets no pointer: the picture under it is of the old size.
        assert_eq!(desk.pointer(old.x + 9, old.y + 9, false, false), None);
        desk.draw(0, Rect::new(0, 0, width, height), NEW);
        let all = Rect::new(0, 0, 1280, 720);
        desk.damage.mark(all);
        desk.repaint();
        assert!(!desk.screen.contains(&NEW), "a part of the new picture");
        assert_eq!(desk.pixel(old.x + 100, old.y + 100), OLD);
        if lock {
            desk.scene.shell.open(Page::Lock);
        }
        desk.scene.finish_size(0, &mut desk.damage);
        desk.damage.mark(all);
        desk.repaint();
        assert_eq!(desk.screen.contains(&NEW), !lock);
        if lock {
            desk.scene.shell.open(Page::Desktop);
            desk.damage.mark(all);
            desk.repaint();
        }
        let new = desk.scene.windows[0].body;
        assert_eq!((new.width, new.height), (width, height));
        assert_eq!(desk.pixel(new.x + 3, new.y + 3), NEW);
        assert_eq!(desk.pointer(new.x + 9, new.y + 9, false, false), Some(0));
    }
}

#[test]
fn an_edge_is_dragged_with_an_outline_and_the_app_is_asked_once() {
    for (width, height, scale) in [(1280, 720, 1), (1600, 1000, 2)] {
        let mut desk = Desk::new(width, height, scale);
        desk.scene.select(1).unwrap();
        desk.damage.mark(Rect::new(0, 0, width, height));
        let s = scale as i32;
        let body = desk.scene.windows[1].body;
        let frame = desk.scene.frame(1);
        let (left, bottom) = (frame.x + s, frame.y + frame.height as i32 - s);
        let middle = frame.y + frame.height as i32 / 2;
        for (x, y, role) in [
            (left, middle, Role::ResizeEw),
            (frame.x + 100 * s, bottom, Role::ResizeNs),
            (left, bottom, Role::ResizeNesw),
            (left, frame.y + s, Role::ResizeNwse),
            (body.x + s, middle, Role::Default),
        ] {
            let inside = (role == Role::Default).then_some(1);
            assert_eq!(desk.pointer(x, y, false, false), inside);
            assert_eq!(desk.scene.own_pointer_role(), role);
        }
        assert_eq!(desk.pointer(left, bottom, true, true), None);
        for (dx, dy) in [(0, 0), (-90, -40), (-120, -30), (-64, -16)] {
            let at = (left + dx * s, bottom + dy * s);
            assert_eq!(desk.pointer(at.0, at.1, false, true), None);
            assert_eq!(desk.scene.take_size_request(|_| true), None);
            assert_eq!(desk.scene.own_pointer_role(), Role::ResizeNesw);
            desk.repaint();
        }
        assert_eq!(desk.scene.windows[1].body, body);
        desk.pointer(left - 64 * s, bottom - 16 * s, false, false);
        let size = desk.follow(1);
        desk.repaint();
        assert_eq!(size, (body.width + 64 * scale, body.height - 16 * scale));
        let now = desk.scene.windows[1].body;
        assert_eq!((now.x, now.y), (body.x - 64 * s, body.y));

        // Never smaller than an app can draw.
        let frame = desk.scene.frame(1);
        let right = frame.x + frame.width as i32 - s;
        desk.pointer(right, middle, true, true);
        desk.pointer(0, middle, false, true);
        desk.pointer(0, middle, false, false);
        assert_eq!(desk.follow(1).0, 320 * scale);
        assert_eq!(desk.scene.windows[1].body.x, now.x);
    }
}

#[test]
fn alt_f8_sizes_with_the_arrows_and_escape_keeps_the_old_size() {
    use PhysicalKey::{Down, Enter, Escape, Left, Right, F8};
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    let none = KeyboardModifiers::default();
    let mut desk = Desk::new(1280, 720, 1);
    let body = desk.scene.windows[0].body;
    for keep in [false, true] {
        desk.key(F8, alt);
        assert!(desk.scene.keyboard_size_is_active());
        for key in [
            Right,
            Right,
            Down,
            Left,
            PhysicalKey::Home,
            PhysicalKey::End,
        ] {
            desk.key(key, none);
            desk.repaint();
        }
        desk.key(if keep { Enter } else { Escape }, none);
        assert!(!desk.scene.keyboard_size_is_active());
        desk.repaint();
        assert_eq!(desk.scene.windows[0].body, body);
        if !keep {
            assert_eq!(desk.scene.take_size_request(|_| true), None);
        }
    }
    assert_eq!(desk.follow(0), (body.width + 16, body.height + 16));
}

fn at(now: u64, x: i32, y: i32, down: bool, changed: bool) -> (u64, Event) {
    let button = |on| MouseButtons::checked(u8::from(on)).unwrap();
    let input = MouseEvent {
        dx: 0,
        dy: 0,
        buttons: button(down),
        changed: button(changed),
        x_overflow: false,
        y_overflow: false,
    };
    let (x, y) = (x as u32, y as u32);
    (now, Event::Mouse { input, x, y })
}

fn timed_pointer(desk: &mut Desk, now: u64, x: i32, y: i32, down: bool, changed: bool) {
    let (_, event) = at(now, x, y, down, changed);
    desk.scene
        .accept_acknowledged_input(
            now,
            Some(event),
            &mut desk.damage,
            [&mut None, &mut None],
            &mut [],
            &mut Default::default(),
        )
        .unwrap();
    desk.pointer(x, y, changed && down, down);
}

#[test]
fn a_double_press_on_a_title_and_its_button_fill_the_desktop_and_go_back() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    let mut now = 1000;
    let mut press = |desk: &mut Desk, x, y, wait| {
        now += wait;
        for down in [true, false] {
            timed_pointer(desk, now, x, y, down, true);
        }
        desk.repaint();
    };
    let title = (normal.x + 200, normal.y - 20);
    press(&mut desk, title.0, title.1, 0);
    press(&mut desk, title.0, title.1, 60);
    assert_eq!(desk.scene.take_size_request(|_| true), None, "too slow");
    press(&mut desk, title.0 + 1, title.1, 20);
    assert_eq!(desk.follow(0).0, 1272);
    let full = desk.scene.windows[0].body;
    // One press on the title moves nothing.
    press(&mut desk, 300, full.y - 20, 500);
    assert_eq!(desk.scene.windows[0].body, full);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    let button = desk.scene.maximize_button(0);
    press(&mut desk, button.x + 9, button.y + 9, 500);
    desk.follow(0);
    assert_eq!(desk.scene.windows[0].body, normal);
}

#[test]
fn a_title_dragged_to_an_edge_gets_that_half_and_leaves_it_again() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    let from = (normal.x + 300, normal.y - 20);
    desk.pointer(from.0, from.1, true, true);
    desk.pointer(0, 300, false, true);
    desk.pointer(0, 300, false, false);
    assert_eq!(desk.follow(0).0, 632);
    desk.repaint();
    let half = desk.scene.windows[0].body;
    assert_eq!(desk.scene.frame(0).x, 0);
    desk.pointer(half.x + 300, half.y - 20, true, true);
    desk.pointer(half.x + 303, half.y - 20, false, true);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.pointer(half.x + 600, half.y + 40, false, true);
    assert_eq!(desk.follow(0), (normal.width, normal.height));
    desk.repaint();
    // The title stays under the pointer.
    let body = desk.scene.windows[0].body;
    assert!((body.x..body.x + body.width as i32).contains(&(half.x + 600)));
    assert_eq!(body.y - (half.y + 40), 20);
    desk.pointer(half.x + 600, half.y + 40, false, false);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
}

#[test]
fn a_refusal_an_end_and_a_full_store_keep_the_window() {
    let mut desk = Desk::new(1280, 720, 1);
    let body = desk.scene.windows[0].body;
    desk.arrow(PhysicalKey::Left);
    let epoch = desk.scene.windows[0].geometry.epoch;
    // Not before init was asked.
    assert_eq!(desk.scene.bind_size(0, epoch + RESIZE_EPOCH), None);
    desk.asked(0);
    desk.scene.refuse_size(0);
    desk.scene.refuse_size(99);
    assert_eq!(desk.scene.bind_size(0, epoch + RESIZE_EPOCH), None);
    // Several wishes before the app answers are one request with the last size.
    desk.arrow(PhysicalKey::Left);
    desk.asked(0);
    desk.arrow(PhysicalKey::Up);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    let geometry = desk.bind(0);
    assert!(u32::from(geometry.assigned.height) < 300);
    // A refusal that comes late changes nothing any more.
    desk.scene.refuse_size(0);
    assert!(desk.scene.size_is_bound(0));
    desk.scene.close_leaf(0, &mut desk.damage).unwrap();
    assert!(!desk.scene.size_is_bound(0));
    assert_eq!(desk.scene.windows[0].body, body);
    desk.repaint();

    // Without room in the store the window keeps its size.
    let mut desk = Desk::new(1920, 1080, 1);
    let body = desk.scene.windows[0].body;
    desk.scene.select(0).unwrap();
    desk.arrow(PhysicalKey::Up);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    assert_eq!(desk.scene.windows[0].body, body);
}

fn request(operation: wire::Operation, id: u64, epoch: u64, arg0: u64) -> [u8; wire::SIZE] {
    wire::Request {
        operation,
        id,
        epoch,
        arg0,
        arg1: 0,
    }
    .encode()
}

#[test]
fn what_belongs_to_the_old_epoch_is_dropped_on_the_same_channels() {
    use wire::Operation::{Ack, Peek};
    let key = |key| {
        Event::Key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: Default::default(),
        })
    };
    let mut queue = Queue::new(42, 1, 7).unwrap();
    let word = |reply: &[u8], at: usize| u64::from_le_bytes(reply[at..at + 8].try_into().unwrap());
    // A full queue, of which the first event is offered but not taken.
    queue.push(key(PhysicalKey::A)).unwrap();
    let offered = queue.handle(42, &request(Peek, 1, 7, 0)).unwrap();
    for n in 0..14 {
        let (_, event) = at(0, n, 5, n % 2 == 0, true);
        queue.push(event).unwrap();
    }
    queue.push(key(PhysicalKey::B)).unwrap();
    queue.renew();
    let later = 7 + RESIZE_EPOCH;
    let old = request(Ack, 2, 7, word(&offered, 48));
    assert!(queue.handle(42, &old).is_err());
    let mut keys = Vec::new();
    for id in 0..2 {
        let offer = queue
            .handle(42, &request(Peek, 2 * id + 1, later, 0))
            .unwrap();
        keys.push(word(&offer, 48));
        queue
            .handle(42, &request(Ack, 2 * id + 2, later, keys[id as usize]))
            .unwrap();
    }
    assert!(keys[0] < keys[1], "both keys, in order: {keys:?}");
    assert!(!queue.has_pending(), "no pointer of the old size is left");
    queue.cancel(CancelReason::FocusLost).unwrap();

    let mut desk = Desk::new(1280, 720, 1);
    desk.arrow(PhysicalKey::Left);
    desk.asked(0);
    let geometry = desk.bind(0);
    let mut surface = TrackedReceiver::new(42, geometry, 200).unwrap();
    let info = |epoch| {
        Header {
            operation: Operation::Info,
            request: 1,
            epoch,
            frame: 0,
            tile: 0,
            arg0: 0,
            arg1: 0,
        }
        .encode()
    };
    assert!(matches!(
        surface.accept(42, 1, &info(17)),
        Err(Error::Epoch)
    ));
    let current = info(17 + RESIZE_EPOCH);
    assert!(matches!(
        surface.accept(42, 1, &current),
        Ok(Action::Info(_))
    ));
    assert_eq!(current.len(), sur::HEADER);
}

#[test]
fn the_way_back_is_known_before_the_app_has_answered() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    // Not asked yet: nothing to ask any more.
    desk.arrow(PhysicalKey::Up);
    desk.arrow(PhysicalKey::Down);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    assert_eq!(desk.scene.windows[0].body, normal);
    // Asked: the app hears the last size.
    desk.arrow(PhysicalKey::Up);
    desk.asked(0);
    desk.arrow(PhysicalKey::Down);
    desk.bind(0);
    desk.fill(0, normal.width, normal.height);
    assert_eq!(desk.scene.windows[0].body, normal);
    desk.repaint();
    // Already drawing: the last wish follows, also from a place to the old size.
    desk.arrow(PhysicalKey::Left);
    let half = desk.asked(0);
    desk.bind(0);
    desk.arrow(PhysicalKey::Down);
    desk.arrow(PhysicalKey::Down);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.fill(0, half.0, half.1);
    desk.repaint();
    assert_eq!(desk.follow(0), (normal.width, normal.height));
    assert_eq!(desk.scene.windows[0].body, normal);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.repaint();
    // Without a whole picture on screen the app is not asked.
    desk.arrow(PhysicalKey::Up);
    assert_eq!(desk.scene.take_size_request(|i| i != 0), None);
    desk.follow(0);
}

#[test]
fn a_full_window_goes_back_while_another_one_has_grown() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    desk.arrow(PhysicalKey::Up);
    desk.follow(0);
    desk.scene.select(1).unwrap();
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    desk.key(PhysicalKey::F8, alt);
    desk.key(PhysicalKey::Down, KeyboardModifiers::default());
    desk.key(PhysicalKey::Enter, KeyboardModifiers::default());
    desk.follow(1);
    // Two full windows would leave no way back.
    desk.arrow(PhysicalKey::Up);
    desk.scene.compact(&mut desk.backing);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.scene.select(0).unwrap();
    desk.arrow(PhysicalKey::Down);
    assert_eq!(desk.follow(0), (normal.width, normal.height));
    assert_eq!(desk.scene.windows[0].body, normal);
    desk.is_all(0, NEW);
    desk.is_all(1, NEW);
    desk.repaint();
}

#[test]
fn two_windows_change_at_once_and_keep_their_own_pixels() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.arrow(PhysicalKey::Left);
    let first = desk.asked(0);
    desk.scene.select(1).unwrap();
    // The dock and the frames show another window in front.
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.arrow(PhysicalKey::Right);
    let second = desk.asked(1);
    // For a sign-in an app that never drew a whole frame does not count as drawn;
    // one that draws another size does, by its last whole picture.
    assert_eq!(desk.scene.shown_frame(0, None), None);
    assert_eq!(desk.scene.shown_frame(0, Some(7)), Some(7));
    desk.bind(0);
    desk.bind(1);
    assert_eq!(desk.scene.shown_frame(0, None), Some(1));
    // Half of the second is drawn when the first is finished and the store moves.
    let half = Rect::new(0, 0, second.0, second.1 / 16 * 8);
    desk.draw(1, half, NEW);
    desk.fill(0, first.0, first.1);
    desk.scene.compact(&mut desk.backing);
    desk.is_all(0, NEW);
    desk.is_all(1, OLD);
    let rest = desk.scene.windows[1].offset;
    desk.fill(1, second.0, second.1);
    assert_ne!(desk.scene.windows[1].offset, rest);
    desk.scene.compact(&mut desk.backing);
    desk.is_all(0, NEW);
    desk.is_all(1, NEW);
    desk.repaint();
}

#[test]
fn a_window_that_moves_during_a_change_stays_there() {
    let mut desk = Desk::new(1280, 720, 1);
    let first = desk.scene.windows[0].body;
    desk.arrow(PhysicalKey::Left);
    desk.asked(0);
    let geometry = desk.bind(0);
    let title = (first.x + 300, first.y - 20);
    desk.pointer(title.0, title.1, true, true);
    desk.pointer(title.0 + 40, title.1 + 10, false, true);
    desk.pointer(title.0 + 40, title.1 + 10, false, false);
    let (w, h) = (geometry.assigned.width, geometry.assigned.height);
    desk.fill(0, w.into(), h.into());
    let body = desk.scene.windows[0].body;
    assert_eq!((body.x, body.width), (first.x + 40, w.into()));
    desk.repaint();
    // An app that never answers keeps its size, but the window comes back.
    desk.arrow(PhysicalKey::Up);
    desk.asked(0);
    desk.scene.arrange(&mut desk.damage);
    let now = desk.scene.windows[0].body;
    assert_eq!((now.x, now.y), (first.x, first.y));
    assert_eq!((now.width, now.height), (body.width, body.height));
}

#[test]
fn an_app_gets_the_release_of_a_key_it_saw_pressed() {
    let mut desk = Desk::new(1280, 720, 1);
    let release = KeyboardEvent {
        key: PhysicalKey::Left,
        action: KeyAction::Release,
        modifiers: KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    };
    assert!(!desk.scene.palette_key(release, &mut desk.damage).unwrap());
    desk.arrow(PhysicalKey::Left);
    desk.follow(0);
}

#[test]
fn the_board_for_an_app_draws_only_what_it_marks() {
    use nieuw_os_window_session::{keyboard::Key, scene::sem1};
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.shell.open(Page::Desktop);
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.scene.settle_board(false, &mut desk.damage);
    desk.repaint();
    let mut nodes = [ui_core::semantics::Node::default(); sem1::MAX_SHELL_NODES];
    let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
    let button = nodes[..count].iter().find(|n| n.id == sem1::KEYBOARD);
    let at = button.unwrap().bounds;
    let tap = |desk: &mut Desk, x: u32, y: u32| {
        for held in [true, false] {
            let scene = &mut desk.scene;
            let before = (false, scene.shell.hidden, scene.shell_bounds());
            let effect = scene.shell.mouse((x, y), held, held, 1280, 720, 1);
            if effect.changed {
                match scene.shell.pressed_key_bounds(1280, 720, 1) {
                    Some(key) => desk.damage.mark(key),
                    None => scene.mark_shell_damage(before, &mut desk.damage),
                }
            }
            scene.update_pointer(x, y, &mut desk.damage);
            scene.settle_board(false, &mut desk.damage);
            desk.repaint();
        }
    };
    tap(&mut desk, at.x + 4, at.y + 4);
    for key in [Key::Text('a'), Key::Shift, Key::Numbers, Key::Hide] {
        let board = desk.scene.shell.keyboard(1280, 720, 1).unwrap();
        let (_, cap) = board.keys().find(|(k, _)| *k == key).unwrap();
        tap(&mut desk, cap.x as u32 + 9, cap.y as u32 + 9);
    }
    assert!(desk.scene.shell.keyboard(1280, 720, 1).is_none());
}

/// Opens the window menu and presses its third row.
fn beside(desk: &mut Desk) {
    assert!(try_beside(desk));
}

fn try_beside(desk: &mut Desk) -> bool {
    use nieuw_os_window_session::scene::sem1;
    use ui_core::semantics::{Node, States};

    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    desk.key(PhysicalKey::Space, alt);
    let none = KeyboardModifiers::default();
    desk.key(PhysicalKey::Down, none);
    desk.key(PhysicalKey::Down, none);
    let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
    let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
    let choice = nodes[..count]
        .iter()
        .find(|n| n.id == sem1::WINDOW_MENU_ITEM + 2)
        .unwrap();
    assert!(choice.states.contains(States::FOCUSED));
    let enabled = choice.states.contains(States::ENABLED);
    assert!(choice.description.is_some());
    desk.key(PhysicalKey::Enter, none);
    assert_eq!(desk.scene.window_menu_is_open(), !enabled);
    if !enabled {
        assert_eq!(desk.scene.take_size_request(|_| true), None);
        desk.key(PhysicalKey::Escape, none);
    }
    assert!(!desk.scene.window_menu_is_open());
    enabled
}
/// Both apps draw what they were asked, in any order and as room allows.
fn settle(desk: &mut Desk) {
    for _ in 0..8 {
        desk.scene.compact(&mut desk.backing);
        let Some(message) = desk.scene.take_size_request(|_| true) else {
            break;
        };
        let word = |at: usize| u32::from(u16::from_le_bytes([message[at], message[at + 1]]));
        desk.bind(message[1].into());
        desk.fill(message[1].into(), word(2), word(4));
    }
    desk.repaint();
}
/// The frames touch, and together they fill the desktop.
#[track_caller]
fn fill_the_desktop(desk: &Desk, first: usize, second: usize, above: bool) {
    let (a, b) = (desk.scene.frame(first), desk.scene.frame(second));
    if above {
        assert_eq!((a.x, a.width), (b.x, b.width));
        assert_eq!((a.width, a.y + a.height as i32), (desk.scene.width, b.y));
        assert_eq!(b.y + b.height as i32, desk.scene.dock().y);
    } else {
        assert_eq!((a.y, a.height), (b.y, b.height));
        assert_eq!((a.x, a.x + a.width as i32), (0, b.x));
        assert_eq!(b.x + b.width as i32, desk.scene.width as i32);
    }
    for index in [first, second] {
        desk.frame_is_on_the_desktop(index);
        let window = desk.scene.windows[index];
        assert!(window.body.width >= 320 * desk.scene.scale);
        assert!(window.body.height >= 240 * desk.scene.scale);
    }
}

#[test]
fn swap_completes_before_a_later_maximize_can_be_refused() {
    use PhysicalKey::{Down, Enter, Right, Space, F11, F8};
    let mut desk = Desk::new(1280, 720, 1);
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    let none = KeyboardModifiers::default();
    beside(&mut desk);
    settle(&mut desk);
    desk.key(F8, alt);
    desk.key(Right, none);
    desk.key(Enter, none);
    settle(&mut desk);
    let original = [0, 1].map(|i| desk.scene.frame(i));
    desk.scene.select(0).unwrap();
    desk.key(Space, alt);
    for key in [Down, Down, Down, Enter] {
        desk.key(key, none);
    }
    desk.follow(0);
    let (w, h) = desk.asked(1);
    desk.bind(1);
    desk.arrow(F11);
    desk.fill(1, w, h);
    desk.asked(0);
    desk.scene.refuse_size(0);
    settle(&mut desk);
    assert_eq!([1, 0].map(|i| desk.scene.frame(i)), original);
}

#[test]
fn refused_swap_restores_both_halves_and_retirement_dismisses_the_choice() {
    use PhysicalKey::{Down, Enter, Right, Space, F8};
    let mut desk = Desk::new(1280, 720, 1);
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    let none = KeyboardModifiers::default();
    beside(&mut desk);
    settle(&mut desk);
    desk.key(F8, alt);
    desk.key(Right, none);
    desk.key(Enter, none);
    settle(&mut desk);
    let original = [0, 1].map(|i| desk.scene.frame(i));
    assert!(original[0].width > original[1].width);
    for refuse in [0, 1] {
        desk.key(Space, alt);
        for key in [Down, Down, Down, Enter] {
            desk.key(key, none);
        }
        if refuse == 1 {
            desk.follow(0);
        }
        desk.asked(refuse);
        desk.scene.refuse_size(refuse);
        settle(&mut desk);
        assert_eq!([0, 1].map(|i| desk.scene.frame(i)), original);
        assert_eq!(desk.scene.take_size_request(|_| true), None);
    }
    desk.scene.select(0).unwrap();
    desk.key(Space, alt);
    assert!(desk.scene.window_menu_is_open());
    desk.scene.retire_leaf(1, &mut desk.damage).unwrap();
    assert!(!desk.scene.window_menu_is_open());
}

#[test]
fn window_menu_swaps_the_pair_and_back_without_moving_the_divider() {
    use PhysicalKey::{Down, Enter, Right, Space, F8};
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    let none = KeyboardModifiers::default();
    for (width, above, count) in [
        (1280, false, 2),
        (1280, true, 2),
        (1281, false, 2),
        (1280, false, 5),
    ] {
        let mut desk = Desk::with_epochs(width, 720, 1, &[17, 29, 31, 37, 41][..count]);
        desk.scene.select(1).unwrap();
        desk.scene.select(0).unwrap();
        for _ in 0..=u32::from(above) {
            beside(&mut desk);
            settle(&mut desk);
        }
        let centre = desk.scene.frame(1);
        for focus in [0, 1] {
            desk.scene.select(focus).unwrap();
            desk.damage.mark(Rect::new(0, 0, width, 720));
            if focus == 1 {
                desk.key(F8, alt);
                desk.key(Right, none);
                desk.key(Enter, none);
                settle(&mut desk);
                assert_ne!(desk.scene.frame(1), centre);
            }
            fill_the_desktop(&desk, 0, 1, above);
            let original = [0, 1].map(|i| desk.scene.frame(i));
            for order in [[1, 0], [0, 1]] {
                let epochs = [0, 1].map(|i| desk.scene.windows[i].geometry.epoch);
                desk.key(Space, alt);
                for key in [Down, Down, Down, Enter] {
                    desk.key(key, none);
                }
                assert!(!desk.scene.window_menu_is_open());
                settle(&mut desk);
                assert_eq!(desk.scene.focused, focus);
                assert_eq!(order.map(|i| desk.scene.frame(i)), original);
                for (i, before) in epochs.into_iter().enumerate() {
                    let after = desk.scene.windows[i].geometry.epoch;
                    assert!(after == before || after == before + RESIZE_EPOCH);
                }
            }
        }
    }
}

#[test]
fn the_window_menu_puts_two_windows_beside_and_above_each_other() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = [0, 1].map(|i| desk.scene.windows[i].body);
    desk.scene.select(1).unwrap();
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    for above in [false, true, false] {
        beside(&mut desk);
        settle(&mut desk);
        fill_the_desktop(&desk, 1, 0, above);
        assert_eq!(desk.scene.focused, 1);
    }
    // Both have their old size back.
    for index in [0, 1] {
        desk.scene.select(index).unwrap();
        desk.damage.mark(Rect::new(0, 0, 1280, 720));
        // A quarter, all of the desktop and the size from before.
        for key in [PhysicalKey::Up, PhysicalKey::Up, PhysicalKey::Down] {
            desk.arrow(key);
        }
        settle(&mut desk);
        assert_eq!(desk.scene.windows[index].body, normal[index]);
    }
}
#[test]
fn two_windows_without_room_for_both_stay_as_they_are() {
    // The pictures of two halves do not fit in the store at double size.
    let mut desk = Desk::new(1600, 1000, 2);
    let before = [0, 1].map(|i| desk.scene.windows[i].body);
    let focused = desk.scene.focused;
    assert!(!try_beside(&mut desk));
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    assert_eq!([0, 1].map(|i| desk.scene.windows[i].body), before);
    assert_eq!(desk.scene.focused, focused);
}
#[test]
fn double_click_on_the_shared_divider_centres_it_only_on_release() {
    for above in [false, true] {
        let mut desk = Desk::new(1280, 720, 1);
        for _ in 0..=u32::from(above) {
            beside(&mut desk);
            settle(&mut desk);
        }
        let line = |desk: &Desk| {
            let frame = desk.scene.frame(1);
            if above {
                frame.y
            } else {
                frame.x
            }
        };
        let centre = line(&desk);
        let gesture = |desk: &mut Desk, now, delta| {
            let point = |p| if above { (300, p) } else { (p, 500) };
            let from = line(desk);
            let (x, y) = point(from);
            timed_pointer(desk, now, x, y, true, true);
            let (x, y) = point(from + delta);
            if delta != 0 {
                timed_pointer(desk, now + 1, x, y, true, false);
            }
            assert_eq!(desk.scene.take_size_request(|_| true), None);
            timed_pointer(desk, now + 2, x, y, false, true);
        };
        gesture(&mut desk, 1000, -12);
        settle(&mut desk);
        assert_eq!(line(&desk), centre - 12);
        for now in [1100, 1200, 1220] {
            if now == 1220 {
                desk.scene.cancel_pointer();
            }
            gesture(&mut desk, now, 0);
            assert_eq!(desk.scene.take_size_request(|_| true), None);
        }
        // Dragging on the second press moves the divider instead of resetting it.
        gesture(&mut desk, 1240, 8);
        settle(&mut desk);
        assert_eq!(line(&desk), centre - 4);
        gesture(&mut desk, 1400, 0);
        assert_eq!(desk.scene.take_size_request(|_| true), None);
        gesture(&mut desk, 1420, 0);
        settle(&mut desk);
        assert_eq!(line(&desk), centre);
        fill_the_desktop(&desk, 0, 1, above);
    }
}

#[test]
fn the_line_between_two_windows_sizes_both_once() {
    check_divider(1280, 720);
}

#[test]
fn odd_desktop_has_no_gap_after_moving_the_divider() {
    check_divider(1281, 721);

    // Two full halves exceed the store at 2×, but a corner still fits.
    let mut desk = Desk::new(1601, 1001, 2);
    let body = desk.scene.windows[0].body;
    desk.pointer(body.x + 300, body.y - 20, true, true);
    desk.pointer(1600, 1000, false, true);
    desk.pointer(1600, 1000, false, false);
    settle(&mut desk);
    let frame = desk.scene.frame(0);
    assert_eq!((frame.x, frame.width), (800, 801));
    assert_eq!(frame.y + frame.height as i32, desk.scene.dock().y);
}

fn check_divider(width: u32, height: u32) {
    for (above, focus) in [(false, 1), (false, 0), (true, 1)] {
        let mut desk = Desk::new(width, height, 1);
        desk.scene.select(1).unwrap();
        desk.damage.mark(Rect::new(0, 0, width, height));
        for _ in 0..=u32::from(above) {
            beside(&mut desk);
            settle(&mut desk);
        }
        desk.scene.select(focus).unwrap();
        desk.damage.mark(Rect::new(0, 0, width, height));
        let line = |desk: &Desk| {
            let f = desk.scene.frame(0);
            if above {
                f.y
            } else {
                f.x
            }
        };
        let start = line(&desk);
        fill_the_desktop(&desk, 1, 0, above);
        if !above {
            assert_eq!(start, (width / 2) as i32);
        }
        let far = height as i32 - 100;
        let at = |line: i32| if above { (300, line) } else { (line, far) };
        for (to, moves) in [(60, true), (-9_000, true), (9_000, true), (0, true)] {
            let from = line(&desk);
            let (x, y) = at(from);
            assert_eq!(desk.pointer(x, y, false, false), None);
            let role = if above {
                Role::ResizeNs
            } else {
                Role::ResizeEw
            };
            assert_eq!(desk.scene.own_pointer_role(), role, "{above} {focus} {to}");
            desk.pointer(x, y, true, true);
            let to = if to == 0 { start } else { from + to };
            let (x, y) = at(to.clamp(0, width.min(height) as i32 * 2));
            let (x, y) = (x.clamp(0, width as i32 - 1), y.clamp(0, height as i32 - 1));
            desk.pointer(x, y, false, true);
            desk.repaint();
            assert_eq!(desk.scene.take_size_request(|_| true), None);
            desk.pointer(x, y, false, false);
            settle(&mut desk);
            fill_the_desktop(&desk, 1, 0, above);
            assert_eq!(line(&desk) != from, moves, "{above} {from} {to}");
        }
        assert_eq!(line(&desk), start);
    }
}

#[test]
fn alt_f8_moves_the_line_from_both_sides_and_escape_leaves_it() {
    let mut desk = Desk::new(1280, 720, 1);
    beside(&mut desk);
    settle(&mut desk);
    let line = |desk: &Desk| desk.scene.frame(1).x;
    let start = line(&desk);
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    for focus in [0, 1] {
        desk.scene.select(focus).unwrap();
        desk.damage.mark(Rect::new(0, 0, 1280, 720));
        for end in [PhysicalKey::Escape, PhysicalKey::Enter] {
            let from = line(&desk);
            desk.key(PhysicalKey::F8, alt);
            for _ in 0..2 {
                desk.key(PhysicalKey::Right, KeyboardModifiers::default());
            }
            desk.repaint();
            desk.key(end, KeyboardModifiers::default());
            settle(&mut desk);
            assert_eq!(line(&desk) > from, end == PhysicalKey::Enter);
            fill_the_desktop(&desk, 0, 1, false);
        }
    }
    assert!(line(&desk) > start);
    // A window alone at its half gets the half again, and leaves nothing of the line.
    desk.scene.minimize(0, &mut desk.damage).unwrap();
    desk.repaint();
    assert!(!try_beside(&mut desk));
    assert_eq!(
        desk.scene.take_size_request(|_| true),
        None,
        "no second window"
    );
}

#[test]
fn alt_f8_divider_steps_and_limits_work_from_either_window() {
    check_divider_keys(Desk::new(1280, 720, 1), &[false, true]);
}

#[test]
fn alt_f8_divider_reaches_both_limits_with_five_apps() {
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 31, 37, 41]);
    desk.scene.select(1).unwrap();
    desk.scene.select(0).unwrap();
    check_divider_keys(desk, &[false]);
}

#[test]
fn alt_f8_divider_keeps_files_unchanged_when_calculator_cannot_shrink() {
    use PhysicalKey::{End, Enter, Home, F8};
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 31, 37, 41]);
    desk.scene.select(1).unwrap();
    desk.scene.select(0).unwrap();
    beside(&mut desk);
    settle(&mut desk);
    let move_to = |desk: &mut Desk, key| {
        desk.key(
            F8,
            KeyboardModifiers {
                left_alt: true,
                ..Default::default()
            },
        );
        desk.key(key, KeyboardModifiers::default());
        desk.key(Enter, KeyboardModifiers::default());
    };
    move_to(&mut desk, Home);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(1).x, 384);
    move_to(&mut desk, End);
    assert_eq!(desk.scene.coming_body(1).width, 1280 - 896 - 8);
    desk.scene.compact(&mut desk.backing);
    assert_eq!(desk.scene.take_size_request(|i| i != 1), None);
    assert_eq!(desk.asked(1).0, 1280 - 896 - 8);
    desk.scene.refuse_size(1);
    desk.scene.compact(&mut desk.backing);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.repaint();
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    assert_eq!(desk.scene.frame(1).x, 384);
    fill_the_desktop(&desk, 0, 1, false);
    for i in 0..5 {
        assert_eq!(desk.scene.coming_body(i), desk.scene.windows[i].body);
        desk.is_all(i, if i < 2 { NEW } else { OLD });
    }
    move_to(&mut desk, PhysicalKey::Right);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(1).x, 448);

    // Refusal after the first commit must restore the smaller peer too.
    move_to(&mut desk, End);
    desk.follow(1);
    desk.asked(0);
    desk.scene.refuse_size(0);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(1).x, 448);
    fill_the_desktop(&desk, 0, 1, false);
}

fn check_divider_keys(mut desk: Desk, orientations: &[bool]) {
    use PhysicalKey::{End, Enter, Escape, Home, Left, Right, F8};
    let alt = KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    };
    let shift = KeyboardModifiers {
        left_shift: true,
        ..Default::default()
    };
    let none = KeyboardModifiers::default();
    for &above in orientations {
        beside(&mut desk);
        settle(&mut desk);
        let line = |desk: &Desk| {
            let frame = desk.scene.frame(1);
            if above {
                frame.y
            } else {
                frame.x
            }
        };
        let middle = line(&desk);
        let (limit, step) = if above {
            let top = desk.scene.frame(0);
            let extent = desk.scene.dock().y - top.y;
            (
                desk.scene.windows[0].body.height as i32 - 240,
                (extent + 10) / 20,
            )
        } else {
            assert_eq!(middle, 640);
            (256, 64)
        };
        for focus in [0, 1] {
            desk.scene.select(focus).unwrap();
            for (key, end, expected) in [
                (Home, Enter, middle - limit),
                (End, Escape, middle - limit),
                (Right, Enter, middle - limit + step),
                (End, Enter, middle + limit),
            ] {
                desk.key(F8, alt);
                desk.key(key, none);
                desk.key(end, none);
                settle(&mut desk);
                assert_eq!(line(&desk), expected);
                fill_the_desktop(&desk, 0, 1, above);
            }
            desk.key(F8, alt);
            desk.key(Left, shift);
            desk.key(Enter, none);
            settle(&mut desk);
            assert_eq!(line(&desk), middle + limit - 1);
        }
    }
}

#[test]
fn a_locked_desktop_keeps_the_line() {
    let mut desk = Desk::new(1280, 720, 1);
    beside(&mut desk);
    settle(&mut desk);
    let x = desk.scene.frame(1).x;
    desk.scene.shell.open(Page::Lock);
    desk.pointer(x, 400, true, true);
    desk.pointer(x + 90, 400, false, true);
    desk.pointer(x + 90, 400, false, false);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    assert_eq!(desk.scene.frame(1).x, x);
}
#[test]
fn a_large_window_in_a_corner_gets_its_own_size_back() {
    let mut desk = Desk::new(1920, 1080, 1);
    let frame = desk.scene.frame(0);
    let (x, y) = (
        frame.x + frame.width as i32 - 1,
        frame.y + frame.height as i32 - 1,
    );
    let body = desk.scene.windows[0].body;
    desk.pointer(x, y, true, true);
    let to = (x + 1100 - body.width as i32, y + 700 - body.height as i32);
    desk.pointer(to.0, to.1, false, true);
    desk.pointer(to.0, to.1, false, false);
    assert_eq!(desk.follow(0), (1100, 700));
    desk.repaint();
    let large = desk.scene.windows[0].body;
    let title = (large.x + 300, large.y - 20);
    desk.pointer(title.0, title.1, true, true);
    desk.pointer(0, 1000, false, true);
    desk.pointer(0, 1000, false, false);
    assert!(desk.follow(0).0 < 1100);
    desk.repaint();
    desk.arrow(PhysicalKey::Down);
    assert_eq!(desk.follow(0), (1100, 700));
}
#[test]
fn a_full_store_never_leaves_the_line_half_moved() {
    let mut kept = 0;
    for (width, height) in [(1366, 768), (1440, 900), (1600, 900), (1920, 1080)] {
        let mut desk = Desk::new(width, height, 1);
        let before = [0, 1].map(|i| desk.scene.windows[i].body);
        let enabled = try_beside(&mut desk);
        settle(&mut desk);
        if !enabled {
            assert_eq!([0, 1].map(|i| desk.scene.windows[i].body), before);
            continue;
        }
        fill_the_desktop(&desk, 0, 1, false);
        for by in [40, 200, 400, -700] {
            let line = desk.scene.frame(1).x;
            let y = height as i32 / 2;
            desk.pointer(line, y, true, true);
            desk.pointer(line + by, y, false, true);
            desk.pointer(line + by, y, false, false);
            settle(&mut desk);
            fill_the_desktop(&desk, 0, 1, false);
            kept += u32::from(desk.scene.frame(1).x == line);
        }
    }
    assert!(kept > 0, "no display here fills the store");
}
#[test]
fn a_stopped_window_does_not_hold_the_line() {
    let mut desk = Desk::new(1280, 720, 1);
    beside(&mut desk);
    settle(&mut desk);
    let line = desk.scene.frame(1).x;
    desk.pointer(line, 400, true, true);
    desk.pointer(line + 100, 400, false, true);
    desk.pointer(line + 100, 400, false, false);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(1).x, line + 100);
    desk.scene.retire_leaf(1, &mut desk.damage).unwrap();
    desk.repaint();
    desk.scene.select(0).unwrap();
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.arrow(PhysicalKey::Left);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(0).width as i32, line);
}

#[test]
fn an_app_that_opens_again_stands_at_the_line_as_it_is_now() {
    let mut desk = Desk::new(1280, 720, 1);
    beside(&mut desk);
    settle(&mut desk);
    let line = desk.scene.frame(1).x;
    desk.pointer(line, 400, true, true);
    desk.pointer(line + 100, 400, false, true);
    desk.pointer(line + 100, 400, false, false);
    settle(&mut desk);
    desk.scene.close_leaf(1, &mut desk.damage).unwrap();
    desk.scene.select(0).unwrap();
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.arrow(PhysicalKey::Left);
    settle(&mut desk);
    assert_eq!(desk.scene.frame(0).width as i32, line);
    desk.scene.ask_open(1);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
    desk.scene
        .reopen(1, 90, &mut desk.backing, &mut desk.damage)
        .unwrap();
    settle(&mut desk);
    fill_the_desktop(&desk, 0, 1, false);
}

#[test]
fn reopening_a_full_window_keeps_its_previous_tile() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.select(1).unwrap();
    desk.arrow(PhysicalKey::Right);
    desk.follow(1);
    let tile = desk.scene.windows[1].body;
    let modifiers = KeyboardModifiers {
        left_super: true,
        ..Default::default()
    };
    desk.key(PhysicalKey::F11, modifiers);
    desk.follow(1);
    desk.scene.close_leaf(1, &mut desk.damage).unwrap();
    desk.scene.ask_open(1);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
    desk.scene
        .reopen(1, 90, &mut desk.backing, &mut desk.damage)
        .unwrap();
    desk.follow(1);
    assert_eq!(desk.scene.frame(1).width, 1280);
    desk.key(PhysicalKey::F11, modifiers);
    desk.follow(1);
    assert_eq!(desk.scene.windows[1].body, tile);
}

#[test]
fn sheets_and_diagnostics_handle_resize_but_photos_and_downloads_do_not() {
    use nieuw_os_window_session::{apps::APP_SLOTS, window_size::resizable};
    assert_eq!(APP_SLOTS[3].id, "tabellen");
    assert!(resizable(3));
    assert_eq!(APP_SLOTS[4].id, "diagnostiek");
    assert!(resizable(4));
    for slot in [2, 5, 6, 7, usize::MAX] {
        assert!(!resizable(slot));
    }
}

fn confirmed_size(desk: &mut Desk, percent: u16) {
    use nieuw_os_settings_core::{Settings, Theme};
    use nieuw_os_settings_volume_example::{encode, proto};
    let shell = &mut desk.scene.shell;
    shell.connect_settings(31, 1, 100, 0);
    let mut reply = shell.take_settings_request().unwrap();
    let value = encode(Settings::new(Theme::Dark, percent, false).unwrap());
    reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
    reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
    reply[32..40].copy_from_slice(&value.to_le_bytes());
    assert!(shell.settings_reply(31, 0, proto::TAG, &reply));
    assert_eq!(shell.text_percent(), percent);
}

#[test]
fn windows_grow_with_the_text_and_go_back_exactly() {
    let step = |desk: &mut Desk, percent| {
        confirmed_size(desk, percent);
        desk.scene.settle_board(false, &mut desk.damage);
    };
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 1), (1920, 1080, 2)] {
        let mut desk = Desk::new(width, height, scale);
        let first = [0, 1].map(|index| desk.scene.windows[index].body);
        for (percent, wide) in [(150, 480), (200, 640), (125, 400), (100, 320)] {
            step(&mut desk, percent);
            settle(&mut desk);
            let bodies = [0, 1].map(|index| desk.scene.windows[index].body);
            // The backing store has no room for every step on the largest screen.
            let calculator = bodies[1].width;
            assert!(calculator >= first[1].width && calculator <= wide * scale);
            if (width, scale) == (1280, 1) {
                assert_eq!(calculator, wide, "{percent}");
            }
            assert!(bodies[0].width >= first[0].width && bodies[0].height >= first[0].height);
            for index in [0, 1] {
                desk.frame_is_on_the_desktop(index);
            }
            step(&mut desk, percent);
            assert_eq!(desk.scene.take_size_request(|_| true), None, "once");
        }
        assert_eq!([0, 1].map(|index| desk.scene.windows[index].body), first);
    }
}
#[test]
fn a_window_in_a_half_stays_there_when_the_text_grows() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.select(1).unwrap();
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.arrow(PhysicalKey::Left);
    let half = desk.follow(1);
    confirmed_size(&mut desk, 200);
    desk.scene.settle_board(false, &mut desk.damage);
    assert_eq!(desk.scene.coming_body(1), desk.scene.windows[1].body);
    assert_eq!(half.0, desk.scene.windows[1].body.width);
}

#[test]
fn closing_a_window_frees_room_for_the_requested_text_size() {
    let mut desk = Desk::new(1920, 1080, 2);
    confirmed_size(&mut desk, 200);
    let ask = |desk: &mut Desk| {
        desk.scene.settle_board(false, &mut desk.damage);
        settle(desk);
        desk.scene.windows[1].body
    };
    let initial = ask(&mut desk);
    assert_eq!(ask(&mut desk), initial);
    desk.scene.select(1).unwrap();
    let (x, y) = (initial.x + 240, initial.y - 40);
    desk.pointer(x, y, true, true);
    desk.pointer(x - 64, y, false, true);
    desk.pointer(x - 64, y, false, false);
    assert_eq!(desk.scene.windows[1].body.x, initial.x - 64);
    desk.scene.close_leaf(0, &mut desk.damage).unwrap();
    let grown = ask(&mut desk);
    assert!(grown.width > initial.width, "{initial:?} -> {grown:?}");
    assert_eq!(ask(&mut desk), grown);
}

#[test]
fn stepping_through_text_sizes_leaves_room_for_calculator() {
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65, 77]);
    let bodies = |desk: &Desk| [0, 1, 3, 4].map(|i| desk.scene.windows[i].body);
    let initial = bodies(&desk);
    let apply = |desk: &mut Desk, percent| {
        confirmed_size(desk, percent);
        for _ in 0..2 {
            desk.scene.settle_board(false, &mut desk.damage);
            settle(desk);
        }
        desk.scene.settle_board(false, &mut desk.damage);
        assert_eq!(desk.scene.take_size_request(|_| true), None);
    };
    apply(&mut desk, 200);
    let cold = bodies(&desk);
    assert_eq!(cold[1].width, 640);
    assert!(cold[2].width >= 640 && cold[2].height >= 366, "{cold:?}");
    assert_eq!(cold[0], initial[0]);
    for percent in [100, 125, 150, 200] {
        apply(&mut desk, percent);
    }
    assert_eq!(bodies(&desk), cold);
    apply(&mut desk, 100);
    assert_eq!(bodies(&desk), initial);
}

#[test]
fn reopening_a_window_applies_the_text_size_only_once() {
    check_reopened_size(false);
    check_reopened_size(true);
}

fn check_reopened_size(pending: bool) {
    let mut desk = Desk::new(1280, 720, 1);
    let initial = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 125);
    desk.scene.settle_board(false, &mut desk.damage);
    let grown = desk.scene.coming_body(1);
    if pending {
        desk.asked(1);
    } else {
        settle(&mut desk);
    }
    assert_eq!(grown.width, 400);

    reopen_calculator(&mut desk);
    settle(&mut desk);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body, grown);

    confirmed_size(&mut desk, 100);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body, initial);
}

fn reopen_calculator(desk: &mut Desk) {
    desk.scene.close_leaf(1, &mut desk.damage).unwrap();
    desk.scene.ask_open(1);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
    desk.scene
        .reopen(1, 90, &mut desk.backing, &mut desk.damage)
        .unwrap();
}

#[test]
fn refused_restore_does_not_scale_from_a_size_that_never_appeared() {
    let mut desk = Desk::new(1280, 720, 1);
    let initial = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 125);
    desk.scene.settle_board(false, &mut desk.damage);
    desk.asked(1);
    reopen_calculator(&mut desk);
    desk.asked(1);
    desk.scene.refuse_size(1);
    desk.scene.settle_board(false, &mut desk.damage);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    confirmed_size(&mut desk, 150);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body.width, initial.width * 3 / 2);
}

#[test]
fn moving_a_height_limited_window_preserves_its_original_size() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.select(1).unwrap();
    let original = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 200);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    let large = desk.scene.windows[1].body;
    assert!(large.height < original.height * 2);
    let (x, y) = (large.x + 120, large.y - 20);
    desk.pointer(x, y, true, true);
    desk.pointer(x - 64, y, false, true);
    desk.pointer(x - 64, y, false, false);
    let moved = desk.scene.windows[1].body;
    assert_eq!(moved.x, large.x - 64);
    confirmed_size(&mut desk, 100);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    let restored = desk.scene.windows[1].body;
    assert_eq!(restored.x, moved.x);
    assert_eq!(
        (restored.width, restored.height),
        (original.width, original.height)
    );
}

#[test]
fn refused_growth_keeps_the_original_dimensions() {
    let mut desk = Desk::new(1280, 720, 1);
    let initial = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 200);
    desk.scene.settle_board(false, &mut desk.damage);
    desk.asked(1);
    desk.scene.refuse_size(1);
    desk.scene.settle_board(false, &mut desk.damage);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    confirmed_size(&mut desk, 125);
    desk.scene.settle_board(false, &mut desk.damage);
    assert_eq!(desk.asked(1).0, 400);
    desk.scene.refuse_size(1);
    confirmed_size(&mut desk, 100);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body, initial);
}

#[test]
fn growth_leaves_room_for_the_current_picture_until_the_new_one_arrives() {
    let mut desk = Desk::new(1920, 1080, 1);
    desk.scene.close_leaf(0, &mut desk.damage).unwrap();
    desk.scene.select(1).unwrap();
    let frame = desk.scene.frame(1);
    let body = desk.scene.windows[1].body;
    let (x, y) = (frame.x + 1, frame.y + frame.height as i32 - 1);
    desk.pointer(x, y, true, true);
    let at = (x + body.width as i32 - 1000, y + 600 - body.height as i32);
    desk.pointer(at.0, at.1, false, true);
    desk.pointer(at.0, at.1, false, false);
    settle(&mut desk);
    let now = desk.scene.windows[1].body;
    assert_eq!((now.width, now.height), (1000, 600));
    confirmed_size(&mut desk, 150);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    let grown = desk.scene.windows[1].body;
    assert_eq!((grown.width, grown.height), (1250, 750));
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body, grown);
}

#[test]
fn maximizing_before_the_text_resize_binds_retains_the_original_size() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.select(1).unwrap();
    let original = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 125);
    desk.scene.settle_board(false, &mut desk.damage);
    let grown = desk.asked(1);
    desk.arrow(PhysicalKey::Up);
    let full = desk.scene.coming_body(1);
    assert!(full.width > grown.0);
    desk.bind(1);
    desk.fill(1, full.width, full.height);
    desk.arrow(PhysicalKey::Down);
    settle(&mut desk);
    let normal = desk.scene.windows[1].body;
    assert_eq!((normal.width, normal.height), grown);
    confirmed_size(&mut desk, 100);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    assert_eq!(desk.scene.windows[1].body, original);
}

#[test]
fn automatic_text_growth_leaves_room_to_reopen_calculator() {
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65, 77]);
    let initial = desk.scene.windows[1].body;
    confirmed_size(&mut desk, 200);
    let apply = |desk: &mut Desk| {
        for _ in 0..3 {
            desk.scene.settle_board(false, &mut desk.damage);
            settle(desk);
        }
    };
    apply(&mut desk);
    let large = desk.scene.windows[1].body;
    desk.scene.close_leaf(1, &mut desk.damage).unwrap();
    apply(&mut desk);
    desk.scene.ask_open(1);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
    apply(&mut desk);
    desk.scene
        .reopen(1, 90, &mut desk.backing, &mut desk.damage)
        .unwrap();
    apply(&mut desk);
    assert_eq!(desk.scene.windows[1].body, large);
    confirmed_size(&mut desk, 100);
    apply(&mut desk);
    assert_eq!(desk.scene.windows[1].body, initial);
}

#[test]
fn text_growth_keeps_the_exchange_buffer_for_a_closed_calculator() {
    let mut desk = Desk::with_epochs(1920, 1080, 1, &[17, 29, 41, 53, 65]);
    for index in [0, 1] {
        desk.scene.close_leaf(index, &mut desk.damage).unwrap();
    }
    desk.scene.select(3).unwrap();
    let frame = desk.scene.frame(3);
    let body = desk.scene.windows[3].body;
    let (x, y) = (
        frame.x + frame.width as i32 - 1,
        frame.y + frame.height as i32 - 1,
    );
    desk.pointer(x, y, true, true);
    let at = (x + 750 - body.width as i32, y + 400 - body.height as i32);
    desk.pointer(at.0, at.1, false, true);
    desk.pointer(at.0, at.1, false, false);
    settle(&mut desk);
    let sized = desk.scene.windows[3].body;
    assert_eq!((sized.width, sized.height), (750, 400));
    confirmed_size(&mut desk, 200);
    desk.scene.settle_board(false, &mut desk.damage);
    settle(&mut desk);
    desk.scene.ask_open(1);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
}

#[test]
fn large_text_distinguishes_restart_refusals_in_the_window() {
    for scale in [1, 2] {
        let mut desk = Desk::new(800 * scale, 500 * scale, scale);
        confirmed_size(&mut desk, 200);
        desk.scene.select(1).unwrap();
        desk.scene.retire_leaf(1, &mut desk.damage).unwrap();
        desk.scene.app_stopped(1);
        let body = desk.scene.windows[1].body;
        let mut refusal = |outcome| {
            desk.scene.ask_open(1);
            assert_eq!(
                desk.scene.take_open_request(&mut desk.damage),
                Some([25, 1])
            );
            desk.scene.open_refused(1, outcome, &mut desk.damage);
            desk.repaint();
            let start = body.y as usize + 20 * scale as usize;
            desk.screen
                .chunks_exact(desk.scene.width as usize)
                .skip(start)
                .take(32 * scale as usize)
                .flat_map(|row| &row[body.x as usize..(body.x as usize + body.width as usize)])
                .copied()
                .collect::<Vec<_>>()
        };
        assert!(refusal(1) != refusal(2));

        use nieuw_os_window_session::scene::sem1;
        let mut nodes = [ui_core::semantics::Node::default(); sem1::MAX_SHELL_NODES];
        let count = desk.scene.sem1_nodes(&mut nodes).unwrap();
        let button = nodes[..count]
            .iter()
            .find(|n| n.id == sem1::OPEN_AGAIN + 1)
            .unwrap()
            .bounds;
        assert!(button.y + button.height <= body.y as u32 + body.height);
        desk.scene
            .mouse(
                button.x + button.width / 2,
                button.y + button.height / 2,
                true,
                true,
            )
            .unwrap();
        assert_eq!(
            desk.scene.take_open_request(&mut desk.damage),
            Some([25, 1])
        );
    }
}

#[test]
fn calculator_can_fill_the_desktop_and_return_with_five_live_windows() {
    use PhysicalKey::{Down, Up};
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65]);
    let original = desk.scene.windows[1].body;
    desk.scene.select(1).unwrap();
    desk.arrow(Up);
    let full = desk.asked(1);
    assert_eq!(full, (1272, 586));
    desk.scene.refuse_size(1);
    assert_eq!(desk.scene.windows[1].body, original);
    for index in 0..5 {
        desk.is_all(index, OLD);
    }

    desk.scene.minimize(0, &mut desk.damage).unwrap();
    desk.arrow(Up);
    assert_eq!(desk.asked(1), full);
    desk.bind(1);
    desk.arrow(Down);
    desk.fill(1, full.0, full.1);
    assert_eq!(desk.scene.frame(1).width, 1280);
    desk.is_all(0, OLD);
    assert_eq!(desk.follow(1), (original.width, original.height));
    assert_eq!(desk.scene.windows[1].body, original);
    for index in 0..5 {
        desk.is_all(index, if index == 1 { NEW } else { OLD });
    }
    desk.repaint();
}

#[test]
fn a_smaller_files_window_must_leave_room_for_its_return() {
    use PhysicalKey::{Left, Up};
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65]);
    let files = desk.scene.windows[0].body;
    desk.scene.select(1).unwrap();
    desk.arrow(Up);
    desk.follow(1);
    desk.scene.select(0).unwrap();
    // Even this reduction cannot share the store with both complete pictures.
    desk.arrow(Left);
    assert_eq!(desk.scene.coming_body(0), files);
    assert_eq!(desk.scene.take_size_request(|_| true), None);
    desk.is_all(0, OLD);
    // A small enough reduction fits. Its replacement by the default size
    // must fit as well, even with Calculator still maximized.
    shrink_files(&mut desk);
    assert_eq!(desk.follow(0), (400, 300));
    desk.scene.arrange(&mut desk.damage);
    assert_eq!(desk.follow(0), (files.width, files.height));
    desk.is_all(0, NEW);
    assert_eq!(desk.scene.frame(1).width, 1280);
    desk.follow(1);
    desk.is_all(1, NEW);
    desk.repaint();
}

fn shrink_files(desk: &mut Desk) {
    let frame = desk.scene.frame(0);
    let x = frame.x + frame.width as i32 - 1;
    let y = frame.y + frame.height as i32 - 1;
    desk.pointer(x, y, true, true);
    desk.pointer(x - 480, y - 210, false, true);
    desk.pointer(x - 480, y - 210, false, false);
}

#[test]
fn an_unfinished_files_resize_keeps_its_live_picture_and_restore_space() {
    let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65]);
    desk.scene.select(0).unwrap();
    shrink_files(&mut desk);
    assert_eq!(desk.asked(0), (400, 300));
    desk.bind(0);
    desk.scene.select(1).unwrap();
    let before = desk.scene.windows[1].body;
    desk.arrow(PhysicalKey::Up);
    assert_eq!(desk.scene.coming_body(1), before);
    desk.is_all(0, OLD);
    desk.fill(0, 400, 300);
    desk.arrow(PhysicalKey::Up);
    desk.follow(1);
    assert_eq!(desk.scene.frame(1).width, 1280);
    desk.is_all(0, NEW);
    for index in 2..5 {
        desk.is_all(index, OLD);
    }
}

#[test]
fn maximized_calculator_reopens_after_close_or_crash_with_five_apps() {
    for crash in [false, true] {
        let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 41, 53, 65]);
        let normal = desk.scene.windows[1].body;
        desk.scene.select(1).unwrap();
        desk.arrow(PhysicalKey::Up);
        let full = desk.follow(1);
        let maximized = desk.scene.windows[1].body;
        if crash {
            desk.scene.retire_leaf(1, &mut desk.damage).unwrap();
            desk.scene.app_stopped(1);
        } else {
            desk.scene.close_leaf(1, &mut desk.damage).unwrap();
        }
        let start = |desk: &mut Desk| {
            desk.scene.ask_open(1);
            desk.scene.compact(&mut desk.backing);
            assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
            assert!(desk.scene.is_starting(1));
        };
        start(&mut desk);
        desk.scene.open_refused(1, 1, &mut desk.damage);
        if crash {
            assert_eq!(desk.scene.windows[1].body, maximized);
        }
        start(&mut desk);
        // A different app must not spend the room of the remembered window
        // while init is bringing back the default-sized first frame.
        desk.scene.select(3).unwrap();
        let other = desk.scene.windows[3].body;
        desk.arrow(PhysicalKey::Up);
        assert_eq!(desk.scene.coming_body(3), other);
        let first = desk
            .scene
            .reopen(1, 90, &mut desk.backing, &mut desk.damage)
            .unwrap();
        assert_eq!(
            (
                u32::from(first.assigned.width),
                u32::from(first.assigned.height)
            ),
            (normal.width, normal.height)
        );
        desk.draw(1, desk.scene.windows[1].body, OLD);
        assert_eq!(desk.follow(1), full);
        assert_eq!(desk.scene.windows[1].body, maximized);
        desk.scene.select(1).unwrap();
        desk.arrow(PhysicalKey::Down);
        assert_eq!(desk.follow(1), (normal.width, normal.height));
        assert_eq!(desk.scene.windows[1].body, normal);
        for index in [0, 2, 3, 4] {
            desk.is_all(index, OLD);
        }
        desk.repaint();
    }
}

#[test]
fn maximized_resize_mark_matches_the_diagonal_cursor() {
    let mut desk = Desk::new(1280, 720, 1);
    desk.scene.select(1).unwrap();
    desk.damage.mark(Rect::new(0, 0, 1280, 720));
    desk.repaint();
    desk.arrow(PhysicalKey::Up);
    desk.follow(1);
    desk.repaint();
    let frame = desk.scene.frame(1);
    let x = frame.x + frame.width as i32 - 13;
    let y = frame.y + frame.height as i32 - 2;
    desk.pointer(x, y, false, false);
    assert_eq!(desk.scene.own_pointer_role(), Role::ResizeNwse);
    let at = (y * 1280 + x) as usize;
    assert_ne!(desk.screen[at], desk.screen[at - 5]);
}

#[test]
fn dragging_the_photos_corner_never_requests_a_resize() {
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut desk = Desk::with_epochs(width, height, scale, &[17, 29, 41]);
        desk.scene.select(2).unwrap();
        let frame = desk.scene.frame(2);
        let s = scale as i32;
        let x = frame.x + frame.width as i32 - 13 * s;
        let y = frame.y + frame.height as i32 - 2 * s;
        desk.pointer(x, y, false, false);
        assert_eq!(desk.scene.own_pointer_role(), Role::Default);
        desk.pointer(x, y, true, true);
        assert_eq!(desk.scene.own_pointer_role(), Role::Default);
        for held in [true, false] {
            desk.pointer(x - 64 * s, y - 32 * s, false, held);
            assert_eq!(desk.scene.own_pointer_role(), Role::Default);
            assert_eq!(desk.scene.frame(2), frame);
            assert_eq!(desk.scene.take_size_request(|_| true), None);
        }
    }
}

#[test]
fn free_resize_corner_marks_only_the_frame_of_resizable_windows() {
    for (width, height, scale) in [(1280, 720, 1), (1920, 1080, 2)] {
        let mut desk = Desk::with_epochs(width, height, scale, &[17, 29, 41]);
        for index in [2, 0, 1] {
            desk.scene.select(index).unwrap();
            desk.damage.mark(Rect::new(0, 0, width, height));
            desk.repaint();
            let frame = desk.scene.frame(index);
            let pixel = |dx: u32, dy: u32| {
                let x = frame.x as u32 + frame.width - dx * scale;
                let y = frame.y as u32 + frame.height - dy * scale;
                desk.screen[(y * width + x) as usize]
            };
            assert_eq!(pixel(15, 7), OLD);
            let background = pixel(18, 2);
            // Keep the two rows next to the app clear across a resize.
            for dx in 9..=16 {
                assert_eq!(pixel(dx, 5), background);
                assert_eq!(pixel(dx, 6), background);
            }
            for offset in [14, 16] {
                for step in 0..4 {
                    assert_eq!(
                        pixel(offset - step, 1 + step) != background,
                        index != 2,
                        "{scale}x slot {index} offset {offset} step {step}"
                    );
                }
            }
        }
    }
}

#[test]
fn choose_a_partner_other_than_the_last_window_in_either_direction() {
    use PhysicalKey::{Down, Enter, Escape, Space};
    for above in [false, true] {
        let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29, 31, 37, 41]);
        for i in [3, 1, 0] {
            desk.scene.select(i).unwrap();
        }
        let untouched = desk.scene.frame(1);
        desk.damage.mark(Rect::new(0, 0, 1280, 720));
        desk.key(
            Space,
            KeyboardModifiers {
                left_alt: true,
                ..Default::default()
            },
        );
        let none = KeyboardModifiers::default();
        for key in [Down, Down, Down, Enter] {
            desk.key(key, none);
        }
        assert!(desk.scene.window_menu_is_open());
        desk.repaint();
        desk.key(Escape, none);
        assert!(desk.scene.window_menu_is_open());
        assert_eq!(desk.scene.take_size_request(|_| true), None);
        desk.repaint();
        desk.key(Enter, none);
        // Calculator is first. Skip the fixed-size viewer to reach slot 3.
        for _ in 0..2 + usize::from(above) {
            desk.key(Down, none);
        }
        desk.key(Enter, none);
        assert!(!desk.scene.window_menu_is_open());
        settle(&mut desk);
        fill_the_desktop(&desk, 0, 3, above);
        assert_eq!(desk.scene.frame(1), untouched);
        assert_eq!(desk.scene.focused, 0);
    }
}

#[test]
fn pairing_requires_room_for_both_focus_changes_before_any_resize() {
    use PhysicalKey::{Down, Enter, Space};
    for remaining in [0, 1] {
        let mut desk = Desk::with_epochs(1280, 720, 1, &[17, 29]);
        desk.scene.switches = u64::MAX - remaining;
        let before = [0, 1].map(|i| desk.scene.frame(i));
        desk.key(
            Space,
            KeyboardModifiers {
                left_alt: true,
                ..Default::default()
            },
        );
        for key in [Down, Down, Enter] {
            desk.key(key, KeyboardModifiers::default());
        }
        assert!(desk.scene.window_menu_is_open());
        assert_eq!(desk.scene.switches, u64::MAX - remaining);
        assert_eq!([0, 1].map(|i| desk.scene.frame(i)), before);
        assert_eq!(desk.scene.take_size_request(|_| true), None);
    }
}

#[test]
fn sheets_can_open_after_double_text_and_keep_a_manual_resize() {
    for count in [5, 6] {
        for steps in [&[200][..], &[125, 150, 200][..]] {
            for close_after in 0..steps.len() {
                check_sheets_growth(count, steps, close_after);
            }
        }
    }
}

fn check_sheets_growth(count: usize, steps: &[u16], close_after: usize) {
    let epochs = [17, 29, 41, 53, 65, 77];
    let mut desk = Desk::with_epochs(1280, 720, 1, &epochs[..count]);
    let apply = |desk: &mut Desk| {
        for _ in 0..3 {
            desk.scene.settle_board(false, &mut desk.damage);
            settle(desk);
        }
    };
    for (step, &percent) in steps.iter().enumerate() {
        if step == close_after {
            desk.scene.close_leaf(3, &mut desk.damage).unwrap();
        }
        confirmed_size(&mut desk, percent);
        apply(&mut desk);
    }
    desk.scene.ask_open(3);
    desk.scene.compact(&mut desk.backing);
    assert!(desk.scene.take_open_request(&mut desk.damage).is_some());
    desk.scene
        .reopen(3, 90, &mut desk.backing, &mut desk.damage)
        .unwrap();
    apply(&mut desk);
    for index in [1, 3] {
        let body = desk.scene.windows[index].body;
        assert!(body.width >= 640 && body.height >= 366, "{body:?}");
        desk.frame_is_on_the_desktop(index);
    }
    desk.scene.select(3).unwrap();
    let frame = desk.scene.frame(3);
    let (x, y) = (
        frame.x + frame.width as i32 - 1,
        frame.y + frame.height as i32 - 1,
    );
    desk.pointer(x, y, true, true);
    desk.pointer(x - 160, y, false, true);
    desk.pointer(x - 160, y, false, false);
    settle(&mut desk);
    let resized = desk.scene.windows[3].body;
    assert_eq!(resized.width, 480);
    apply(&mut desk);
    assert_eq!(desk.scene.windows[3].body, resized);
}
