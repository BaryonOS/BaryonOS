//! The screen of the process that asks for every secret (#1717, ADR-SECRET-ENTRY-20261231):
//! the pages before a session. It knows no window, app, document, clipboard or network, so
//! nothing of those can reach a password. `Scene` draws the same pages while the desktop
//! still asks for the password itself.
use crate::{
    input::PrimaryButton,
    scene::{Damage, Invalid},
    shell::{power_area, Command, Page, Shell},
    sticky::{Row, StickyKeys},
};
use nieuw_os_graphics::{cursor, Canvas, Rect, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use ui_core::{Cursor, KeyAction, PhysicalKey};

pub struct Front {
    shell: Shell,
    width: u32,
    height: u32,
    scale: u32,
    pointer: (u32, u32),
    role: cursor::Role,
    primary: PrimaryButton,
    sticky: StickyKeys,
    pub damage: Damage,
    last_activity: u64,
}
impl Front {
    pub fn new(width: u32, height: u32, scale: u32) -> Result<Self, Invalid> {
        if !matches!(scale, 1 | 2) || width / scale < 800 || height / scale < 500 {
            return Err(Invalid);
        }
        Ok(Self {
            shell: Shell::new(false),
            width,
            height,
            scale,
            pointer: Cursor::new(width, height).ok_or(Invalid)?.position(),
            role: cursor::Role::Default,
            primary: PrimaryButton::default(),
            sticky: StickyKeys::default(),
            damage: Damage::new(width, height)?,
            last_activity: 0,
        })
    }
    pub fn shell(&self) -> &Shell {
        &self.shell
    }
    /// A turn of this process begins or ended: nothing of an earlier turn stays, also not
    /// which key was down, which letter of the keyboard on the screen lit up, or where the
    /// pointer was.
    #[inline(never)]
    pub fn turn(&mut self, now: u64) {
        // This erases what was typed; the new state then covers all of the old one.
        self.shell.lock();
        if let Ok(new) = Self::new(self.width, self.height, self.scale) {
            *self = new;
        }
        self.lock(now);
    }
    /// The page of a person who left goes, within a turn.
    fn lock(&mut self, now: u64) {
        self.shell.lock();
        self.primary = PrimaryButton::default();
        self.sticky = StickyKeys::default();
        self.last_activity = now;
        self.damage.abort_batch();
        self.everything();
    }
    fn everything(&mut self) {
        self.damage.mark(Rect::new(0, 0, self.width, self.height));
    }

    /// Takes what the input service confirmed. Returns the order to stop the computer.
    pub fn input(&mut self, event: Event, now: u64) -> Command {
        let settings = self.shell.settings().input;
        let event = self.primary.map(event, settings.right_primary);
        let row = self.row();
        // A key that no longer stays down goes up before the next event.
        while let Some(release) = self.sticky.release(Some(&event), settings.sticky_keys) {
            self.take(release, now);
        }
        let event = self.sticky.map(event, settings.sticky_keys);
        if row.bounds() != self.row().bounds() || event.is_none() {
            self.damage.mark(row.bounds());
            self.damage.mark(self.row().bounds());
        }
        event.map_or(Command::None, |event| self.take(event, now))
    }
    fn take(&mut self, event: Event, now: u64) -> Command {
        let before = self.view();
        let effect = match event {
            Event::Key(key) => {
                if key.action == KeyAction::Press {
                    self.last_activity = now;
                }
                self.shell.key(key, self.width, self.height, self.scale)
            }
            Event::Mouse { input, x, y } => {
                let press = input.changed.left() && input.buttons.left();
                if !self.shell.pointed(x, y, press) || input.changed.bits() != 0 {
                    self.last_activity = now;
                }
                self.damage.mark(self.pointer_bounds());
                self.pointer = (x, y);
                self.damage.mark(self.pointer_bounds());
                let down = input.buttons.left();
                self.shell
                    .mouse((x, y), press, down, self.width, self.height, self.scale)
            }
            Event::Cancel(_) | Event::PointerLeave => {
                self.shell.cancel_pointer();
                self.changed(before);
                return Command::None;
            }
            // Only the desktop makes these.
            Event::Appearance { .. } | Event::Documents { .. } => return Command::None,
        };
        if effect.changed {
            let key = self
                .shell
                .pressed_key_bounds(self.width, self.height, self.scale);
            match key {
                Some(key) if before == self.view() => self.damage.mark(key),
                _ => self.changed(before),
            }
        }
        let f10 = matches!(event, Event::Key(key) if key.key == PhysicalKey::F10
            && !key.modifiers.shift() && key.action == KeyAction::Press);
        match effect.command {
            Command::Shutdown | Command::Restart => effect.command,
            _ if !effect.consumed && f10 => Command::Shutdown,
            _ => Command::None,
        }
    }

    /// Everything that time does. `clock` is the time of day, once a minute.
    pub fn pass(&mut self, now: u64, clock: Option<Option<i64>>) {
        let before = self.view();
        self.shell.set_time(now);
        if self
            .shell
            .advance_time(now.saturating_mul(1000 / MONOTONIC_HZ))
        {
            self.changed(before);
        }
        if clock.is_some_and(|clock| self.shell.set_clock(clock)) {
            self.everything();
        }
        if self.shell.repeat_backspace(now) {
            self.damage.mark(before.1);
        }
        if self.shell.copies_recovery_key() {
            // Writing the key down takes longer than some timers, and has its own limit.
            self.last_activity = now;
        }
        let limit = u64::from(self.shell.settings().timers.lock_minutes()) * 60 * MONOTONIC_HZ;
        if self.shell.page() != Page::Lock
            && !self.shell.lock_hides_nothing()
            && now.saturating_sub(self.last_activity) >= limit
        {
            self.lock(now);
        }
        let role = self
            .shell
            .pointer_role(self.pointer, self.width, self.height, self.scale);
        if role != self.role {
            self.damage.mark(self.pointer_bounds());
            self.role = role;
            self.damage.mark(self.pointer_bounds());
        }
    }
    /// TEST until the sign-in service opens the session: the guest may in.
    pub fn opens(&mut self) -> bool {
        self.shell.page() == Page::Unlocking
            && !self.damage.has_pending()
            && self.shell.finish_unlock()
    }

    fn view(&self) -> (Page, Rect, bool) {
        let (w, h, s) = (self.width, self.height, self.scale);
        let board = self.shell.keyboard(w, h, s).is_some();
        (self.shell.page(), self.shell.panel(w, h, s), board)
    }
    fn changed(&mut self, before: (Page, Rect, bool)) {
        let now = self.view();
        if before != now || now.2 || self.shell.starts_with_update() {
            return self.everything();
        }
        self.damage.mark(now.1);
        self.damage
            .mark(power_area(self.width, self.height, self.scale));
    }
    fn row(&self) -> Row {
        let font = self.shell.font(Size::Small, Weight::Semibold, self.scale);
        Row::new(&self.sticky, font, self.scale, self.width)
    }
    fn hotspot(&self) -> (i32, i32) {
        (self.pointer.0 as i32, self.pointer.1 as i32)
    }
    fn pointer_bounds(&self) -> Rect {
        let scale = self.shell.pointer_scale(self.scale);
        cursor::bounds(self.role, scale, self.hotspot())
    }
    pub fn render(&self, rect: Rect, pixels: &mut [u32]) -> Result<(), Invalid> {
        let mut c = Canvas::new(rect, pixels).map_err(|_| Invalid)?;
        self.shell
            .render(&mut c, self.width, self.height, self.scale, 0);
        self.row().draw(&mut c, self.shell.chrome().palette);
        let (scale, style) = (
            self.shell.pointer_scale(self.scale),
            self.shell.pointer_style(),
        );
        c.cursor(self.role, scale, self.hotspot(), style);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Scene, MAX_PIXELS};
    use crate::session::{Account, AccountId};
    use std::{boxed::Box, vec};
    use ui_core::{KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent};

    fn press(front: &mut Front, key: PhysicalKey) {
        for action in [KeyAction::Press, KeyAction::Release] {
            front.input(stroke(key, action), 1);
        }
    }
    fn stroke(key: PhysicalKey, action: KeyAction) -> Event {
        Event::Key(KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers::default(),
        })
    }
    fn drain(front: &mut Front) {
        while front.damage.next_tile().is_some() {}
    }

    #[test]
    fn it_draws_the_same_pages_as_the_desktop() {
        for (w, h, s) in [(1280, 720, 1), (1920, 1080, 2)] {
            let mut front = Front::new(w, h, s).unwrap();
            front.turn(0);
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            scene.shell.lock();
            let backing: Box<[u32]> = vec![0; MAX_PIXELS].into();
            let all = Rect::new(0, 0, w, h);
            let mut one = vec![0; (w * h) as usize];
            let mut other = one.clone();
            for key in [
                None,
                Some(PhysicalKey::Enter),
                Some(PhysicalKey::Tab),
                Some(PhysicalKey::Enter),
                Some(PhysicalKey::Tab),
            ] {
                if let Some(key) = key {
                    press(&mut front, key);
                    for action in [KeyAction::Press, KeyAction::Release] {
                        let Event::Key(key) = stroke(key, action) else {
                            unreachable!()
                        };
                        scene.shell.key(key, w, h, s);
                    }
                }
                assert_eq!(front.shell.page(), scene.shell.page());
                front.render(all, &mut one).unwrap();
                scene.render(all, &mut other, &backing).unwrap();
                assert!(one == other, "{w}x{h}@{s} {:?}", front.shell.page());
            }
            assert_eq!(front.shell.page(), Page::Auth);
        }
    }

    /// Every pixel that changes is drawn again, without a full picture in between.
    #[test]
    fn what_changes_is_marked() {
        let (w, h) = (1280, 720);
        let all = Rect::new(0, 0, w, h);
        let mut front = Front::new(w, h, 1).unwrap();
        front.turn(0);
        let mut screen = vec![0; (w * h) as usize];
        let mut right = screen.clone();
        let mouse = |x, y, buttons, changed| Event::Mouse {
            input: MouseEvent {
                dx: 1,
                dy: 0,
                buttons: MouseButtons::checked(buttons).unwrap(),
                changed: MouseButtons::checked(changed).unwrap(),
                x_overflow: false,
                y_overflow: false,
            },
            x,
            y,
        };
        let events = [
            stroke(PhysicalKey::Enter, KeyAction::Press),
            stroke(PhysicalKey::Enter, KeyAction::Release),
            stroke(PhysicalKey::Tab, KeyAction::Press),
            mouse(640, 360, 0, 0),
            mouse(660, 330, 1, 1),
            mouse(660, 330, 0, 1),
            stroke(PhysicalKey::Escape, KeyAction::Press),
        ];
        for (step, event) in events.into_iter().enumerate() {
            front.input(event, step as u64);
            front.pass(step as u64, Some(Some(step as i64 * 60)));
            while let Some(tile) = front.damage.next_tile() {
                let mut pixels = [0; 256];
                front.render(tile, &mut pixels).unwrap();
                for (row, line) in pixels.chunks(tile.width as usize).enumerate() {
                    if row < tile.height as usize {
                        let at = (tile.y as usize + row) * w as usize + tile.x as usize;
                        screen[at..at + line.len()].copy_from_slice(line);
                    }
                }
            }
            front.render(all, &mut right).unwrap();
            assert!(screen == right, "step {step}");
        }
    }

    #[test]
    fn the_end_of_a_turn_and_a_long_wait_leave_nothing_typed() {
        for waits in [false, true] {
            let mut front = Front::new(1280, 720, 1).unwrap();
            front.turn(0);
            press(&mut front, PhysicalKey::Enter);
            let id = AccountId::new(1).unwrap();
            let chosen = front.shell.flow().select_account(Account::LocalUser(id));
            assert!(chosen.is_ok());
            front.shell.form_in_test = true;
            front.shell.open(Page::Auth);
            for key in [PhysicalKey::A, PhysicalKey::B] {
                press(&mut front, key);
            }
            assert_eq!(front.shell.held_secret_bytes(), 2);
            if waits {
                front.pass(60 * MONOTONIC_HZ, None);
                assert_eq!(front.shell.held_secret_bytes(), 2);
                front.pass(6 * 60 * MONOTONIC_HZ, None);
            } else {
                front.turn(2);
            }
            assert_eq!(front.shell.held_secret_bytes(), 0);
            assert_eq!(front.shell.page(), Page::Lock);
        }
    }

    #[test]
    fn it_opens_once_and_only_after_the_guest_was_chosen() {
        let mut front = Front::new(1280, 720, 1).unwrap();
        front.turn(0);
        for _ in 0..3 {
            drain(&mut front);
            assert!(!front.opens());
            press(&mut front, PhysicalKey::Enter);
        }
        assert!(!front.opens(), "the page is not on the screen yet");
        drain(&mut front);
        assert!(front.opens());
        assert!(!front.opens());
        front.turn(1);
        drain(&mut front);
        assert!(!front.opens());
    }

    /// Nothing tells the next turn what was down or where the pointer was.
    #[test]
    fn a_new_turn_is_a_new_screen() {
        let mut front = Front::new(1280, 720, 1).unwrap();
        front.turn(0);
        let start = front.pointer;
        front.input(stroke(PhysicalKey::Enter, KeyAction::Press), 1);
        front.pointer = (3, 4);
        front.turn(2);
        assert_eq!(front.pointer, start);
        // The key counts as new, so it was forgotten that it is down.
        front.input(stroke(PhysicalKey::Enter, KeyAction::Repeat), 3);
        assert_eq!(front.shell.page(), Page::Lock);
        press(&mut front, PhysicalKey::Enter);
        assert_eq!(front.shell.page(), Page::Users);
    }

    /// Ctrl and Alt of Ctrl+Alt+Delete go up while the desktop has no keyboard.
    #[cfg(not(feature = "sign-in"))]
    #[test]
    fn the_first_key_of_a_turn_has_no_modifier_of_the_one_before() {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        for key in [PhysicalKey::LeftControl, PhysicalKey::LeftAlt] {
            scene.sticky.map(stroke(key, KeyAction::Press), true);
        }
        scene.shell.lock();
        scene.begin_turn(5);
        let first = stroke(PhysicalKey::A, KeyAction::Press);
        assert_eq!(scene.sticky.map(first, true), Some(first));
    }

    /// A long wait on the pages before a session does not lock the desktop that follows.
    #[cfg(not(feature = "sign-in"))]
    #[test]
    fn the_timers_of_the_desktop_start_at_the_sign_in() {
        let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
        let mut queues = [1u64, 2].map(|id| crate::input::Queue::new(id, id, 1).unwrap());
        let mut clipboard = crate::clipboard::Broker::new();
        let mut damage = Damage::new(1280, 720).unwrap();
        let mut idle = |scene: &mut Scene, now| {
            scene
                .lock_if_idle(
                    now,
                    &mut damage,
                    [&mut None, &mut None],
                    &mut queues,
                    &mut clipboard,
                )
                .unwrap()
        };
        scene.shell.lock();
        assert!(!idle(&mut scene, 0));
        let later = 60 * 60 * MONOTONIC_HZ;
        assert!(!idle(&mut scene, later));
        scene.begin_turn(later);
        assert!(!idle(&mut scene, later));
        assert_eq!(scene.shell.page(), Page::Unlocking);
        assert!(idle(&mut scene, 2 * later), "and they still run");
    }
}
