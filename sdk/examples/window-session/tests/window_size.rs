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
        let scene = Scene::new(width, height, scale, [17, 29]).unwrap();
        let mut desk = Self {
            damage: Damage::new(width, height).unwrap(),
            backing: vec![0; MAX_PIXELS],
            screen: vec![0; (width * height) as usize],
            scene,
        };
        for index in 0..2 {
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
        let message = self.scene.take_size_request().expect("a request");
        assert_eq!(self.scene.take_size_request(), None, "one at a time");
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
fn super_with_an_arrow_does_not_open_search_and_does_nothing_when_locked() {
    let mut desk = Desk::new(1280, 720, 1);
    let mut press = |desk: &mut Desk, key, action, left_super| {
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
    let mut chord = |desk: &mut Desk, arrow: Option<PhysicalKey>| {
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
        assert_eq!(desk.scene.take_size_request(), None);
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
            assert_eq!(desk.scene.take_size_request(), None);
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
        for key in [Right, Right, Down, Left] {
            desk.key(key, none);
            desk.repaint();
        }
        desk.key(if keep { Enter } else { Escape }, none);
        assert!(!desk.scene.keyboard_size_is_active());
        desk.repaint();
        assert_eq!(desk.scene.windows[0].body, body);
        if !keep {
            assert_eq!(desk.scene.take_size_request(), None);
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

#[test]
fn a_double_press_on_a_title_and_its_button_fill_the_desktop_and_go_back() {
    let mut desk = Desk::new(1280, 720, 1);
    let normal = desk.scene.windows[0].body;
    let mut now = 1000;
    let mut press = |desk: &mut Desk, x, y, wait| {
        now += wait;
        for down in [true, false] {
            let (now, event) = at(now, x, y, down, true);
            let owners = [&mut None, &mut None];
            desk.scene
                .accept_acknowledged_input(
                    now,
                    Some(event),
                    &mut desk.damage,
                    owners,
                    &mut [],
                    &mut Default::default(),
                )
                .unwrap();
            desk.pointer(x, y, down, down);
        }
        desk.repaint();
    };
    let title = (normal.x + 200, normal.y - 20);
    press(&mut desk, title.0, title.1, 0);
    press(&mut desk, title.0, title.1, 60);
    assert_eq!(desk.scene.take_size_request(), None, "too slow");
    press(&mut desk, title.0 + 1, title.1, 20);
    assert_eq!(desk.follow(0).0, 1272);
    let full = desk.scene.windows[0].body;
    // One press on the title moves nothing.
    press(&mut desk, 300, full.y - 20, 500);
    assert_eq!(desk.scene.windows[0].body, full);
    assert_eq!(desk.scene.take_size_request(), None);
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
    assert_eq!(desk.scene.take_size_request(), None);
    desk.pointer(half.x + 600, half.y + 40, false, true);
    assert_eq!(desk.follow(0), (normal.width, normal.height));
    desk.repaint();
    // The title stays under the pointer.
    let body = desk.scene.windows[0].body;
    assert!((body.x..body.x + body.width as i32).contains(&(half.x + 600)));
    assert_eq!(body.y - (half.y + 40), 20);
    desk.pointer(half.x + 600, half.y + 40, false, false);
    assert_eq!(desk.scene.take_size_request(), None);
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
    assert_eq!(desk.scene.take_size_request(), None);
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
    assert_eq!(desk.scene.take_size_request(), None);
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
