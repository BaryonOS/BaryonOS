//! The question of the system about a document, see `app_window`: its keys, its pointer and
//! the line that stays while the person looks in Files.
use super::*;
use crate::{
    app_window::{
        self,
        render::{about, View},
        Stage, WINDOWS,
    },
    install::render::wrap,
};
use app_window::Control as Way;
use nieuw_os_graphics::tokens::component::button_large as button;

/// The line above the list of Files, and its button.
pub(crate) struct Line {
    pub(crate) bounds: Rect,
    pub(crate) text: TextBuf<256>,
    pub(crate) nothing: Rect,
}
impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// The window of the question, while it is on the screen.
    pub(crate) fn app_question(&self, screen: (u32, u32, u32)) -> Option<View<'_>> {
        let shown = self.app_window.shown()?;
        (self.page == Page::AppQuestion && shown.stage != Stage::List).then(|| View {
            shown,
            now: self.service_now,
            text: self.text_percent(),
            still: self.motion() != Motion::Normal,
            screen,
        })
    }
    /// The person looks for something else in Files: this says for whom, and ends it.
    pub(crate) fn app_question_line(&self, (width, _, s): (u32, u32, u32)) -> Option<Line> {
        let shown = self.app_window.shown()?;
        if self.page != Page::Desktop || shown.stage != Stage::List {
            return None;
        }
        let text = about(UI.doc_choose(), shown.state.app);
        let (font, bold) = (
            self.font(Size::Body, Weight::Regular, s),
            self.font(Size::Body, Weight::Semibold, s),
        );
        let most = width.saturating_sub(24 * s).min(640 * s);
        let wide = bold.measure(UI.doc_nothing()) + 2 * button::INSET * s;
        let high = (button::HEIGHT * s).max(bold.height() + 16 * s);
        let room = most.saturating_sub(wide + 36 * s);
        let (mut rows, mut longest) = (0, 0);
        wrap(font, text.as_str(), room, |line| {
            rows += 1;
            longest = font.measure(line).max(longest);
        });
        let all = (longest + wide + 36 * s).min(most);
        let tall = (rows * font.height()).max(high) + 12 * s;
        let bounds = Rect::new((width - all) as i32 / 2, (2 * s) as i32, all, tall);
        let nothing = Rect::new(
            bounds.x + (all - wide - 6 * s) as i32,
            bounds.y + (tall - high) as i32 / 2,
            wide,
            high,
        );
        Some(Line {
            bounds,
            text,
            nothing,
        })
    }
    pub(crate) fn draw_app_question_line(&self, c: &mut Canvas<'_>, screen: (u32, u32, u32)) {
        let Some(line) = self.app_question_line(screen) else {
            return;
        };
        let (s, r, b) = (screen.2, line.bounds, line.nothing);
        if !r.intersects(c.bounds()) {
            return;
        }
        let pal = settings::colors(self.settings.theme());
        let font = self.font(Size::Body, Weight::Regular, s);
        let bold = self.font(Size::Body, Weight::Semibold, s);
        c.rounded_rect(r, 18 * s, pal.inset);
        c.stroke_rounded_rect(r, 18 * s, s, pal.line_strong);
        let room = (b.x - r.x) as u32 - 30 * s;
        let mut rows = 0;
        wrap(font, line.text.as_str(), room, |_| rows += 1);
        let mut y = r.y + (r.height - rows * font.height()) as i32 / 2;
        wrap(font, line.text.as_str(), room, |text| {
            c.text(r.x + (18 * s) as i32, y, text, font, pal.text);
            y += font.height() as i32;
        });
        let edge = if self.app_window.shown().is_some_and(|q| q.is_pressed()) {
            pal.text
        } else {
            pal.line_strong
        };
        c.stroke_rounded_rect(b, 14 * s, s, edge);
        let y = b.y + (b.height as i32 - bold.height() as i32) / 2;
        let x = b.x + (button::INSET * s) as i32;
        c.text(x, y, UI.doc_nothing(), bold, pal.text);
    }
    pub(super) fn app_question_key(&mut self, key: KeyboardEvent) -> Effect {
        use PhysicalKey::*;
        let m = key.modifiers;
        let chord = m.control() || m.alt() || m.super_key();
        match key.key {
            Tab | Down | Right | Up | Left if !chord => {
                let back = matches!(key.key, Up | Left) || key.key == Tab && m.shift();
                self.app_window.turn(back);
            }
            _ if chord || key.action == KeyAction::Repeat => {}
            Escape => return self.app_question_choose(Way::Nothing),
            Enter | KeypadEnter | Space => {
                let at = self.app_window.shown().and_then(|shown| shown.focused());
                if let Some(at) = at {
                    return self.app_question_choose(at);
                }
            }
            _ => {}
        }
        Effect::take(true, Command::None)
    }
    pub fn app_answers(&mut self, send: impl FnMut(&[u8]) -> bool) {
        self.app_window.pass_on(send);
    }
    fn app_question_choose(&mut self, way: Way) -> Effect {
        let app = self.app_window.shown().map(|shown| shown.state.app);
        if !self.app_window.choose(way.value(), self.service_now) {
            return Effect::take(true, Command::None);
        }
        let front = match self.app_window.shown().map(|shown| shown.stage) {
            // Files has the document given; the window stays until init ends it.
            Some(Stage::Giving) => return Effect::take(true, Command::None),
            Some(_) => Some(0),
            None => app.and_then(|app| WINDOWS.get(usize::from(app)).copied()),
        };
        self.open(Page::Desktop);
        Effect::take(true, front.map_or(Command::None, Command::Activate))
    }
    /// The pointer over the window or the line; `None`: it is not about them.
    pub(super) fn app_question_pointer(
        &mut self,
        (x, y): (u32, u32),
        held: bool,
        down: bool,
        screen: (u32, u32, u32),
    ) -> Option<Effect> {
        let (x, y) = (x as i32, y as i32);
        let (inside, at) = if self.page == Page::AppQuestion {
            (true, self.app_question(screen)?.hit(x, y))
        } else {
            let line = self.app_question_line(screen)?;
            let at = line.nothing.contains(x, y).then_some(Way::Nothing);
            (line.bounds.contains(x, y), at)
        };
        let was = self.app_window.shown().is_some_and(|q| q.is_pressed());
        if !inside && !was {
            return None;
        }
        let chosen = if down || !held {
            self.app_window.point(at, down)
        } else {
            None
        };
        Some(match chosen {
            Some(way) => self.app_question_choose(way),
            None => Effect::take(down || was && !held, Command::None),
        })
    }
    /// Another window than Files comes to the front.
    pub(crate) fn leave_question_list(&mut self) {
        self.app_window.leave_list(self.service_now);
    }
    pub(crate) fn app_question_is_covered(&self) -> bool {
        self.app_window.shown().is_some_and(|q| {
            if q.stage == Stage::List {
                self.entry_page()
            } else {
                self.page != Page::AppQuestion
            }
        })
    }
    /// The quiet line goes on. Its place, when it must be drawn again.
    pub(crate) fn app_question_moves(&mut self, screen: (u32, u32, u32)) -> Option<Rect> {
        let view = self.app_question(screen)?;
        let (quiet, whole) = (view.shown.quiet(self.service_now), MONOTONIC_HZ);
        let moves = quiet != self.quiet_drawn
            && (!view.still || quiet == whole || self.quiet_drawn == whole);
        let bounds = view.panel();
        if moves {
            self.quiet_drawn = quiet;
        }
        moves.then_some(bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        clipboard::Broker,
        input::Queue,
        scene::{AckDecision, Damage, Scene},
    };
    use nieuw_os_graphics::probe;
    use nieuw_os_input_core::Event;
    use std::{boxed::Box, vec, vec::Vec};
    use ui_core::KeyboardModifiers;
    use volume_core::question::{Kind, Message, CLOSED, LATER, NOTHING, OTHER, THIS};

    const SECOND: u64 = MONOTONIC_HZ;
    struct Desk {
        scene: Box<Scene>,
        damage: Damage,
        queues: [Queue; 4],
        clipboard: Broker,
        now: u64,
    }
    impl Desk {
        fn sized(screen: (u32, u32, u32)) -> Self {
            let (w, h, s) = screen;
            let mut scene = Box::new(Scene::with_apps(w, h, s, &[1, 2, 3, 4]).unwrap());
            assert_eq!(scene.shell.page(), Page::Desktop);
            scene.focused = 3;
            scene.shell.hidden[3] = false;
            let mut desk = Self {
                scene,
                damage: Damage::new(w, h).unwrap(),
                queues: [1, 2, 3, 4].map(|i| Queue::new(i + 9, i, 1).unwrap()),
                clipboard: Broker::new(),
                now: 5000,
            };
            desk.wait(0);
            desk
        }
        fn new() -> Self {
            Self::sized((1280, 720, 1))
        }
        fn screen(&self) -> (u32, u32, u32) {
            (self.scene.width, self.scene.height, self.scene.scale)
        }
        fn turn(&mut self, message: Option<&[u8]>) -> bool {
            let (mut capture, mut hover) = (Some(3), Some(3));
            let before = self.scene.shell.page();
            let ours = self
                .scene
                .app_question(
                    message,
                    self.now,
                    &mut self.damage,
                    [&mut capture, &mut hover],
                    &mut self.queues,
                    &mut self.clipboard,
                )
                .unwrap();
            // Every change of the cover takes the pointer from the apps.
            assert!(before == self.scene.shell.page() || capture.is_none() && hover.is_none());
            ours
        }
        fn get(&mut self, message: Message) {
            assert!(self.turn(Some(&message.encode())));
        }
        fn wait(&mut self, ticks: u64) {
            self.now += ticks;
            self.scene.shell.set_time(self.now);
            self.scene.question_painted(self.now);
            self.turn(None);
        }
        fn event(&mut self, event: Event) -> bool {
            let event = self.scene.prepare_input(event);
            let result = self.scene.accept_acknowledged_input(
                self.now,
                event,
                &mut self.damage,
                [&mut None, &mut None],
                &mut self.queues,
                &mut self.clipboard,
            );
            matches!(result.unwrap(), AckDecision::Forward(_))
        }
        /// The way of a key through `main`: first the scene, then the shell.
        fn act(&mut self, key: PhysicalKey, action: KeyAction) -> Option<Effect> {
            let event = KeyboardEvent {
                key,
                action,
                modifiers: KeyboardModifiers::default(),
            };
            let (w, h, s) = self.screen();
            let goes_on = self.event(Event::Key(event));
            goes_on.then(|| self.scene.shell.key(event, w, h, s))
        }
        fn key(&mut self, key: PhysicalKey) -> Option<Effect> {
            let effect = self.act(key, KeyAction::Press);
            self.act(key, KeyAction::Release);
            effect
        }
        fn click(&mut self, way: Way) -> Effect {
            let at = self.button(way);
            self.click_at(at)
        }
        fn button(&self, way: Way) -> (u32, u32) {
            let screen = self.screen();
            let mut at = None;
            let view = self.scene.shell.app_question(screen).unwrap();
            view.items(&mut |item| {
                if item.kind == app_window::render::Kind::Button(way) {
                    at = Some((item.bounds.x as u32 + 5, item.bounds.y as u32 + 5));
                }
            });
            at.unwrap()
        }
        fn click_at(&mut self, at: (u32, u32)) -> Effect {
            let (w, h, s) = self.screen();
            self.scene.shell.app_window.press(None, false, self.now);
            self.scene.shell.mouse(at, true, true, w, h, s);
            self.scene.shell.mouse(at, false, false, w, h, s)
        }
        fn sent(&mut self) -> Option<Message> {
            let mut sent = None;
            self.scene.shell.app_answers(|bytes| {
                sent = Some(Message::decode(bytes).unwrap());
                true
            });
            sent
        }
        fn show(&mut self, revision: u64, name: &str) {
            let show = Message {
                save: true,
                object: if revision == 0 { 0 } else { 2 },
                revision,
                ..Message::new(Kind::Show, 7)
            };
            self.get(if revision == 0 {
                show
            } else {
                show.named(name.as_bytes())
            });
        }
        /// Sheets is in front, and the person presses a key in it.
        fn asks(&mut self, revision: u64) {
            assert!(self.key(PhysicalKey::A).is_some());
            self.get(Message::new(Kind::Check, 7));
            assert_eq!(self.sent().unwrap().value, 1);
            self.show(revision, "Budget.csv");
            assert_eq!(self.scene.shell.page(), Page::AppQuestion);
            self.wait(0);
        }
        fn read(&mut self) {
            self.wait(SECOND);
        }
    }

    #[test]
    fn a_person_gives_one_document_after_a_quiet_second() {
        let mut d = Desk::new();
        d.asks(3);
        // The heading has the keyboard: Enter does nothing by itself.
        d.key(PhysicalKey::Enter);
        for _ in 0..2 {
            d.key(PhysicalKey::Tab);
        }
        d.key(PhysicalKey::Enter);
        assert_eq!(d.sent().map(|m| m.value), None);
        d.read();
        // A held key is no choice.
        d.act(PhysicalKey::Enter, KeyAction::Repeat);
        assert!(d.sent().is_none());
        d.read();
        d.key(PhysicalKey::Enter);
        let given = d.sent().unwrap();
        assert_eq!((given.value, given.object, given.revision), (THIS, 2, 3));
        assert_eq!(d.scene.shell.page(), Page::AppQuestion);
        d.get(Message::new(Kind::Stop, 7));
        assert_eq!(d.scene.shell.page(), Page::Desktop);
        // The next press was under way: it does not reach the app.
        assert!(d.key(PhysicalKey::Delete).is_none());
        assert!(d.key(PhysicalKey::A).is_some());
    }
    #[test]
    fn the_pointer_has_the_same_ways_out() {
        for (way, value) in [
            (Way::Give, THIS),
            (Way::Other, OTHER),
            (Way::Nothing, NOTHING),
            (Way::Later, LATER),
        ] {
            let mut d = Desk::new();
            d.asks(3);
            d.click(way);
            let early = d.sent().map(|m| m.value);
            if matches!(way, Way::Give | Way::Other) {
                assert_eq!(early, None, "{way:?}");
                d.read();
                let effect = d.click(way);
                assert_eq!(d.sent().unwrap().value, value);
                if way == Way::Other {
                    assert_eq!(effect.command, Command::Activate(0));
                    assert_eq!(d.scene.shell.page(), Page::Desktop);
                }
            } else {
                assert_eq!(early, Some(value));
                assert_eq!(d.scene.shell.page(), Page::Desktop);
            }
        }
    }
    #[test]
    fn a_cancelled_press_cannot_give_on_pointer_return() {
        let mut d = Desk::new();
        d.asks(3);
        d.read();
        let (w, h, s) = d.screen();
        let at = d.button(Way::Give);
        let shell = &mut d.scene.shell;
        shell.app_window.press(None, false, d.now);
        shell.mouse(at, true, true, w, h, s);
        assert!(shell.app_window.shown().unwrap().is_pressed());
        shell.cancel_pointer();
        shell.mouse(at, false, false, w, h, s);
        assert!(d.sent().is_none());
    }
    #[test]
    fn a_press_that_moves_away_chooses_nothing() {
        let mut d = Desk::new();
        d.asks(3);
        d.read();
        let (w, h, s) = d.screen();
        let p = d.scene.shell.app_question((w, h, s)).unwrap().panel();
        d.scene.shell.app_window.press(None, false, d.now);
        let mut nothing = (0, 0);
        d.scene
            .shell
            .app_question((w, h, s))
            .unwrap()
            .items(&mut |item| {
                if item.kind == app_window::render::Kind::Button(Way::Nothing) {
                    nothing = (item.bounds.x as u32 + 5, item.bounds.y as u32 + 5);
                }
            });
        d.scene.shell.mouse(nothing, true, true, w, h, s);
        d.scene
            .shell
            .mouse((p.x as u32 + 3, p.y as u32 + 3), false, false, w, h, s);
        d.scene.shell.mouse(nothing, false, false, w, h, s);
        assert!(d.sent().is_none());
        assert_eq!(d.scene.shell.page(), Page::AppQuestion);
    }
    #[test]
    fn the_line_above_files_ends_the_question() {
        let mut d = Desk::new();
        d.asks(0);
        d.read();
        d.click(Way::Other);
        assert_eq!(d.sent().unwrap().value, OTHER);
        let header = d.scene.clipboard_notice_bounds();
        d.turn(None);
        assert!(d.scene.clipboard_notice_bounds().width < header.width);
        let line = d.scene.shell.app_question_line(d.screen()).unwrap();
        assert!(line.text.as_str().contains(UI.sheets()));
        // Files below it stays in use.
        let (w, h, s) = d.screen();
        assert!(
            !d.scene
                .shell
                .mouse((640, 600), true, true, w, h, s)
                .consumed
        );
        let b = line.nothing;
        let effect = d.click_at((b.x as u32 + 4, b.y as u32 + 4));
        assert_eq!(effect.command, Command::Activate(3));
        assert_eq!(d.sent().unwrap().value, NOTHING);
        assert!(d.scene.shell.app_question_line(d.screen()).is_none());
        d.turn(None);
        assert_eq!(d.scene.clipboard_notice_bounds(), header);
    }
    /// Only Files gets input while the person looks there.
    #[test]
    fn another_window_ends_the_list() {
        let mut d = Desk::new();
        d.asks(3);
        d.read();
        d.click(Way::Other);
        assert_eq!(d.sent().unwrap().value, OTHER);
        d.scene.select(0).unwrap();
        d.turn(None);
        assert!(d.scene.shell.app_question_line(d.screen()).is_some());
        d.scene.select(3).unwrap();
        assert!(d.scene.shell.app_window.shown().is_none());
        assert_eq!(d.sent().unwrap().value, NOTHING);
        let (w, h, _) = d.screen();
        d.damage = Damage::new(w, h).unwrap();
        d.turn(None);
        assert!(d.damage.has_pending(), "the line goes from the screen");
        // What was under way gives no right any more, and the app can be used.
        assert!(d.key(PhysicalKey::A).is_some());
    }
    #[test]
    fn an_app_that_is_not_in_front_or_not_used_asks_nothing() {
        // No press.
        let mut d = Desk::new();
        d.get(Message::new(Kind::Check, 7));
        assert_eq!(d.sent().unwrap().value, 0);
        // Another app in front.
        d.key(PhysicalKey::A);
        d.scene.focused = 1;
        d.get(Message::new(Kind::Check, 8));
        assert_eq!(d.sent().unwrap().value, 0);
        // And the window does not open without that.
        d.show(3, "Budget.csv");
        assert_eq!(d.scene.shell.page(), Page::Desktop);
        assert_eq!(d.sent().unwrap().value, CLOSED);
        // A click beside its window is not for it either.
        for (inside, may) in [(false, 0), (true, 1)] {
            let mut d = Desk::new();
            let body = d.scene.windows[3].body;
            let (x, y) = if inside {
                (body.x as u32 + 20, body.y as u32 + 20)
            } else {
                (1, 700)
            };
            d.scene.shell.hidden[0] = true;
            d.scene.select(1).unwrap();
            assert!(d.event(Event::Mouse {
                input: ui_core::MouseEvent {
                    buttons: ui_core::MouseButtons::checked(1).unwrap(),
                    changed: ui_core::MouseButtons::checked(1).unwrap(),
                    dx: 0,
                    dy: 0,
                    x_overflow: false,
                    y_overflow: false,
                },
                x,
                y,
            }));
            let recipient = d
                .scene
                .mouse_with_damage(x, y, true, true, &mut d.damage)
                .unwrap();
            assert_eq!(recipient == Some(3), inside);
            d.get(Message::new(Kind::Check, 7));
            assert_eq!(d.sent().unwrap().value, may);
        }
        // A press on a page of the system is not for the app.
        let mut d = Desk::new();
        d.scene.shell.open(Page::Settings);
        d.key(PhysicalKey::A);
        d.scene.shell.open(Page::Desktop);
        d.get(Message::new(Kind::Check, 9));
        assert_eq!(d.sent().unwrap().value, 0);
    }
    #[test]
    fn a_guest_lock_forgets_both_unused_and_checked_presses() {
        for checked in [false, true] {
            let mut d = Desk::new();
            d.key(PhysicalKey::A);
            if checked {
                d.get(Message::new(Kind::Check, 7));
                assert_eq!(d.sent().unwrap().value, 1);
            }
            d.scene.shell.lock();
            d.turn(None);
            let flow = &mut d.scene.shell.flow;
            flow.select_account(crate::session::Account::VmGuest)
                .unwrap();
            flow.begin_guest().unwrap();
            d.scene.shell.open(Page::Unlocking);
            assert!(d.scene.shell.finish_unlock());
            d.scene.focused = 3;
            if checked {
                d.show(3, "Budget.csv");
                assert_eq!(d.sent().unwrap().value, CLOSED);
            } else {
                d.get(Message::new(Kind::Check, 8));
                assert_eq!(d.sent().unwrap().value, 0);
            }
        }
    }
    #[test]
    fn a_lock_takes_the_question_away() {
        for list in [false, true] {
            let mut d = Desk::new();
            d.asks(3);
            d.read();
            if list {
                d.click(Way::Other);
                d.sent();
            }
            d.scene.shell.lock();
            d.turn(None);
            assert_eq!(d.sent().unwrap().value, CLOSED);
            assert!(d.scene.shell.app_window.shown().is_none());
            assert_eq!(d.scene.shell.page(), Page::Lock);
            d.get(Message::new(Kind::Check, 8));
            assert_eq!(d.sent().unwrap().value, 0);
        }
    }
    /// The same person comes back to the desktop, also without an account.
    #[test]
    fn a_reminder_stays_after_a_lock() {
        let mut d = Desk::new();
        d.asks(3);
        d.click(Way::Later);
        d.sent();
        d.scene.shell.lock();
        let flow = &mut d.scene.shell.flow;
        flow.select_account(crate::session::Account::VmGuest)
            .unwrap();
        flow.begin_guest().unwrap();
        d.scene.shell.open(Page::Unlocking);
        assert!(d.scene.shell.finish_unlock());
        assert!(d.scene.shell.app_window.later()[0]);
    }
    #[test]
    fn a_reminder_waits_in_the_messages_and_asks_again() {
        let mut d = Desk::new();
        d.asks(3);
        d.click(Way::Later);
        assert_eq!(d.sent().unwrap().value, LATER);
        d.turn(None);
        let said = |d: &Desk| {
            let mut nodes = [ui_core::semantics::Node::default(); 64];
            let count = d.scene.sem1_nodes(&mut nodes).unwrap();
            let waits = |node: &&ui_core::semantics::Node<'_>| {
                node.description == Some(UI.doc_waits()) && node.label == UI.sheets()
            };
            nodes[..count].iter().filter(waits).count()
        };
        d.scene.open_notifications(&mut d.damage);
        assert_eq!(said(&d), 1);
        // The button and Enter open it, and the app comes to the front first, also when it is hidden.
        d.scene.select(0).unwrap();
        d.scene.shell.hidden[3] = true;
        let enter = KeyboardEvent {
            key: PhysicalKey::Enter,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        };
        assert!(d.scene.palette_key(enter, &mut d.damage).unwrap());
        assert!(!d.scene.notifications_are_open());
        assert!(d.scene.focused == 3 && !d.scene.shell.minimized(3));
        assert_eq!(d.sent().unwrap().kind, Kind::Remind);
        d.show(3, "Budget.csv");
        assert_eq!(d.scene.shell.page(), Page::AppQuestion);
        d.wait(0);
        d.click(Way::Later);
        d.turn(None);
        // Delete puts it away, and so does the end of the app.
        for delete in [true, false] {
            d.scene.open_notifications(&mut d.damage);
            assert_eq!(said(&d), 1);
            if delete {
                let delete = KeyboardEvent {
                    key: PhysicalKey::Delete,
                    ..enter
                };
                d.scene.palette_key(delete, &mut d.damage).unwrap();
            } else {
                d.scene.shell.closed[3] = true;
            }
            d.turn(None);
            assert_eq!(said(&d), 0);
            d.scene.close_notifications(&mut d.damage);
            if delete {
                d.scene.focused = 3;
                d.now += SECOND;
                d.sent();
                d.asks(3);
                d.click(Way::Later);
                d.turn(None);
            }
        }
    }
    #[test]
    fn a_refused_document_says_so() {
        let mut d = Desk::new();
        d.asks(3);
        d.get(Message {
            value: 1,
            ..Message::new(Kind::Stop, 7)
        });
        d.wait(0);
        let mut said = vec![];
        let view = d.scene.shell.app_question(d.screen()).unwrap();
        view.items(&mut |item| said.push(std::string::String::from(item.text)));
        assert!(said.iter().any(|text| text == UI.doc_given_none()));
        assert_eq!(view.shown.controls(), [Way::Ok]);
        d.key(PhysicalKey::Escape);
        assert_eq!(d.scene.shell.page(), Page::Desktop);
        assert!(d.sent().is_none());
    }
    /// The document that was refused is the one chosen in Files, not the proposal.
    #[test]
    fn a_refusal_after_the_list_names_no_other_document() {
        let mut d = Desk::new();
        d.asks(3);
        d.read();
        d.click(Way::Other);
        d.sent();
        d.get(Message {
            value: 1,
            ..Message::new(Kind::Stop, 7)
        });
        d.wait(0);
        let view = d.scene.shell.app_question(d.screen()).unwrap();
        view.items(&mut |item| assert!(!item.text.contains("Budget"), "{}", item.text));
        assert_eq!(view.shown.controls(), [Way::Ok]);
    }
    /// A key in the messages is not a key in the app below them.
    #[test]
    fn a_press_in_an_overlay_does_not_count_for_the_app() {
        let mut d = Desk::new();
        for (open, may) in [(true, 0), (false, 1)] {
            if open {
                d.scene.open_notifications(&mut d.damage);
            }
            d.key(PhysicalKey::A);
            d.scene.close_notifications(&mut d.damage);
            d.get(Message::new(Kind::Check, 7));
            assert_eq!(d.sent().unwrap().value, may);
        }
    }
    #[test]
    fn a_name_cannot_steer_the_window() {
        let mut d = Desk::new();
        d.asks(0);
        d.show(4, "a\u{202e}b” \n");
        let mut name = std::string::String::new();
        let view = d.scene.shell.app_question(d.screen()).unwrap();
        view.items(&mut |item| {
            if item.kind == app_window::render::Kind::Name {
                name.push_str(item.text);
            }
        });
        assert_eq!(name, "“a?b? ?”");
    }
    /// The screen is repainted in parts, and no part may look different from the whole.
    #[test]
    fn a_part_looks_the_same_as_the_whole() {
        for screen in [(1280, 720, 1), (1600, 1000, 2)] {
            let (w, h, _) = screen;
            let mut d = Desk::sized(screen);
            d.asks(3);
            d.read();
            let backing = vec![u32::MAX; (w * h * 4) as usize];
            let mut whole = vec![0; (w * h) as usize];
            let all = Rect::new(0, 0, w, h);
            d.scene.render(all, &mut whole, &backing).unwrap();
            for y in (0..h).step_by(40) {
                for x in (0..w).step_by(80) {
                    let mut part = vec![0; 80 * 40];
                    let r = Rect::new(x as i32, y as i32, 80, 40);
                    d.scene.render(r, &mut part, &backing).unwrap();
                    for (row, line) in part.chunks(80).enumerate() {
                        let at = ((y as usize + row) * w as usize) + x as usize;
                        assert_eq!(line, &whole[at..at + 80], "{x},{y} row {row}");
                    }
                }
            }
        }
    }
    /// Every state at every size: nothing is cut, everything can be read, and the place of the
    /// keyboard is on the screen.
    #[test]
    fn everything_fits_and_can_be_read() {
        for screen in [
            (800, 500, 1),
            (1280, 720, 1),
            (1920, 1080, 1),
            (1600, 1000, 2),
        ] {
            for percent in [100, 150, 200] {
                for theme in [
                    settings::Theme::Dark,
                    settings::Theme::Light,
                    settings::Theme::Contrast,
                ] {
                    for state in 0..4u8 {
                        check(screen, percent, theme, state);
                    }
                }
            }
        }
    }
    fn check(screen: (u32, u32, u32), percent: u16, theme: settings::Theme, state: u8) {
        let (w, h, s) = screen;
        let mut d = Desk::sized(screen);
        d.scene.shell.settings.set_theme(theme);
        d.scene.shell.settings.text_percent = percent;
        d.asks(if state == 1 { 0 } else { 3 });
        d.read();
        match state {
            2 => d.get(Message {
                value: 1,
                ..Message::new(Kind::Stop, 7)
            }),
            3 => {
                d.click(Way::Other);
                d.scene.focused = 0;
            }
            _ => {}
        }
        d.wait(SECOND);
        let all = Rect::new(0, 0, w, h);
        let backing = vec![u32::MAX; (w * h * 4) as usize];
        let places = d.scene.shell.app_window.shown().unwrap().controls().len() + 2;
        for turn in 0..places {
            let mut frame = vec![0; (w * h) as usize];
            let texts = probe::record(|| {
                d.scene.render(all, &mut frame, &backing).unwrap();
            });
            let at = std::format!("{w}x{h}@{s} {percent}% {theme:?} {state} {turn}");
            if let Some(view) = d.scene.shell.app_question(screen) {
                let (p, mut items) = (view.panel(), Vec::new());
                view.items(&mut |item| items.push((item.kind, item.bounds)));
                for (kind, r) in &items {
                    assert!(
                        r.x >= p.x && r.x + r.width as i32 <= p.x + p.width as i32,
                        "{at}"
                    );
                    if let app_window::render::Kind::Button(way) = kind {
                        assert!(r.width >= 44 * s && r.height >= 44 * s, "{at}");
                        if view.shown.focused() == Some(*way) {
                            assert!(r.y >= 0 && r.y + r.height as i32 <= h as i32, "{at}");
                        }
                    }
                }
                let mut nodes = 0;
                let sent: Result<(), ()> = view.nodes(1, 100, &mut |node| {
                    nodes += 1;
                    assert!(!node.label.is_empty());
                    Ok(())
                });
                assert!(sent.is_ok() && nodes >= 4);
            } else {
                let line = d.scene.shell.app_question_line(screen).unwrap();
                assert!(line.bounds.x >= 0 && line.nothing.height >= 44 * s, "{at}");
                for text in texts.iter().filter(|t| t.text == d.scene.header_status()) {
                    assert!(
                        !text.ink.intersects(line.bounds),
                        "{at}: header over question"
                    );
                }
                assert!(
                    !d.scene.clipboard_notice_bounds().intersects(line.bounds),
                    "{at}"
                );
            }
            if let Ok(folder) = std::env::var("QUESTION_IMAGES") {
                let mut out = std::format!("P6 {w} {h} 255\n").into_bytes();
                out.extend(frame.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
                let name = std::format!("{folder}/{state}-{w}-{s}-{percent}-{theme:?}-{turn}.ppm");
                std::fs::write(name, out).unwrap();
            }
            if let Some(view) = d.scene.shell.app_question(screen) {
                let p = view.panel();
                let whole = p.y >= 0 && p.y + p.height as i32 <= h as i32;
                let mut ours = vec![];
                view.items(&mut |item| ours.push(std::string::String::from(item.text)));
                for text in texts.iter().filter(|text| ours.contains(&text.text)) {
                    assert!(!whole || text.lost == 0, "{at}: cut {:?}", text.text);
                    // What waits for the quiet second has less contrast; it is over here.
                    assert!(text.contrast >= 450, "{at}: {:?}", text.text);
                }
            }
            d.key(PhysicalKey::Tab);
            d.read();
        }
    }
}
