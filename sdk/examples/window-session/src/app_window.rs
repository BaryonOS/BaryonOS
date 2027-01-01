//! The display service's part of a question to the person: what may this app have? See
//! ADR-APP-QUESTIONS-20261224. It knows the window in front and every press, shows what init
//! sends, and returns the choice. It gives no right and starts no question.
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use volume_core::{
    question::{Kind, Message, CLOSED, LATER, NOTHING, OTHER, THIS},
    DOCUMENT_APPS,
};

pub mod render;

/// The place of each document app in the list of windows.
pub const WINDOWS: [usize; DOCUMENT_APPS] = crate::apps::DOCUMENT_WINDOWS;

/// An app may ask only so long after a press of the person in its window.
const PRESS: u64 = 5 * MONOTONIC_HZ;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum News {
    /// Not a message of a question.
    Foreign,
    /// Nothing changes on the screen.
    None,
    /// Draw the window, as a new state.
    Show,
    /// The window goes.
    Gone,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    /// The person reads it and may choose.
    Open,
    /// Files has the document given.
    Giving,
    /// The person looks in the list of Files. Only Files gets input now.
    List,
    /// The chosen document cannot be opened now.
    Failed,
}
/// A way out of the question. Nothing else ends it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Give,
    Other,
    Nothing,
    Later,
    Ok,
}
impl Control {
    pub fn value(self) -> u8 {
        match self {
            Self::Give => THIS,
            Self::Other => OTHER,
            Self::Nothing | Self::Ok => NOTHING,
            Self::Later => LATER,
        }
    }
    /// It gives something, so it waits for the quiet second.
    fn gives(self) -> bool {
        matches!(self, Self::Give | Self::Other)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    /// What init sent: the app, its right and the proposal.
    pub state: Message,
    pub stage: Stage,
    /// The document that the person chose was changed or removed in the meantime.
    pub changed: bool,
    /// Since when its first whole frame is on the screen and nothing was pressed.
    quiet: Option<u64>,
    /// The last press came after a second without one.
    ready: bool,
    /// The place of the keyboard: the heading, the proposal, then the controls.
    focus: usize,
    /// The button went down on it.
    pressed: Option<Control>,
}
impl Shown {
    /// Something to give, which has a card of its own.
    pub fn has_proposal(&self) -> bool {
        self.state.revision != 0
    }
    /// The ways out, in their order.
    pub fn controls(&self) -> &'static [Control] {
        use Control::*;
        match self.stage {
            Stage::Failed => &[Ok],
            Stage::List => &[],
            _ if self.has_proposal() => &[Give, Other, Nothing, Later],
            _ => &[Other, Nothing, Later],
        }
    }
    fn first(&self) -> usize {
        1 + usize::from(self.has_proposal())
    }
    pub fn is_pressed(&self) -> bool {
        self.pressed.is_some()
    }
    pub fn focused(&self) -> Option<Control> {
        let at = self.focus.checked_sub(self.first())?;
        self.controls().get(at).copied()
    }
    pub fn is_enabled(&self, control: Control, now: u64) -> bool {
        self.quiet.is_some()
            && (!control.gives() || self.stage == Stage::Open && self.quiet(now) == MONOTONIC_HZ)
    }
    /// How much of the quiet second is over, for the line in the window.
    pub fn quiet(&self, now: u64) -> u64 {
        self.quiet
            .map_or(0, |since| now.saturating_sub(since).min(MONOTONIC_HZ))
    }
}

#[derive(Default)]
pub struct AppWindow {
    shown: Option<Shown>,
    /// The original press for the first Show. A reminder has no press deadline.
    allowed: Option<(u8, Option<u64>)>,
    /// The app in front at the last press, until that press has served for a question.
    press: Option<(u8, u64)>,
    later: [bool; DOCUMENT_APPS],
    /// The reminder is visible immediately, but init cannot reopen it until the choice goes out.
    unsent_later: Option<u8>,
    /// When a question went away by itself: the next press could be meant for it.
    gone: Option<u64>,
    /// Not sent yet.
    answer: Option<Message>,
}
impl AppWindow {
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }
    /// The reminders that wait in Messages.
    pub fn later(&self) -> &[bool; DOCUMENT_APPS] {
        &self.later
    }
    /// A message of init; the caller knows the sender from the kernel. `front`: the document
    /// app whose window is in front. `possible`: a person is signed in, and no lock and no
    /// other question or page of the system covers the windows.
    pub fn receive(&mut self, bytes: &[u8], front: Option<u8>, possible: bool, now: u64) -> News {
        let Some(m) = Message::decode(bytes) else {
            return News::Foreign;
        };
        match m.kind {
            Kind::Check => {
                let pressed = self
                    .press
                    .is_some_and(|(app, at)| app == m.app && now.saturating_sub(at) <= PRESS);
                let may = possible && front == Some(m.app) && pressed && self.shown.is_none();
                if may {
                    self.allowed = self.press.take().map(|(app, at)| (app, Some(at)));
                }
                self.answer = Some(Message {
                    value: may.into(),
                    ..Message::new(Kind::Checked, m.number)
                });
                News::None
            }
            Kind::Show => self.show(m, front, possible, now),
            Kind::Stop => {
                if let Some(app) = self.unsent_later.take() {
                    self.forget(app);
                }
                (self.allowed, self.answer) = (None, None);
                match &mut self.shown {
                    Some(shown) if m.value == 1 => {
                        // Another document was chosen in Files: do not name this one.
                        if shown.stage == Stage::List {
                            shown.state.revision = 0;
                        }
                        shown.stage = Stage::Failed;
                        (shown.quiet, shown.ready) = (None, false);
                        (shown.focus, shown.pressed) = (0, None);
                        News::Show
                    }
                    Some(_) => {
                        self.close(now);
                        News::Gone
                    }
                    None => News::None,
                }
            }
            _ => News::Foreign,
        }
    }
    fn show(&mut self, m: Message, front: Option<u8>, possible: bool, now: u64) -> News {
        // A next state does not depend on the window in front: that can be the list of Files.
        let may = possible
            && self.allowed.is_some_and(|(app, pressed)| {
                app == m.app
                    && (self.shown.is_some()
                        || pressed
                            .is_none_or(|at| front == Some(app) && now.saturating_sub(at) <= PRESS))
            });
        if !may {
            self.answer = Some(choice(&m, CLOSED));
            self.allowed = None;
            if self.shown.is_none() {
                return News::None;
            }
            self.close(now);
            return News::Gone;
        }
        self.later[usize::from(m.app)] = false;
        self.shown = Some(Shown {
            state: m,
            stage: Stage::Open,
            changed: self.shown.is_some_and(|old| old.stage == Stage::Giving),
            quiet: None,
            ready: false,
            focus: 0,
            pressed: None,
        });
        News::Show
    }
    /// Everything that was drawn is on the screen. `visible`: and it can be seen.
    pub fn painted(&mut self, now: u64, visible: bool) {
        if let Some(shown) = &mut self.shown {
            // After a black screen the time to read starts again.
            shown.quiet = visible.then(|| shown.quiet.unwrap_or(now));
            shown.ready &= visible;
        }
    }
    /// A key or a button went down, or a key repeats. `false`: this press goes nowhere. It
    /// comes so soon after a question that it could be meant for it.
    pub fn press(&mut self, front: Option<u8>, repeat: bool, now: u64) -> bool {
        if let Some(shown) = &mut self.shown {
            if let Some(since) = shown.quiet {
                shown.ready = !repeat && now.saturating_sub(since) >= MONOTONIC_HZ;
                shown.quiet = Some(now);
            }
            return true;
        }
        let late = self
            .gone
            .is_some_and(|at| now.saturating_sub(at) < MONOTONIC_HZ);
        // A held key does not use up the protection.
        if !(late && repeat) {
            self.gone = None;
        }
        if !late && !repeat {
            self.press = front.map(|app| (app, now));
        }
        !late
    }
    /// The person chose `THIS`, `OTHER`, `NOTHING` or `LATER`. `false`: that is not possible
    /// in this state, or it came too early to be about it.
    pub fn choose(&mut self, value: u8, now: u64) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.quiet.is_some()) else {
            return false;
        };
        let app = usize::from(shown.state.app);
        match (value, shown.stage) {
            (THIS, Stage::Open) if shown.ready && shown.state.revision != 0 => {
                shown.stage = Stage::Giving;
            }
            (OTHER, Stage::Open) if shown.ready => shown.stage = Stage::List,
            // Init has ended it already.
            (NOTHING, Stage::Failed) => {
                self.shown = None;
                return true;
            }
            (NOTHING | LATER, Stage::Open | Stage::Giving | Stage::List) => {
                self.answer = Some(choice(&shown.state, value));
                if value == LATER {
                    self.later[app] = true;
                    self.unsent_later = Some(shown.state.app);
                }
                self.close(now);
                // The person closed it: the next press is not about it.
                self.gone = None;
                return true;
            }
            _ => return false,
        }
        self.answer = Some(choice(&shown.state, value));
        true
    }
    /// The keyboard goes to the next place, or back.
    pub fn turn(&mut self, back: bool) {
        if let Some(shown) = &mut self.shown {
            let places = shown.first() + shown.controls().len();
            shown.focus = (shown.focus + if back { places - 1 } else { 1 }) % places;
        }
    }
    /// The button goes down or comes up at `control`. The choice, when it comes up where it
    /// went down.
    pub fn point(&mut self, control: Option<Control>, down: bool) -> Option<Control> {
        let shown = self.shown.as_mut()?;
        let was = core::mem::replace(&mut shown.pressed, control.filter(|_| down));
        control.filter(|_| !down && was == control)
    }
    fn close(&mut self, now: u64) {
        (self.shown, self.allowed, self.gone) = (None, None, Some(now));
    }
    /// The person goes from the list of Files to another window: then they give nothing.
    /// So no other app gets input while a question is open.
    pub fn leave_list(&mut self, now: u64) {
        if let Some(shown) = self.shown.filter(|shown| shown.stage == Stage::List) {
            self.answer = Some(choice(&shown.state, NOTHING));
            self.close(now);
            self.gone = None;
        }
    }
    /// The person opened the reminder of this app. It stays until the question is there,
    /// because init can be unable to ask now.
    pub fn remind(&mut self, app: u8) {
        let asks = matches!(self.allowed, Some((_, Some(_))));
        let free = self.shown.is_none() && !asks && self.answer.is_none();
        if free && self.later.get(usize::from(app)) == Some(&true) {
            self.allowed = Some((app, None));
            self.answer = Some(Message {
                app,
                ..Message::new(Kind::Remind, 0)
            });
        }
    }
    /// The person put the reminder of this app away.
    pub fn forget(&mut self, app: u8) {
        if let Some(later) = self.later.get_mut(usize::from(app)) {
            *later = false;
        }
    }
    /// The screen is locked or the system stops. Reminders stay.
    pub fn withdraw(&mut self, now: u64) {
        if let Some(shown) = self.shown.filter(|shown| shown.stage != Stage::Failed) {
            self.answer = Some(choice(&shown.state, CLOSED));
        }
        if self.shown.is_some() {
            self.close(now);
        }
        (self.allowed, self.press) = (None, None);
    }
    /// Somebody signed out or another person signs in.
    pub fn person_changed(&mut self, now: u64) {
        self.withdraw(now);
        self.later = [false; DOCUMENT_APPS];
    }
    /// The window of this app is gone. Init ends its question.
    pub fn app_ended(&mut self, app: u8) {
        self.forget(app);
        self.press.take_if(|(at, _)| *at == app);
        self.allowed.take_if(|(at, _)| *at == app);
    }
    /// Send what waits. `send` says whether it went out; if not, the next call tries again.
    pub fn pass_on(&mut self, send: impl FnOnce(&[u8]) -> bool) {
        if self.answer.take_if(|m| send(&m.encode())).is_some() {
            self.unsent_later = None;
        }
    }
}
/// What init checks goes back as it came.
fn choice(state: &Message, value: u8) -> Message {
    Message {
        value,
        save: state.save,
        object: state.object,
        revision: state.revision,
        ..Message::new(Kind::Choice, state.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = MONOTONIC_HZ;
    fn show(number: u32, app: u8, revision: u64) -> Message {
        let m = Message {
            app,
            save: true,
            object: if revision == 0 { 0 } else { 2 },
            revision,
            ..Message::new(Kind::Show, number)
        };
        if revision == 0 {
            m
        } else {
            m.named(b"Budget.csv")
        }
    }
    fn check(number: u32, app: u8) -> Message {
        Message {
            app,
            ..Message::new(Kind::Check, number)
        }
    }
    fn stop(value: u8) -> Message {
        Message {
            value,
            ..Message::new(Kind::Stop, 9)
        }
    }
    impl AppWindow {
        fn get(&mut self, m: Message, front: Option<u8>, now: u64) -> News {
            self.receive(&m.encode(), front, true, now)
        }
        /// What init reads.
        fn sent(&mut self) -> Option<Message> {
            let mut sent = None;
            self.pass_on(|bytes| {
                sent = Some(Message::decode(bytes).expect("init can read it"));
                true
            });
            sent
        }
        fn may_ask(&mut self, app: u8, front: Option<u8>, now: u64) -> bool {
            assert_eq!(self.get(check(1, app), front, now), News::None);
            let m = self.sent().unwrap();
            assert_eq!((m.kind, m.number), (Kind::Checked, 1));
            m.value == 1
        }
    }
    /// A question of app 0 with a proposal, on the screen since time 100.
    fn open() -> AppWindow {
        let mut w = AppWindow::default();
        assert!(w.press(Some(0), false, 50));
        assert!(w.may_ask(0, Some(0), 60));
        assert_eq!(w.get(show(2, 0, 7), Some(0), 70), News::Show);
        w.painted(100, true);
        w
    }

    #[test]
    fn only_the_app_in_front_may_ask_once_after_a_press() {
        let mut w = AppWindow::default();
        assert!(!w.may_ask(0, Some(0), 10), "without a press");
        w.press(Some(0), false, 10);
        assert!(!w.may_ask(0, Some(1), 11), "not in front");
        assert!(!w.may_ask(0, None, 11), "no app in front");
        assert!(!w.may_ask(1, Some(1), 11), "a press in another app");
        w.receive(&check(1, 0).encode(), Some(0), false, 11);
        assert_eq!(w.sent().unwrap().value, 0, "a locked screen");
        assert!(!w.may_ask(0, Some(0), 11 + PRESS), "long ago");
        assert!(w.may_ask(0, Some(0), 10 + PRESS));
        assert!(!w.may_ask(0, Some(0), 11), "one press, one question");
        // A held key is not a new press.
        w.press(Some(0), true, 12);
        assert!(!w.may_ask(0, Some(0), 12));
        // A lock, and an app that ended.
        w.press(Some(0), false, 13);
        w.withdraw(13);
        assert!(!w.may_ask(0, Some(0), 13));
        w.press(Some(0), false, 14);
        w.app_ended(0);
        assert!(!w.may_ask(0, Some(0), 14));
        // While a question is open.
        let mut w = open();
        w.press = Some((0, 100));
        assert!(!w.may_ask(0, Some(0), 100));
        assert!(w.shown().is_some());
    }
    #[test]
    fn the_first_show_checks_the_original_press_again() {
        for late in [0, 1] {
            let mut w = AppWindow::default();
            w.press(Some(0), false, 50);
            assert!(w.may_ask(0, Some(0), 49 + PRESS));
            w.press(Some(0), false, 50 + PRESS);
            let result = w.get(show(2, 0, 7), Some(0), 50 + PRESS + late);
            if late == 0 {
                assert_eq!(result, News::Show);
            } else {
                assert_eq!(result, News::None);
                assert_eq!(w.sent().unwrap().value, CLOSED);
            }
        }
    }

    #[test]
    fn a_question_appears_only_for_the_app_that_was_checked() {
        for (m, front, possible) in [
            (show(2, 1, 7), Some(1), true),
            (show(2, 0, 7), Some(1), true),
            (show(2, 0, 7), None, true),
            (show(2, 0, 7), Some(0), false),
        ] {
            let mut w = AppWindow::default();
            w.press(Some(0), false, 50);
            assert!(w.may_ask(0, Some(0), 60));
            assert_eq!(w.receive(&m.encode(), front, possible, 70), News::None);
            assert!(w.shown().is_none());
            let back = w.sent().unwrap();
            assert_eq!(
                (back.kind, back.value, back.number),
                (Kind::Choice, CLOSED, 2)
            );
            // The next try needs a new check.
            assert_eq!(w.get(show(3, 0, 7), Some(0), 71), News::None);
        }
        // Another app than the one on the screen.
        let mut w = open();
        assert_eq!(w.get(show(3, 1, 7), Some(0), 200), News::Gone);
        assert!(w.shown().is_none());
        let mut w = AppWindow::default();
        assert_eq!(w.get(show(2, 0, 7), Some(0), 70), News::None);
        for m in [Message::new(Kind::Ask, 0), Message::new(Kind::Proposed, 4)] {
            assert_eq!(w.get(m, Some(0), 70), News::Foreign);
        }
        assert_eq!(w.receive(&[34; 57], Some(0), true, 70), News::Foreign);
    }
    #[test]
    fn a_choice_that_gives_needs_a_quiet_second() {
        for value in [THIS, OTHER] {
            let mut w = open();
            let mut now = 100;
            // Before the second, and every press starts it again.
            for wait in [SECOND - 1, SECOND - 1, 1] {
                now += wait;
                w.press(Some(0), false, now);
                assert!(!w.choose(value, now));
            }
            // A held key, however slow it repeats.
            now += 2 * SECOND;
            w.press(Some(0), true, now);
            assert!(!w.choose(value, now));
            assert_eq!(w.sent(), None);
            assert_eq!(w.shown().unwrap().quiet(now + 5), 5);
            assert_eq!(w.shown().unwrap().quiet(now + 5 * SECOND), SECOND);
            now += SECOND;
            w.press(Some(0), false, now);
            assert!(w.choose(value, now));
            let m = w.sent().unwrap();
            assert_eq!((m.kind, m.value, m.number), (Kind::Choice, value, 2));
            assert_eq!((m.object, m.revision, m.save), (2, 7, true));
            // Once.
            w.press(Some(0), false, now + 2 * SECOND);
            assert!(!w.choose(THIS, now + 2 * SECOND) && !w.choose(OTHER, now + 2 * SECOND));
            assert_eq!(w.sent(), None);
        }
    }
    #[test]
    fn nothing_counts_before_the_window_is_seen() {
        let mut w = open();
        w.painted(200, false);
        w.press(Some(0), false, 200 + 2 * SECOND);
        for value in [THIS, OTHER, NOTHING, LATER] {
            assert!(!w.choose(value, 200 + 2 * SECOND));
        }
        // A press before the screen went black does not count after it.
        let mut w = open();
        w.press(Some(0), false, 100 + SECOND);
        w.painted(101 + SECOND, false);
        w.painted(102 + SECOND, true);
        assert!(!w.choose(THIS, 102 + SECOND));
        // A press in the old state is no choice in the new one.
        let mut w = open();
        w.press(Some(0), false, 100 + SECOND);
        assert_eq!(w.get(show(3, 0, 8), Some(0), 101 + SECOND), News::Show);
        w.painted(102 + SECOND, true);
        assert!(!w.choose(THIS, 102 + SECOND));
    }
    #[test]
    fn nothing_and_later_count_at_once_in_every_stage() {
        for value in [NOTHING, LATER] {
            for before in [None, Some(THIS), Some(OTHER)] {
                let mut w = open();
                let now = 100 + SECOND;
                if let Some(before) = before {
                    w.press(Some(0), false, now);
                    assert!(w.choose(before, now));
                }
                assert!(w.choose(value, now));
                assert!(w.shown().is_none());
                assert_eq!(w.sent().unwrap().value, value);
                assert_eq!(w.later()[0], value == LATER);
                // The person did this, so the next press works.
                assert!(w.press(Some(0), false, now + 1));
            }
        }
    }
    #[test]
    fn without_a_proposal_there_is_nothing_to_give() {
        let mut w = open();
        assert_eq!(w.get(show(3, 0, 0), Some(0), 100), News::Show);
        w.painted(100, true);
        w.press(Some(0), false, 100 + SECOND);
        assert!(!w.choose(THIS, 100 + SECOND));
        assert!(w.choose(OTHER, 100 + SECOND));
    }
    #[test]
    fn a_next_state_says_what_changed() {
        for (value, changed) in [(THIS, true), (OTHER, false)] {
            let mut w = open();
            w.press(Some(0), false, 100 + SECOND);
            assert!(w.choose(value, 100 + SECOND));
            // The list of Files is in front after "something else".
            assert_eq!(w.get(show(4, 0, 7), None, 200 + SECOND), News::Show);
            let shown = w.shown().unwrap();
            assert_eq!((shown.stage, shown.changed), (Stage::Open, changed));
            assert_eq!(shown.quiet(u64::MAX), 0);
        }
    }
    #[test]
    fn a_press_just_after_a_question_goes_nowhere() {
        let mut w = open();
        assert_eq!(w.get(stop(0), Some(0), 1000), News::Gone);
        assert!(!w.press(Some(0), true, 1001));
        assert!(!w.press(Some(0), false, 1002));
        // It is not a press in the app either.
        assert!(!w.may_ask(0, Some(0), 1003));
        assert!(w.press(Some(0), false, 1004));
        assert!(w.may_ask(0, Some(0), 1005));
        let mut w = open();
        w.get(stop(0), Some(0), 1000);
        assert!(w.press(Some(0), false, 1000 + SECOND));
    }
    #[test]
    fn a_document_that_cannot_be_opened_is_said() {
        let mut w = open();
        w.press(Some(0), false, 100 + SECOND);
        assert!(w.choose(THIS, 100 + SECOND));
        assert_eq!(w.get(stop(1), Some(0), 101 + SECOND), News::Show);
        // The answer of a question that is over is not sent any more.
        assert_eq!(w.sent(), None);
        assert_eq!(w.shown().unwrap().stage, Stage::Failed);
        assert!(!w.choose(NOTHING, 101 + SECOND), "not on the screen yet");
        w.painted(102 + SECOND, true);
        w.press(Some(0), false, 102 + 2 * SECOND);
        for value in [THIS, OTHER, LATER] {
            assert!(!w.choose(value, 102 + 2 * SECOND));
        }
        assert!(w.choose(NOTHING, 102 + 2 * SECOND));
        assert!(w.shown().is_none() && w.sent().is_none());
        let mut w = open();
        w.get(stop(1), Some(0), 200);
        w.withdraw(201);
        assert!(w.shown().is_none() && w.sent().is_none());
    }
    #[test]
    fn a_lock_ends_the_question_and_keeps_the_reminder() {
        let mut w = open();
        w.later[1] = true;
        w.withdraw(200);
        assert!(w.shown().is_none());
        assert_eq!(w.sent().unwrap().value, CLOSED);
        // A state that was under way at the lock does not appear after it.
        assert_eq!(w.get(show(3, 0, 7), Some(0), 300), News::None);
        assert!(w.later()[1]);
        // Also when the lock came between the check and the window.
        w.sent();
        w.press(Some(0), false, 200 + 2 * SECOND);
        assert!(w.may_ask(0, Some(0), 200 + 2 * SECOND));
        w.remind(1);
        assert!(w.later()[1], "a question is on its way");
        w.withdraw(201 + 2 * SECOND);
        assert_eq!(w.get(show(4, 0, 7), Some(0), 202 + 2 * SECOND), News::None);
        assert_eq!(w.sent().unwrap().value, CLOSED);
        w.person_changed(400);
        assert!(!w.later()[1]);
    }
    #[test]
    fn stop_retracts_only_the_unsent_reminder() {
        for sent in [false, true] {
            let mut w = open();
            w.later[1] = true;
            assert!(w.choose(LATER, 100));
            w.pass_on(|_| false);
            if sent {
                assert_eq!(w.sent().unwrap().value, LATER);
            }
            w.get(stop(0), None, 110);
            assert!(w.sent().is_none());
            assert!(w.later()[1]);
            assert_eq!(w.later()[0], sent);
            w.remind(0);
            assert_eq!(w.sent().is_some(), sent);
        }
    }

    #[test]
    fn a_question_without_room_has_no_interactive_items() {
        let w = open();
        for screen in [(39, 500, 1), (100, 500, 1), (250, 1000, 2)] {
            let view = render::View {
                shown: w.shown().unwrap(),
                now: SECOND,
                text: 200,
                still: true,
                screen,
            };
            assert_eq!(view.panel().width, 0);
            assert_eq!(view.hit(10, 10), None);
            view.items(&mut |_| panic!("unexpected item"));
        }
    }

    #[test]
    fn a_reminder_opens_the_question_once() {
        let mut w = open();
        assert!(w.choose(LATER, 100));
        w.remind(0);
        assert!(w.later()[0], "the choice is not sent yet");
        w.sent();
        w.remind(1);
        assert_eq!(w.sent(), None);
        w.remind(7);
        w.remind(0);
        let m = w.sent().unwrap();
        assert_eq!((m.kind, m.app), (Kind::Remind, 0));
        // Init did not take it: the reminder is still there, and works again.
        assert!(w.later()[0]);
        w.remind(0);
        assert_eq!(w.sent().unwrap().kind, Kind::Remind);
        // Messages is in front, not the app.
        assert_eq!(w.get(show(5, 0, 7), None, 200), News::Show);
        assert!(!w.later()[0]);
        let mut w = open();
        assert!(w.choose(LATER, 100));
        w.app_ended(0);
        assert!(!w.later()[0]);
    }
    /// Both sides together, with Files played by the test.
    #[test]
    fn init_and_the_display_service_agree() {
        use crate::app_questions::{From, News as Init, Questions};
        use volume_core::question::{GIVEN, REFUSED};
        // What goes round until nobody has a message; the last one for Files comes back.
        fn round(q: &mut Questions, w: &mut AppWindow, now: u64) -> Option<Message> {
            let mut files = None;
            loop {
                let mut to_window = None;
                q.pass_on(|to, bytes| {
                    let m = Message::decode(bytes);
                    match to {
                        From::Display => to_window = m,
                        From::Files => files = m,
                        From::App(_) => {}
                    }
                    true
                });
                if let Some(m) = to_window {
                    w.get(m, Some(0), now);
                }
                match w.sent() {
                    Some(m) => q.receive(From::Display, &m.encode(), true, now),
                    None if to_window.is_none() => return files,
                    None => Init::Taken,
                };
            }
        }
        for (value, result) in [(THIS, GIVEN), (THIS, REFUSED), (OTHER, GIVEN), (LATER, 0)] {
            let (mut q, mut w) = (Questions::default(), AppWindow::default());
            w.press(Some(0), false, 10);
            let ask = Message {
                save: true,
                ..Message::new(Kind::Ask, 0)
            };
            q.receive(From::App(0), &ask.encode(), true, 10);
            let propose = round(&mut q, &mut w, 10).unwrap();
            assert_eq!(propose.kind, Kind::Propose);
            let proposed = Message {
                object: 2,
                revision: 7,
                ..Message::new(Kind::Proposed, propose.number)
            };
            q.receive(From::Files, &proposed.encode(), true, 20);
            assert_eq!(round(&mut q, &mut w, 20), None);
            w.painted(20, true);
            w.press(Some(0), false, 20 + SECOND);
            assert!(w.choose(value, 20 + SECOND));
            let give = round(&mut q, &mut w, 20 + SECOND).unwrap();
            if value == LATER {
                assert_eq!(give.kind, Kind::Stop);
                w.remind(0);
                let again = round(&mut q, &mut w, 30 + SECOND).unwrap();
                assert_eq!(again.kind, Kind::Propose);
                continue;
            }
            assert_eq!((give.kind, give.value), (Kind::Give, value));
            let right = result == GIVEN;
            let given = Message {
                kind: Kind::Given,
                value: result,
                save: right,
                object: if right { 2 } else { 0 },
                revision: if right { 7 } else { 0 },
                ..give
            };
            let news = q.receive(From::Files, &given.encode(), true, 30 + SECOND);
            assert_eq!(matches!(news, Init::Open(_)), right);
            round(&mut q, &mut w, 30 + SECOND);
            let left = w.shown().map(|shown| shown.stage);
            assert_eq!(left, (!right).then_some(Stage::Failed));
        }
    }
    #[test]
    fn a_full_endpoint_keeps_the_answer() {
        let mut w = open();
        assert!(w.choose(NOTHING, 100));
        w.pass_on(|_| false);
        assert_eq!(w.sent().unwrap().value, NOTHING);
        assert_eq!(w.sent(), None);
    }
}
